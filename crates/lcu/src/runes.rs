use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::apply_queue::{ApplyQueue, ApplyTarget};
use crate::pick::ChampSelect;
use crate::{LcuClient, LcuCredentials, LcuError, decode};

const PAGES: &str = "/lol-perks/v1/pages";

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunePage {
    pub name: String,
    pub primary_style_id: u32,
    pub sub_style_id: u32,
    pub selected_perk_ids: [u32; 9],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExistingPage {
    id: u64,
    name: String,
    #[serde(default)]
    is_deletable: bool,
    // 클라이언트 필드 이름은 lastModified다(12-07 실클라 확인).
    #[serde(rename = "lastModified")]
    last_modified_time: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Inventory {
    owned_page_count: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum Plan {
    ReadInventory,
    Replace {
        ids: Vec<u64>,
        removed_user: Option<String>,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub enum ApplyError {
    PagesFull,
    RemovedButFailed(String),
    Unavailable,
    InvalidPage,
    Superseded,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RuneApplyContext {
    ChampSelect(u32),
    Manual,
}

impl From<LcuError> for ApplyError {
    fn from(_: LcuError) -> Self {
        Self::Unavailable
    }
}

// 사용자 결정(12-05): "PoroL"로 시작하면 사용자가 만든 페이지도 앱 페이지로 보고 교체한다.
fn is_app_page(name: &str) -> bool {
    name.starts_with("PoroL")
}

fn plan(pages: &[ExistingPage], capacity: Option<usize>) -> Result<Plan, ApplyError> {
    let editable = pages.iter().filter(|p| p.is_deletable);
    let mut ids: Vec<_> = editable
        .clone()
        .filter(|p| is_app_page(&p.name))
        .map(|p| p.id)
        .collect();
    let mut removed_user = None;
    if ids.is_empty() {
        let Some(capacity) = capacity else {
            return Ok(Plan::ReadInventory);
        };
        if editable.clone().count() >= capacity {
            let (_, oldest) = editable
                .filter_map(|p| Some((p.last_modified_time?, p)))
                .min_by_key(|(time, p)| (*time, p.id))
                .ok_or(ApplyError::PagesFull)?;
            ids.push(oldest.id);
            removed_user = Some(oldest.name.clone());
        }
    }
    Ok(Plan::Replace { ids, removed_user })
}

type Outcome = Result<Option<String>, ApplyError>;

fn post_outcome(removed: Option<String>, result: crate::Result<()>) -> Outcome {
    match result {
        Ok(()) => Ok(removed),
        Err(_) => Err(removed.map_or(ApplyError::Unavailable, ApplyError::RemovedButFailed)),
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Target {
    credentials: LcuCredentials,
    page: RunePage,
    context: RuneApplyContext,
}

#[async_trait]
impl ApplyTarget for Target {
    const SKIP_SUPERSEDED: bool = true;
    type Value = Option<String>;
    type Error = ApplyError;

    async fn apply(&self, is_current: &(dyn Fn() -> bool + Sync)) -> Outcome {
        if !is_current() {
            return Err(ApplyError::Superseded);
        }
        let client = LcuClient::new(self.credentials.clone())?;
        let pages: Vec<ExistingPage> = decode(client.get(PAGES).await?).await?;
        let mut actions = plan(&pages, None)?;
        if actions == Plan::ReadInventory {
            let inventory: Inventory = decode(client.get("/lol-perks/v1/inventory").await?).await?;
            actions = plan(&pages, Some(inventory.owned_page_count))?;
        }
        let Plan::Replace { ids, removed_user } = actions else {
            unreachable!()
        };
        let mut body = serde_json::to_value(&self.page).map_err(|_| ApplyError::InvalidPage)?;
        body["current"] = true.into();
        let in_champ_select = client.phase().await? == "ChampSelect";
        match self.context {
            RuneApplyContext::ChampSelect(champion_id) if in_champ_select => {
                let session: ChampSelect =
                    decode(client.get("/lol-champ-select/v1/session").await?).await?;
                if session.current_champion() != Some(champion_id) {
                    return Err(ApplyError::Superseded);
                }
            }
            RuneApplyContext::Manual if !in_champ_select => {}
            _ => return Err(ApplyError::Unavailable),
        }
        if !is_current() {
            return Err(ApplyError::Superseded);
        }
        for id in ids {
            client.delete(&format!("{PAGES}/{id}"), None).await?;
        }
        post_outcome(removed_user, client.post(PAGES, &body).await)
    }
}

#[derive(Default)]
pub struct RuneApplier(ApplyQueue<Target>);

impl RuneApplier {
    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub async fn submit(
        &self,
        seq: u64,
        credentials: LcuCredentials,
        page: RunePage,
        context: RuneApplyContext,
    ) -> Outcome {
        if !is_app_page(&page.name)
            || page.primary_style_id == 0
            || page.sub_style_id == 0
            || page.selected_perk_ids.contains(&0)
        {
            return Err(ApplyError::InvalidPage);
        }
        self.0
            .submit(
                seq,
                Target {
                    credentials,
                    page,
                    context,
                },
            )
            .await
            .map_err(|_| ApplyError::Unavailable)?
            .unwrap_or(Err(ApplyError::Superseded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(id: u64, name: &str, is_deletable: bool, last_modified_time: u64) -> ExistingPage {
        ExistingPage {
            id,
            name: name.into(),
            is_deletable,
            last_modified_time: Some(last_modified_time),
        }
    }

    #[test]
    fn full_client_pages_evict_the_oldest_by_last_modified() {
        let pages: Vec<ExistingPage> = serde_json::from_value(serde_json::json!([
            {"id": 1, "name": "A", "isDeletable": true, "lastModified": 1796634311298u64},
            {"id": 2, "name": "B", "isDeletable": true, "lastModified": 1796634382752u64},
            {"id": 3, "name": "C", "isDeletable": true, "lastModified": 1796634311222u64}
        ]))
        .unwrap();
        assert_eq!(
            plan(&pages, Some(3)),
            Ok(Plan::Replace {
                ids: vec![3],
                removed_user: Some("C".into()),
            })
        );
    }

    #[test]
    fn app_page_is_any_porol_prefix() {
        for name in ["PoroL MID 미스 포츈", "PoroL 연습용", "PoroLish"] {
            assert!(is_app_page(name), "{name:?}");
        }
        for name in ["porol TOP A", "mine", " PoroL"] {
            assert!(!is_app_page(name), "{name:?}");
        }
    }

    #[test]
    fn missing_timestamp_counts_toward_capacity_but_cannot_be_evicted() {
        let pages: Vec<ExistingPage> = serde_json::from_value(serde_json::json!([
            {"id": 1, "name": "unknown", "isDeletable": true},
            {"id": 2, "name": "PoroL MID preset", "lastModified": 0},
            {"id": 3, "name": "연습용", "isDeletable": true, "lastModified": 5}
        ]))
        .unwrap();
        assert_eq!(plan(&pages[..2], Some(1)), Err(ApplyError::PagesFull));
        assert_eq!(
            plan(&pages, Some(2)),
            Ok(Plan::Replace {
                ids: vec![3],
                removed_user: Some("연습용".into()),
            })
        );
    }

    #[test]
    fn post_failure_reports_only_a_removed_user_page() {
        let error =
            post_outcome(Some("mine".into()), Err(LcuError::SessionUnavailable)).unwrap_err();
        assert_eq!(
            serde_json::to_value(error).unwrap(),
            serde_json::json!({"RemovedButFailed": "mine"})
        );
        assert_eq!(
            post_outcome(None, Err(LcuError::SessionUnavailable)),
            Err(ApplyError::Unavailable)
        );
    }

    #[test]
    fn free_slot_ignores_presets() {
        let pages = [page(1, "PoroL preset", false, 0), page(2, "mine", true, 5)];
        assert_eq!(plan(&pages, None), Ok(Plan::ReadInventory));
        assert_eq!(
            plan(&pages, Some(2)),
            Ok(Plan::Replace {
                ids: vec![],
                removed_user: None
            })
        );
    }

    #[test]
    fn replaces_all_app_pages_without_inventory() {
        let pages = [
            page(1, "PoroL TOP 이렐리아", true, 1),
            page(2, "PoroL ADC 미스 포츈", true, 2),
            page(3, "PoroL 연습용", true, 0),
            page(4, "PoroL MID 애니", false, 0),
        ];
        for (input, ids) in [(&pages[..1], vec![1]), (&pages[..], vec![1, 2, 3])] {
            assert_eq!(
                plan(input, None),
                Ok(Plan::Replace {
                    ids,
                    removed_user: None
                })
            );
        }
    }

    #[test]
    fn full_inventory_only_removes_oldest_editable_page() {
        let pages = [
            page(1, "preset", false, 0),
            page(2, "new", true, 9),
            page(3, "old", true, 2),
        ];
        assert_eq!(
            plan(&pages, Some(2)),
            Ok(Plan::Replace {
                ids: vec![3],
                removed_user: Some("old".into())
            })
        );
        assert_eq!(plan(&pages[..1], Some(0)), Err(ApplyError::PagesFull));
    }
}
