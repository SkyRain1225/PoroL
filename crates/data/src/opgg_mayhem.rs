use super::{BASE, Cache, Error, MAX_ROWS, Opgg, Result, description, marked, modes};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::HashSet};

const MODE: &str = "aram-mayhem";
const VERSIONS_BASE: &str = "kr/champions/aram";

#[derive(Clone, Serialize)]
pub struct MayhemList<T> {
    patch: String,
    versions: Vec<String>,
    entries: Vec<T>,
}

impl<T> MayhemList<T> {
    fn new(patch: String, entries: Vec<T>) -> Self {
        Self {
            versions: vec![patch.clone()],
            patch,
            entries,
        }
    }

    fn with_versions(mut self, versions: Option<&[String]>) -> Self {
        if let Some(versions) = versions {
            self.versions.extend_from_slice(versions);
            self.versions.sort_by_cached_key(|patch| {
                let (major, minor) = patch.split_once('.').unwrap_or_default();
                Reverse((
                    major.parse::<u16>().unwrap_or_default(),
                    minor.parse::<u16>().unwrap_or_default(),
                    patch.clone(),
                ))
            });
            self.versions.dedup();
        }
        self
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct MayhemChampionRow {
    #[serde(rename(deserialize = "id"))]
    champion_id: u32,
    key: String,
    name: String,
    image_url: String,
    tier: u8,
    rank: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChampionProps {
    champions: Vec<MayhemChampionRow>,
    query: Patch,
    is_aram_mayhem: bool,
}

#[derive(Deserialize)]
struct Patch {
    patch: String,
}

fn champions(payload: &str) -> Result<MayhemList<MayhemChampionRow>> {
    let mut props: ChampionProps = marked(payload, r#"{"champions":[{"key":"#, "")?;
    let mut ids = HashSet::new();
    let mut keys = HashSet::new();
    if !props.is_aram_mayhem
        || !modes::valid_patch(&props.query.patch)
        || props.champions.is_empty()
        || props.champions.len() > MAX_ROWS
        || props.champions.iter().any(|row| {
            !modes::safe_key(&row.key)
                || !ids.insert(row.champion_id)
                || !keys.insert(row.key.as_str())
                || row.name.trim().is_empty()
                || row.rank == 0
        })
    {
        return Err(Error::Invalid);
    }
    for row in &mut props.champions {
        if !modes::safe_image(&row.image_url) {
            row.image_url.clear();
        }
    }
    props.champions.sort_by_key(|row| row.rank);
    Ok(MayhemList::new(props.query.patch, props.champions))
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
struct RecommendedChampion {
    id: u32,
    name: String,
    image_url: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ChampionReference {
    Named(RecommendedChampion),
    Id(u32),
}

#[derive(Deserialize)]
struct AugmentRow {
    id: u32,
    name: Option<String>,
    tier: u8,
    popular: f64,
    #[serde(default)]
    performance: Option<f64>,
    rarity: Option<u8>,
    desc: Option<String>,
    tooltip: Option<String>,
    #[serde(rename = "largeIcon")]
    large_icon: Option<String>,
    #[serde(rename = "smallIcon")]
    small_icon: Option<String>,
    champion_ids: Option<Vec<ChampionReference>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MayhemAugment {
    augment_id: u32,
    name: String,
    tier: u8,
    rarity: &'static str,
    description: Option<String>,
    icon: Option<String>,
    top_champions: Vec<RecommendedChampion>,
    #[serde(skip)]
    popular: f64,
    /// 1-based pick-rate position among every augment OP.GG lists for the page.
    #[serde(skip)]
    pick_rank: u16,
    #[serde(skip)]
    pick_total: u16,
    /// Same position by OP.GG's performance score; 0 when it has none.
    #[serde(skip)]
    performance_rank: u16,
    #[serde(skip)]
    performance_total: u16,
}

/// One augment as the in-game overlay needs it.
pub struct OverlayAugment {
    pub name: String,
    pub tier: u8,
    pub pick_rank: u16,
    pub pick_total: u16,
    pub performance_rank: u16,
    pub performance_total: u16,
}

/// The in-app lists show S through D (tiers 1..=5); only the overlay shows E.
const LOWEST_LISTED_TIER: u8 = 5;

/// OP.GG가 전용 그림 없는 증강에 넣는 기본 그림은 가끔 등급과 색이 다르다(예: 실버인데 _Gold).
fn generic_icon_for_rarity(url: String, rarity: &str) -> String {
    const PREFIX: &str = "GenericAbilityAugmentIcon_";
    let wanted = match rarity {
        "silver" => "Silver",
        "gold" => "Gold",
        _ => "Prismatic",
    };
    for variant in ["Silver", "Gold", "Prismatic"] {
        let from = format!("{PREFIX}{variant}.");
        if url.contains(&from) {
            return url.replacen(&from, &format!("{PREFIX}{wanted}."), 1);
        }
    }
    url
}

fn augments(payload: &str, overview: Option<&[MayhemChampionRow]>) -> Result<Vec<MayhemAugment>> {
    let rows: Vec<AugmentRow> = marked(payload, r#"{"data":[{"id":"#, r#"{"data":"#)?;
    let mut ids = HashSet::new();
    if rows.len() > MAX_ROWS
        || rows
            .iter()
            .any(|row| !ids.insert(row.id) || row.champion_ids.is_some() != overview.is_some())
    {
        return Err(Error::Invalid);
    }
    // Ranked before filtering, so hidden rows still count.
    let mut by_pick: Vec<usize> = (0..rows.len()).collect();
    by_pick.sort_by(|&a, &b| rows[b].popular.total_cmp(&rows[a].popular));
    let mut ranks = vec![0; rows.len()];
    for (position, index) in by_pick.into_iter().enumerate() {
        ranks[index] = position as u16 + 1;
    }
    let pick_total = rows.len() as u16;
    let mut by_performance: Vec<(usize, f64)> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| Some((index, row.performance?)))
        .collect();
    by_performance.sort_by(|a, b| b.1.total_cmp(&a.1));
    let performance_total = by_performance.len() as u16;
    let mut performance_ranks = vec![0; rows.len()];
    for (position, (index, _)) in by_performance.into_iter().enumerate() {
        performance_ranks[index] = position as u16 + 1;
    }
    let mut result = Vec::new();
    for ((row, pick_rank), performance_rank) in rows.into_iter().zip(ranks).zip(performance_ranks) {
        let Some(name) = row.name.filter(|name| !name.trim().is_empty()) else {
            continue;
        };
        // OP.GG publishes six grades, S through E.
        if row.tier > 5 {
            continue;
        }
        let rarity = match row.rarity {
            Some(1) => "silver",
            Some(4) => "gold",
            Some(8) => "prismatic",
            _ => continue,
        };
        if name.len() > 256 {
            return Err(Error::Invalid);
        }
        let top_champions = row
            .champion_ids
            .into_iter()
            .flatten()
            .take(4)
            .filter_map(|reference| match reference {
                ChampionReference::Named(champion) => Some(champion),
                ChampionReference::Id(id) => {
                    let row = overview?.iter().find(|row| row.champion_id == id)?;
                    Some(RecommendedChampion {
                        id,
                        name: row.name.clone(),
                        image_url: row.image_url.clone(),
                    })
                }
            })
            .map(|mut champion| {
                if !modes::safe_image(&champion.image_url) {
                    champion.image_url.clear();
                }
                champion
            })
            .collect();
        result.push(MayhemAugment {
            augment_id: row.id,
            name,
            tier: row.tier + 1,
            rarity,
            // OP.GG often leaves `desc` empty; `tooltip` has the text with "?" for numbers.
            description: row
                .desc
                .as_deref()
                .map(description)
                .transpose()?
                .filter(|text| !text.is_empty())
                .or_else(|| {
                    row.tooltip
                        .as_deref()
                        .and_then(|raw| description(raw).ok())
                        .filter(|text| !text.is_empty())
                }),
            icon: row
                .large_icon
                .filter(|url| modes::safe_image(url))
                .or(row.small_icon.filter(|url| modes::safe_image(url)))
                .map(|url| generic_icon_for_rarity(url, rarity)),
            top_champions,
            popular: row.popular,
            pick_rank,
            pick_total,
            performance_rank,
            performance_total,
        });
    }
    if result.is_empty() {
        return Err(Error::Invalid);
    }
    result.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then_with(|| b.popular.total_cmp(&a.popular))
    });
    Ok(result)
}

fn page_patch(payload: &str) -> Result<String> {
    let query: Patch = marked(payload, r#""query":{"#, r#""query":"#)?;
    modes::valid_patch(&query.patch)
        .then_some(query.patch)
        .ok_or(Error::Invalid)
}

fn overview_augments(payload: &str) -> Result<MayhemList<MayhemAugment>> {
    let patch = page_patch(payload)?;
    // The roster is only needed for recommendations that contain a numeric ID.
    let roster = champions(payload)
        .map(|list| list.entries)
        .unwrap_or_default();
    let mut list = augments(payload, Some(&roster))?;
    list.retain(|augment| augment.tier <= LOWEST_LISTED_TIER);
    Ok(MayhemList::new(patch, list))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MayhemBuildRow {
    assets: Vec<modes::Asset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    win_rate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pick_rate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    games: Option<u64>,
}

impl MayhemBuildRow {
    pub(super) fn with_stats(
        assets: Vec<modes::Asset>,
        win_rate: f64,
        pick_rate: f64,
        games: u64,
    ) -> Self {
        Self {
            assets,
            win_rate: Some(win_rate),
            pick_rate: Some(pick_rate),
            games: Some(games),
        }
    }
}

#[derive(Default)]
pub(super) struct MayhemBuildRows {
    pub(super) core_items: Vec<MayhemBuildRow>,
    pub(super) starter_items: Vec<MayhemBuildRow>,
    pub(super) boots: Vec<MayhemBuildRow>,
    pub(super) last_items: Vec<MayhemBuildRow>,
    pub(super) spells: Vec<MayhemBuildRow>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MayhemBuild {
    patch: String,
    champion: MayhemChampionRow,
    core_items: Vec<MayhemBuildRow>,
    starter_items: Vec<MayhemBuildRow>,
    boots: Vec<MayhemBuildRow>,
    last_items: Vec<MayhemBuildRow>,
    spells: Vec<MayhemBuildRow>,
    skill_priority: Vec<String>,
    skill_order: Vec<String>,
}

pub(super) async fn build(
    payload: &str,
    key: &str,
    load_rows: impl AsyncFnOnce(u32, &str) -> Result<MayhemBuildRows>,
) -> Result<MayhemBuild> {
    modes::verify_champion(payload, key)?;
    let list = champions(payload)?;
    let champion = list
        .entries
        .into_iter()
        .find(|row| row.key == key)
        .ok_or(Error::Invalid)?;
    let (tables, failed_tables) = modes::build_tables(payload, MODE);
    let MayhemBuildRows {
        mut core_items,
        starter_items,
        boots,
        last_items,
        mut spells,
    } = load_rows(champion.champion_id, &list.patch)
        .await
        .unwrap_or_default();
    let use_web_items = core_items.is_empty();
    let use_web_spells = spells.is_empty();
    if failed_tables.iter().any(|title| match title.as_str() {
        "핵심 빌드" => use_web_items,
        "소환사 주문" => use_web_spells,
        "스킬 빌드" => false,
        _ => use_web_items || use_web_spells,
    }) {
        return Err(Error::Invalid);
    }
    let mut skill_priority = Vec::new();
    let mut skill_order = Vec::new();
    for table in tables {
        let groups =
            match table.title.as_str() {
                "핵심 빌드" if use_web_items => &mut core_items,
                "소환사 주문" if use_web_spells => &mut spells,
                "스킬 빌드" if skill_priority.is_empty() && skill_order.is_empty() => {
                    if let Some(cell) = table.rows.into_iter().flatten().find(|cell| {
                        !cell.skill_priority.is_empty() || !cell.skill_order.is_empty()
                    }) {
                        skill_priority = cell.skill_priority;
                        skill_order = cell.skill_order;
                        skill_order.truncate(15);
                    }
                    continue;
                }
                _ => continue,
            };
        groups.extend(table.rows.into_iter().filter_map(|row| {
            let assets = row.into_iter().next()?.images;
            (!assets.is_empty()).then_some(MayhemBuildRow {
                assets,
                win_rate: None,
                pick_rate: None,
                games: None,
            })
        }));
    }
    Ok(MayhemBuild {
        patch: list.patch,
        champion,
        core_items,
        starter_items,
        boots,
        last_items,
        spells,
        skill_priority,
        skill_order,
    })
}

pub(super) type DetailCache<T> = Cache<(String, Option<String>), Option<T>>;

fn verify_requested_patch(payload: &str, patch: Option<&str>) -> Result<()> {
    if let Some(patch) = patch
        && page_patch(payload)? != patch
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

fn champion_augments(payload: &str, key: &str) -> Result<Vec<MayhemAugment>> {
    modes::verify_champion(payload, key)?;
    augments(payload, None)
}

impl Opgg {
    pub async fn mayhem_overlay_tiers(&self, champion_id: u32) -> Result<Vec<OverlayAugment>> {
        let list = self.mayhem_champions(None).await?;
        let champion = list
            .entries
            .into_iter()
            .find(|row| row.champion_id == champion_id)
            .ok_or(Error::Invalid)?;
        let rows = self
            .all_champion_augments(champion.key, Some(list.patch))
            .await?
            .unwrap_or_default();
        Ok(rows
            .into_iter()
            .map(|row| OverlayAugment {
                name: row.name,
                tier: row.tier,
                pick_rank: row.pick_rank,
                pick_total: row.pick_total,
                performance_rank: row.performance_rank,
                performance_total: row.performance_total,
            })
            .collect())
    }

    pub async fn mayhem_champions(
        &self,
        patch: Option<String>,
    ) -> Result<MayhemList<MayhemChampionRow>> {
        self.mayhem_overview(&self.mayhem_champions, patch, champions)
            .await
    }

    pub async fn mayhem_augments(
        &self,
        patch: Option<String>,
    ) -> Result<MayhemList<MayhemAugment>> {
        self.mayhem_overview(&self.mayhem_augments, patch, overview_augments)
            .await
    }

    async fn mayhem_overview<T: Clone>(
        &self,
        cache: &Cache<Option<String>, MayhemList<T>>,
        patch: Option<String>,
        parse: impl FnOnce(&str) -> Result<MayhemList<T>>,
    ) -> Result<MayhemList<T>> {
        let data = cache
            .get(patch.clone(), async {
                let versions = self.versions(VERSIONS_BASE).await.ok();
                let versions = versions.as_ref().map(|v| v.as_slice());
                let payload = self
                    .mayhem_payload(MODE, patch.as_deref(), versions)
                    .await?;
                Ok(parse(&payload)?.with_versions(versions))
            })
            .await?;
        Ok((*data).clone())
    }

    pub async fn mayhem_build(
        &self,
        key: String,
        patch: Option<String>,
    ) -> Result<Option<MayhemBuild>> {
        self.mayhem_detail(
            &self.mayhem_builds,
            key,
            patch,
            "build",
            async |payload, key| {
                build(payload, key, async |id, patch| {
                    self.mayhem_build_rows(id, patch).await
                })
                .await
            },
        )
        .await
    }

    pub async fn mayhem_champion_augments(
        &self,
        key: String,
        patch: Option<String>,
    ) -> Result<Option<Vec<MayhemAugment>>> {
        let mut augments = self.all_champion_augments(key, patch).await?;
        if let Some(augments) = &mut augments {
            augments.retain(|augment| augment.tier <= LOWEST_LISTED_TIER);
        }
        Ok(augments)
    }

    async fn all_champion_augments(
        &self,
        key: String,
        patch: Option<String>,
    ) -> Result<Option<Vec<MayhemAugment>>> {
        self.mayhem_detail(
            &self.mayhem_champion_augments,
            key,
            patch,
            "augments",
            async |payload, key| champion_augments(payload, key),
        )
        .await
    }

    async fn mayhem_detail<T: Clone>(
        &self,
        cache: &DetailCache<T>,
        key: String,
        patch: Option<String>,
        section: &str,
        parse: impl AsyncFnOnce(&str, &str) -> Result<T>,
    ) -> Result<Option<T>> {
        if !modes::safe_key(&key) {
            return Err(Error::Invalid);
        }
        let path = format!("{MODE}/{key}/{section}");
        let data = cache
            .get((key.clone(), patch.clone()), async {
                let versions = if patch.is_some() {
                    self.versions(VERSIONS_BASE).await.ok()
                } else {
                    None
                };
                let versions = versions.as_ref().map(|v| v.as_slice());
                match self.mayhem_payload(&path, patch.as_deref(), versions).await {
                    Ok(payload) => parse(&payload, &key).await.map(Some),
                    Err(Error::Status(404)) => Ok(None),
                    Err(error) => Err(error),
                }
            })
            .await?;
        Ok((*data).clone())
    }

    async fn mayhem_payload(
        &self,
        path: &str,
        patch: Option<&str>,
        versions: Option<&[String]>,
    ) -> Result<String> {
        let url = self.mayhem_url(path, patch, versions).await?;
        let payload = self.payload(url).await?;
        verify_requested_patch(&payload, patch)?;
        Ok(payload)
    }

    async fn mayhem_url(
        &self,
        path: &str,
        patch: Option<&str>,
        versions: Option<&[String]>,
    ) -> Result<String> {
        let url = format!("{BASE}/{path}");
        let Some(patch) = patch else { return Ok(url) };
        if !modes::valid_patch(patch) {
            return Err(Error::Invalid);
        }
        if let Some(versions) = versions
            && !versions.iter().any(|version| version == patch)
        {
            let latest = self
                .mayhem_champions
                .get(None, async {
                    let payload = self.payload(format!("{BASE}/{MODE}")).await?;
                    Ok(champions(&payload)?.with_versions(Some(versions)))
                })
                .await
                .map_err(|_| Error::Invalid)?;
            if latest.patch != patch {
                return Err(Error::Invalid);
            }
        }
        Ok(format!("{url}?patch={patch}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opgg::rsc;

    async fn build_without_api(payload: &str, key: &str) -> Result<MayhemBuild> {
        let opgg = Opgg {
            client: None,
            ..Opgg::default()
        };
        build(payload, key, async |id, patch| {
            opgg.mayhem_build_rows(id, patch).await
        })
        .await
    }

    #[tokio::test]
    async fn mayhem_urls_accept_the_latest_page_patch_when_versions_lag() {
        let opgg = Opgg {
            client: None,
            ..Opgg::default()
        };
        let versions = ["16.9".to_owned(), "16.22".to_owned(), "16.22".to_owned()];
        let payload = rsc(include_str!("../fixtures/opgg-mayhem-list.html")).unwrap();
        let latest = opgg
            .mayhem_champions
            .get(None, async {
                Ok(champions(&payload)?.with_versions(Some(&versions)))
            })
            .await
            .unwrap();
        assert_eq!(latest.patch, "16.23");
        assert_eq!(latest.versions, ["16.23", "16.22", "16.9"]);
        assert_eq!(
            overview_augments(&payload)
                .unwrap()
                .with_versions(Some(&versions))
                .versions,
            latest.versions
        );

        for path in [MODE, "aram-mayhem/ahri/build", "aram-mayhem/ahri/augments"] {
            for patch in ["16.22", "16.23"] {
                assert_eq!(
                    opgg.mayhem_url(path, Some(patch), Some(&versions))
                        .await
                        .unwrap(),
                    format!("https://op.gg/ko/lol/modes/{path}?patch={patch}")
                );
            }
            assert_eq!(
                opgg.mayhem_url(path, None, Some(&versions)).await.unwrap(),
                format!("https://op.gg/ko/lol/modes/{path}")
            );
            assert!(matches!(
                opgg.mayhem_url(path, Some("16.21"), Some(&versions)).await,
                Err(Error::Invalid)
            ));
            assert!(matches!(
                opgg.mayhem_url(path, Some("16.22&other=1"), None).await,
                Err(Error::Invalid)
            ));
        }
    }

    #[tokio::test]
    async fn overview_falls_back_to_the_page_patch_when_versions_are_unavailable() {
        let opgg = Opgg {
            client: None,
            ..Opgg::default()
        };
        let versions = opgg.versions(VERSIONS_BASE).await;
        assert!(matches!(versions, Err(Error::Unavailable)));
        let versions = versions.as_ref().ok().map(|v| v.as_slice());
        let payload = rsc(include_str!("../fixtures/opgg-mayhem-list.html")).unwrap();
        assert_eq!(
            champions(&payload)
                .unwrap()
                .with_versions(versions)
                .versions,
            ["16.23"]
        );
        assert_eq!(
            overview_augments(&payload)
                .unwrap()
                .with_versions(versions)
                .versions,
            ["16.23"]
        );
        assert_eq!(
            champions(&payload)
                .unwrap()
                .with_versions(Some(&[
                    "16.9".to_owned(),
                    "16.23".to_owned(),
                    "16.22".to_owned()
                ]))
                .versions,
            ["16.23", "16.22", "16.9"]
        );
    }

    #[test]
    fn overview_and_build_pages_must_match_the_requested_patch() {
        for html in [
            include_str!("../fixtures/opgg-mayhem-list.html"),
            include_str!("../fixtures/opgg-mayhem-build.html"),
        ] {
            let payload = rsc(html).unwrap();
            assert!(verify_requested_patch(&payload, Some("16.23")).is_ok());
            assert!(matches!(
                verify_requested_patch(&payload, Some("16.22")),
                Err(Error::Invalid)
            ));
        }
    }

    #[test]
    fn overview_uses_champion_ranks_and_mode_wide_augments() {
        let payload = rsc(include_str!("../fixtures/opgg-mayhem-list.html")).unwrap();
        let list = champions(&payload).unwrap();
        assert_eq!(list.patch, "16.23");
        let first = &list.entries[0];
        assert_eq!((first.champion_id, first.rank, first.tier), (103, 17, 1));
        let first = serde_json::to_value(first).unwrap();
        assert_eq!(first["championId"], 103);
        assert!(first["imageUrl"].as_str().unwrap().ends_with("/Ahri.png"));

        let list = overview_augments(&payload).unwrap();
        assert_eq!(list.patch, "16.23");
        let augments = list.entries;
        assert_eq!(augments.len(), 2);
        assert_eq!((augments[0].augment_id, augments[0].tier), (3176, 1));
        assert_eq!(augments[1].tier, 5);
        assert_eq!(augments[0].top_champions.len(), 4);
        assert_eq!(augments[0].top_champions[0].id, 81);
        assert!(augments[0].icon.is_some());
        assert!(
            augments[0]
                .description
                .as_deref()
                .is_some_and(|s| !s.contains('<'))
        );
        assert!(augments[1].description.is_some());
        assert!(super::augments(&payload, None).is_err());
        assert!(champions(&payload.replace("ahri", "../ahri")).is_err());
    }

    #[test]
    fn overview_parses_each_tab_when_the_other_is_invalid() {
        let payload = rsc(include_str!("../fixtures/opgg-mayhem-list.html")).unwrap();
        let bad_augments = payload.replace(r#""data":[{"id":"#, r#""data":[{"broken":"#);
        assert!(overview_augments(&bad_augments).is_err());
        assert!(champions(&bad_augments).is_ok());

        let bad_champions = payload.replace(r#""rank":17"#, r#""rank":"17""#);
        assert!(champions(&bad_champions).is_err());
        let augments = overview_augments(&bad_champions).unwrap();
        assert_eq!(augments.patch, "16.23");
        assert_eq!(augments.entries[0].top_champions[0].id, 81);
    }

    #[tokio::test]
    async fn api_failure_preserves_web_item_combinations_and_spell_pairs_without_stats() {
        let payload = rsc(include_str!("../fixtures/opgg-mayhem-build.html")).unwrap();
        let detail = build_without_api(&payload, "ahri").await.unwrap();
        assert_eq!(detail.champion.name, "아리");
        assert_eq!(
            detail
                .core_items
                .iter()
                .map(|row| row.assets.len())
                .collect::<Vec<_>>(),
            [3, 3]
        );
        assert_eq!(
            detail
                .spells
                .iter()
                .map(|row| row.assets.len())
                .collect::<Vec<_>>(),
            [2, 2]
        );
        let detail = serde_json::to_value(detail).unwrap();
        assert_eq!(detail["coreItems"][0]["assets"][1]["name"], "폭풍 쇄도");
        assert_eq!(detail["spells"][0]["assets"][1]["name"], "표식");
        assert_eq!(detail["spells"][1]["assets"][1]["name"], "점화");
        for group in ["coreItems", "spells"] {
            for row in detail[group].as_array().unwrap() {
                for field in ["winRate", "pickRate", "games"] {
                    assert!(row.get(field).is_none());
                }
            }
        }
        assert_eq!(detail["skillPriority"], serde_json::json!([]));
        assert_eq!(detail["skillOrder"], serde_json::json!([]));
        assert!(build_without_api(&payload, "garen").await.is_err());
    }

    #[tokio::test]
    async fn build_reads_skill_steps_and_only_summoner_spells_from_saved_page() {
        let payload = rsc(include_str!("fixtures/opgg-mayhem-skill-build.html")).unwrap();
        let detail = build_without_api(&payload, "ahri").await.unwrap();
        assert_eq!(detail.skill_priority, ["Q", "W", "E"]);
        assert_eq!(
            detail.skill_order,
            [
                "Q", "W", "E", "Q", "Q", "R", "Q", "W", "Q", "W", "R", "W", "W", "E", "E"
            ]
        );
        let detail = serde_json::to_value(detail).unwrap();
        assert_eq!(detail["coreItems"].as_array().unwrap().len(), 5);
        let spells = detail["spells"].as_array().unwrap();
        let names: Vec<Vec<_>> = spells
            .iter()
            .map(|group| {
                group["assets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|asset| asset["name"].as_str().unwrap())
                    .collect()
            })
            .collect();
        assert_eq!(names, [vec!["점멸", "표식"], vec!["점멸", "점화"]]);
    }

    #[tokio::test]
    async fn required_build_table_failures_allow_cache_retry() {
        let payload = rsc(include_str!("../fixtures/opgg-mayhem-build.html")).unwrap();
        let cache = Cache::new(1);
        let missing_items = payload.replace("Builds Table", "Unknown Table");
        assert!(matches!(
            cache
                .get("ahri", build_without_api(&missing_items, "ahri"))
                .await,
            Err(Error::Invalid)
        ));

        let broken_spells = payload.replacen(r#""td""#, r#""div""#, 1);
        let (tables, failed) = modes::build_tables(&broken_spells, MODE);
        assert!(tables.iter().any(|table| table.title == "소환사 주문"));
        assert_eq!(failed, ["소환사 주문"]);
        assert!(matches!(
            cache
                .get("ahri", build_without_api(&broken_spells, "ahri"))
                .await,
            Err(Error::Invalid)
        ));

        let recovered = cache
            .get("ahri", build_without_api(&payload, "ahri"))
            .await
            .unwrap();
        assert_eq!(recovered.core_items.len(), 2);
        assert_eq!(recovered.spells.len(), 2);
    }

    #[tokio::test]
    async fn champion_augments_reject_a_different_build_patch() {
        let build_page = rsc(include_str!("../fixtures/opgg-mayhem-build.html")).unwrap();
        let detail = build_without_api(&build_page, "ahri").await.unwrap();
        let metadata = build_page.split_once("\n2:").unwrap().0;
        let augment_rows = rsc(include_str!("fixtures/opgg-mayhem.html")).unwrap();
        let payload = format!("{metadata}\n{augment_rows}");
        assert!(champion_augments(&payload, "ahri").is_ok());
        assert!(verify_requested_patch(&payload, Some(&detail.patch)).is_ok());
        let next_patch = payload.replace(r#""patch":"16.23""#, r#""patch":"16.24""#);
        assert!(matches!(
            verify_requested_patch(&next_patch, Some(&detail.patch)),
            Err(Error::Invalid)
        ));
        assert!(verify_requested_patch(&next_patch, None).is_ok());
    }

    #[test]
    fn champion_augments_keep_d_tier_and_safe_icons() {
        let payload = rsc(include_str!("fixtures/opgg-mayhem.html")).unwrap();
        let rows = augments(&payload, None).unwrap();
        assert_eq!(
            rows.iter()
                .map(|r| (r.augment_id, r.tier))
                .collect::<Vec<_>>(),
            [(3150, 1), (1238, 1), (1072, 5), (1051, 6)]
        );
        // Ranks count every listed augment, including any dropped.
        assert_eq!(
            rows.iter()
                .map(|r| (r.pick_rank, r.pick_total))
                .collect::<Vec<_>>(),
            [(1, 5), (2, 5), (3, 5), (4, 5)]
        );
        assert!(rows.iter().all(|r| r.performance_total == 5));
        assert!(rows.iter().all(|r| (1..=5).contains(&r.performance_rank)));
        assert_eq!(rows[1].rarity, "gold");
        assert_eq!(
            generic_icon_for_rarity(
                "https://x/augment/GenericAbilityAugmentIcon_Gold.png?v=1".into(),
                "silver"
            ),
            "https://x/augment/GenericAbilityAugmentIcon_Silver.png?v=1"
        );
        assert_eq!(
            generic_icon_for_rarity("https://x/augment/zealot_large.png".into(), "silver"),
            "https://x/augment/zealot_large.png"
        );
        assert_eq!(rows[1].name, "전환: 프리즘");
        let desc = rows[0].description.as_deref().unwrap();
        assert!(desc.contains("\n\n"));
        assert!(!desc.contains('<'));
        let bad_host = payload.replace(
            "opgg-static.akamaized.net/",
            "opgg-static.akamaized.net.example/",
        );
        assert!(
            augments(&bad_host, None)
                .unwrap()
                .iter()
                .all(|row| row.icon.is_none())
        );
        // Rows with an unknown rarity are dropped; only the E row has another one.
        let unknown = augments(&payload.replace("\"rarity\":4", "\"rarity\":7"), None).unwrap();
        assert_eq!(
            unknown.iter().map(|r| r.augment_id).collect::<Vec<_>>(),
            [1051]
        );
    }
}
