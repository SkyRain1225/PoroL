//! lol.ps의 챔피언별 패치 내역.

use domain::ChampionId;
use serde::{Deserialize, Serialize};

use crate::{Result, TierSourceError, counters::LolpsCounters, lolps::read_detail_response};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PatchChange {
    pub patch: String,
    pub date: Option<String>,
    /// buff·nerf·adjust 등. 모르는 값도 그대로 넘긴다.
    pub label: Option<String>,
    pub content: String,
}

#[derive(Deserialize)]
struct Response {
    data: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    patch_version_id: u32,
    content_kr: Option<String>,
    label: Option<String>,
    patch_version: Version,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Version {
    description: String,
    patch_date: Option<String>,
}

impl LolpsCounters {
    pub async fn patch_history(&self, champion_id: ChampionId) -> Result<Vec<PatchChange>> {
        let body = read_detail_response(|| self.patch_history_request(champion_id)).await?;
        parse(&body)
    }
}

/// 최신 패치부터. 한글 내용이 없는 항목은 뺀다.
fn parse(body: &str) -> Result<Vec<PatchChange>> {
    let mut items = serde_json::from_str::<Response>(body)
        .map_err(|_| TierSourceError::InvalidLolpsResponse)?
        .data;
    items.sort_by(|a, b| b.patch_version_id.cmp(&a.patch_version_id));
    Ok(items
        .into_iter()
        .filter_map(|item| {
            let content = item.content_kr?.trim().to_string();
            (!content.is_empty()).then_some(PatchChange {
                patch: item.patch_version.description,
                date: item.patch_version.patch_date,
                label: item.label,
                content,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nullable_fields_newest_first() {
        let body = r#"{"data":[
            {"patchVersionId":10,"contentKr":"버그 수정","label":null,
             "patchVersion":{"description":"8.1","patchDate":null}},
            {"patchVersionId":248,"contentKr":"E - 반격\n피해량 증가","label":"something-new",
             "patchVersion":{"description":"26.12","patchDate":"2026-06-10"}},
            {"patchVersionId":200,"contentKr":null,"label":"buff",
             "patchVersion":{"description":"25.1","patchDate":null}}
        ]}"#;

        let changes = parse(body).unwrap();

        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].patch, "26.12");
        assert_eq!(changes[0].label.as_deref(), Some("something-new"));
        assert_eq!(changes[1].label, None);
        assert_eq!(changes[1].date, None);
    }
}
