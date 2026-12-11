//! JSON transport and conversion for Arena, ARAM, and Mayhem build rows.
use super::*;
use crate::opgg::mayhem::{MayhemBuildRow, MayhemBuildRows};

const API: &str = "https://lol-api-champion.op.gg/api";

#[derive(Clone, Deserialize)]
struct Envelope<T> {
    data: T,
    #[serde(default)]
    meta: Value,
}

#[derive(Deserialize)]
struct Ability {
    key: String,
    name: String,
    image_url: String,
}

#[derive(Deserialize)]
struct Metadata {
    id: u32,
    name: String,
    #[serde(default)]
    key: String,
    #[serde(default, alias = "largeIcon")]
    image_url: String,
    #[serde(default)]
    desc: String,
    #[serde(default)]
    spells: Vec<Ability>,
}

type Catalog = HashMap<u32, Metadata>;

pub(in crate::opgg) struct ApiCache {
    meta: Cache<&'static str, Catalog>,
    versions: Cache<String, Vec<String>>,
    lists: Cache<String, Vec<Value>>,
    details: Cache<String, Envelope<Value>>,
}

impl Default for ApiCache {
    fn default() -> Self {
        Self {
            meta: Cache::with_ttl(5, Duration::from_secs(6 * 3600)),
            versions: Cache::new(4),
            lists: Cache::new(16),
            details: Cache::new(16),
        }
    }
}

fn catalog(kind: &str, rows: Vec<Metadata>) -> Result<Catalog> {
    let mut catalog = Catalog::new();
    for mut row in rows {
        if kind == "champions" {
            if row.id >= 10000 {
                continue;
            }
            row.key.retain(|c| c.is_ascii_alphanumeric());
            row.key.make_ascii_lowercase();
            if !safe_key(&row.key) {
                return Err(Error::Invalid);
            }
        }
        // The item catalog includes retired placeholders with empty localized names.
        if kind == "items" && row.name.is_empty() {
            continue;
        }
        if row.name.len() > 256 || row.name.is_empty() {
            return Err(Error::Invalid);
        }
        if !safe_image(&row.image_url) {
            row.image_url.clear();
        }
        if catalog.insert(row.id, row).is_some() {
            return Err(Error::Invalid);
        }
    }
    if catalog.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(catalog)
}

impl ModeQuery {
    fn tier(&self, mode: &str) -> Result<&str> {
        if !matches!(self.region.as_str(), "kr" | "global")
            || self.patch.as_ref().is_some_and(|p| !valid_patch(p))
        {
            return Err(Error::Invalid);
        }
        match (mode, self.tier.as_deref()) {
            ("arena", None) => Ok("all"),
            ("aram", Some(t)) if TIERS.contains(&t) => Ok(t),
            _ => Err(Error::Invalid),
        }
    }
}

impl Opgg {
    async fn json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        Ok(self.json_envelope(path).await?.data)
    }

    async fn json_envelope<T: DeserializeOwned>(&self, path: &str) -> Result<Envelope<T>> {
        let body = self.response_body(format!("{API}/{path}")).await?;
        serde_json::from_slice(&body).map_err(|_| Error::Invalid)
    }

    async fn meta(&self, kind: &'static str) -> Result<Arc<Catalog>> {
        self.api
            .meta
            .get(kind, async {
                catalog(kind, self.json(&format!("meta/{kind}?hl=ko_KR")).await?)
            })
            .await
    }

    pub(in crate::opgg) async fn versions(&self, base: &str) -> Result<Arc<Vec<String>>> {
        let path = format!("{base}/versions");
        self.api
            .versions
            .get(path.clone(), async {
                let versions: Vec<String> = self.json(&path).await?;
                if versions.is_empty()
                    || versions.len() > MAX_ROWS
                    || versions.iter().any(|p| !valid_patch(p))
                {
                    return Err(Error::Invalid);
                }
                Ok(versions)
            })
            .await
    }

    pub async fn mode_list(&self, mode: &str, query: ModeQuery) -> Result<ModeList> {
        let tier = query.tier(mode)?;
        let base = format!("{}/champions/{mode}", query.region);
        let versions = self.versions(&base).await?;
        let patch = query.patch.as_ref().unwrap_or(&versions[0]);
        if !versions.contains(patch) {
            return Err(Error::Invalid);
        }
        let path = format!("{base}?tier={tier}&version={patch}");
        let rows = self
            .api
            .lists
            .get(path.clone(), async { self.json(&path).await })
            .await?;
        let champs = self.meta("champions").await?;
        let entries = match entries(mode, &rows, &champs) {
            Ok(entries) => entries,
            Err(error) => {
                self.api.lists.discard(&rows).await;
                return Err(error);
            }
        };
        Ok(ModeList {
            entries,
            patch: patch.clone(),
            versions: versions.as_ref().clone(),
        })
    }

    async fn detail(
        &self,
        mode: &str,
        key: &str,
        query: &ModeQuery,
    ) -> Result<(Arc<Envelope<Value>>, Arc<Catalog>, String)> {
        let tier = query.tier(mode)?;
        if !safe_key(key) {
            return Err(Error::Invalid);
        }
        let champs = self.meta("champions").await?;
        let id = champs
            .values()
            .find(|c| c.key == key)
            .ok_or(Error::Invalid)?
            .id;
        let base = format!("{}/champions/{mode}", query.region);
        let patch = match &query.patch {
            Some(patch) => patch.clone(),
            None => self.versions(&base).await?[0].clone(),
        };
        let position = if mode == "aram" { "/none" } else { "" };
        let path = format!("{base}/{id}{position}?tier={tier}&version={patch}");
        let data = self.champion_detail(path, id).await?;
        Ok((data, champs, patch))
    }

    async fn champion_detail(&self, path: String, id: u32) -> Result<Arc<Envelope<Value>>> {
        self.api
            .details
            .get(path.clone(), async {
                let response: Envelope<Value> = self.json_envelope(&path).await?;
                if response.data["summary"]["id"].as_u64() != Some(id.into()) {
                    return Err(Error::Invalid);
                }
                Ok(response)
            })
            .await
    }

    pub(in crate::opgg) async fn mayhem_build_rows(
        &self,
        id: u32,
        patch: &str,
    ) -> Result<MayhemBuildRows> {
        let path = format!("kr/champions/aram/{id}/none?tier=emerald_plus&version={patch}");
        let response = self.champion_detail(path, id).await?;
        if response.meta["version"]
            .as_str()
            .is_some_and(|version| version != patch)
        {
            return Err(Error::Invalid);
        }
        let (items, spells) = tokio::join!(self.meta("items"), self.meta("spells"));
        // The Rift-style Mayhem screen has room for six core builds.
        let core_items = items.as_ref().map_or(Ok(Vec::new()), |meta| {
            mayhem_rows(&response.data, "core_items", meta, 6)
        });
        let spells = spells.map_or(Ok(Vec::new()), |meta| {
            mayhem_rows(&response.data, "summoner_spells", &meta, 2)
        });
        if core_items.is_err() || spells.is_err() {
            self.api.details.discard(&response).await;
        }
        let optional_items = |field, limit| {
            items.as_ref().map_or_else(
                |_| Vec::new(),
                |meta| mayhem_rows(&response.data, field, meta, limit).unwrap_or_default(),
            )
        };
        Ok(MayhemBuildRows {
            core_items: core_items.unwrap_or_default(),
            starter_items: optional_items("starter_items", 2),
            boots: optional_items("boots", 3),
            last_items: optional_items("last_items", 10),
            spells: spells.unwrap_or_default(),
        })
    }

    pub async fn mode_build(&self, mode: &str, key: &str, query: ModeQuery) -> Result<ModeBuild> {
        let (response, champs, patch) = self.detail(mode, key, &query).await?;
        let items = self.meta("items").await?;
        let (spells, runes) = if mode == "aram" {
            (
                Some(self.meta("spells").await?),
                Some(self.meta("runes").await?),
            )
        } else {
            (None, None)
        };
        let result = build(
            mode,
            &response.data,
            patch,
            &champs,
            &items,
            spells.as_deref(),
            runes.as_deref(),
        );
        if !result
            .as_ref()
            .is_ok_and(|build| build.failed_tables.is_empty())
        {
            self.api.details.discard(&response).await;
        }
        result
    }

    pub async fn mode_augments(&self, key: &str, query: ModeQuery) -> Result<Vec<ArenaAugment>> {
        let (response, _, _) = self.detail("arena", key, &query).await?;
        let meta = self.meta("augments").await?;
        let result = augments(&response.data, &meta);
        if result.is_err() {
            self.api.details.discard(&response).await;
        }
        result
    }
}

#[derive(Deserialize)]
struct Summary {
    id: u32,
    average_stats: Option<Stats>,
}

#[derive(Deserialize)]
struct Stats {
    rank: Option<u32>,
    tier: Option<u8>,
    pick_rate: Option<f64>,
    win_rate: Option<f64>,
    win: Option<u32>,
    play: u32,
    ban_rate: Option<f64>,
    first_place: Option<u32>,
    total_place: Option<u32>,
    tier_data: Option<TierData>,
}

#[derive(Deserialize)]
struct TierData {
    rank: Option<u32>,
    rank_prev_patch: Option<u32>,
}

impl TierData {
    /// Previous patch rank minus current rank; `None` for champions without both ranks.
    fn rank_change(&self) -> Option<i32> {
        let rank = self.rank.filter(|rank| *rank > 0)?;
        let previous = self.rank_prev_patch.filter(|rank| *rank > 0)?;
        i32::try_from(i64::from(previous) - i64::from(rank)).ok()
    }
}

fn rate(value: f64) -> Result<f64> {
    if (0.0..=1.0).contains(&value) {
        Ok(value)
    } else {
        Err(Error::Invalid)
    }
}

fn average(count: u32, play: u32) -> Result<f64> {
    if play == 0 {
        return Err(Error::Invalid);
    }
    Ok(f64::from(count) / f64::from(play))
}

fn champion(mode: &str, id: u32, stats: &Stats, champs: &Catalog) -> Result<ModeChampion> {
    let meta = champs.get(&id).ok_or(Error::Invalid)?;
    let win_rate = if mode == "arena" {
        Some(rate(average(
            stats.win.ok_or(Error::Invalid)?,
            stats.play,
        )?)?)
    } else {
        stats.win_rate.map(rate).transpose()?
    };
    let avg_place = if mode == "arena" {
        stats
            .total_place
            .map(|total_place| average(total_place, stats.play))
            .transpose()?
    } else {
        None
    };
    Ok(ModeChampion {
        id,
        key: meta.key.clone(),
        name: meta.name.clone(),
        image_url: meta.image_url.clone(),
        tier: stats.tier,
        rank: stats.rank,
        rank_change: stats.tier_data.as_ref().and_then(TierData::rank_change),
        avg_place,
        win_rate,
        pick_rate: stats.pick_rate.map(rate).transpose()?,
    })
}

fn entries(mode: &str, rows: &[Value], champs: &Catalog) -> Result<Vec<ModeChampion>> {
    if rows.len() > MAX_ROWS {
        return Err(Error::Invalid);
    }
    let mut entries = Vec::new();
    for row in rows {
        let Ok(Summary {
            id,
            average_stats: Some(stats),
        }) = Summary::deserialize(row)
        else {
            continue;
        };
        let has_wins = if mode == "arena" {
            stats.win.is_some_and(|win| win > 0)
        } else {
            stats.win_rate.is_some_and(|rate| rate > 0.0)
        };
        if id >= 10000
            || stats.play == 0
            || !has_wins
            || !stats.pick_rate.is_some_and(|rate| rate > 0.0)
        {
            continue;
        }
        if let Ok(entry) = champion(mode, id, &stats, champs) {
            entries.push(entry);
        }
    }
    entries.sort_by_key(|c| c.rank.filter(|r| *r > 0).unwrap_or(u32::MAX));
    Ok(entries)
}

fn rows<'a>(data: &'a Value, field: &str) -> Result<&'a [Value]> {
    let rows = data[field].as_array().ok_or(Error::Invalid)?;
    if rows.len() > MAX_ROWS {
        return Err(Error::Invalid);
    }
    Ok(rows)
}

fn optional_rows<'a>(data: &'a Value, field: &str) -> Result<&'a [Value]> {
    if data[field].is_null() {
        Ok(&[])
    } else {
        rows(data, field)
    }
}

fn number(row: &Value, field: &str) -> Result<u32> {
    row[field]
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .ok_or(Error::Invalid)
}

fn fraction(row: &Value, field: &str) -> Result<f64> {
    rate(row[field].as_f64().ok_or(Error::Invalid)?)
}

fn text_cell(text: String) -> Cell {
    Cell {
        text: vec![text],
        ..Default::default()
    }
}

fn skills(row: &Value, field: &str) -> Result<Vec<String>> {
    let mut result = Vec::new();
    for step in rows(row, field)? {
        match step.as_str() {
            Some(s @ ("Q" | "W" | "E" | "R")) => result.push(s.to_owned()),
            _ => return Err(Error::Invalid),
        }
    }
    if result.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(result)
}

fn skill_cell(data: &Value, row: &Value, abilities: &[Ability]) -> Result<Cell> {
    let skill_order = skills(row, "order")?;
    let mut skill_priority = Vec::new();
    for mastery in rows(data, "skill_masteries").unwrap_or_default() {
        if rows(mastery, "builds")
            .unwrap_or_default()
            .iter()
            .any(|b| b["order"] == row["order"])
            && let Ok(ids) = skills(mastery, "ids")
        {
            skill_priority = ids;
            break;
        }
    }
    let text = skill_priority.iter().chain(&skill_order).cloned().collect();
    let images = skill_priority
        .iter()
        .filter_map(|key| {
            let spell = abilities
                .iter()
                .find(|spell| spell.key == *key && safe_image(&spell.image_url))?;
            Some(Asset {
                name: spell.name.clone(),
                image_url: spell.image_url.clone(),
            })
        })
        .collect();
    Ok(Cell {
        skill_order,
        skill_priority,
        text,
        images,
    })
}

fn asset_ids(row: &Value) -> Result<Vec<u32>> {
    rows(row, "ids")?
        .iter()
        .map(|id| {
            id.as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .ok_or(Error::Invalid)
        })
        .collect()
}

fn asset_cell(ids: &[u32], meta: &Catalog, title: &str) -> Result<Cell> {
    if ids.is_empty() {
        return Err(Error::Invalid);
    }
    let mut cell = Cell::default();
    for id in ids {
        // Skip ids missing from a stale meta catalog instead of failing the screen.
        let asset = meta.get(id).ok_or(Error::Invalid)?;
        if title == "신발"
            || asset.image_url.is_empty()
            || (title == "프리즘 아이템" && ids.len() == 1)
        {
            cell.text.push(asset.name.clone());
        }
        if !asset.image_url.is_empty() {
            cell.images.push(Asset {
                name: asset.name.clone(),
                image_url: asset.image_url.clone(),
            });
        }
    }
    Ok(cell)
}

fn starter_rows(rows: &[Value], meta: &Catalog, require_images: bool) -> Vec<StarterRow> {
    merge_starter_rows(rows.iter().filter_map(|row| {
        let mut ids = asset_ids(row).ok()?;
        ids.retain(|&id| id != HEALTH_POTION_ID);
        ids.sort_by_key(|&id| id == REFILLABLE_POTION_ID);
        let items = asset_cell(&ids, meta, "").ok()?;
        if require_images && !items.text.is_empty() {
            return None;
        }
        let play = number(row, "play").ok()?;
        let win = number(row, "win").ok()?;
        if play == 0 || win > play {
            return None;
        }
        Some(StarterRow {
            ids,
            items,
            stats: Some(StarterStats {
                play: play.into(),
                win: win.into(),
                pick_rate: fraction(row, "pick_rate").ok()?,
            }),
        })
    }))
}

fn mayhem_rows(
    data: &Value,
    field: &str,
    meta: &Catalog,
    limit: usize,
) -> Result<Vec<MayhemBuildRow>> {
    let rows = rows(data, field)?;
    if field == "starter_items" {
        return Ok(starter_rows(rows, meta, true)
            .into_iter()
            .take(limit)
            .filter_map(|row| {
                let stats = row.stats?;
                Some(MayhemBuildRow::with_stats(
                    row.items.images,
                    stats.win_rate(),
                    stats.pick_rate,
                    stats.play,
                ))
            })
            .collect());
    }
    // Like the OP.GG app: Mayhem reuses ARAM data minus any spell pair with Exhaust (3).
    let allowed = |row: &&Value| {
        field != "summoner_spells"
            || !asset_ids(row).is_ok_and(|ids| ids.iter().any(|id| *id == 3))
    };
    let result: Vec<_> = rows
        .iter()
        .filter(allowed)
        .filter_map(|row| {
            let cell = asset_cell(&asset_ids(row).ok()?, meta, "").ok()?;
            if !cell.text.is_empty() {
                return None;
            }
            let games = number(row, "play").ok()?;
            let win_rate = rate(average(number(row, "win").ok()?, games).ok()?).ok()?;
            let pick_rate = fraction(row, "pick_rate").ok()?;
            Some(MayhemBuildRow::with_stats(
                cell.images,
                win_rate,
                pick_rate,
                games.into(),
            ))
        })
        .take(limit)
        .collect();
    if result.is_empty() && rows.iter().any(|row| allowed(&row)) {
        return Err(Error::Invalid);
    }
    Ok(result)
}

fn table(
    mode: &str,
    data: &Value,
    title: &str,
    meta: &Catalog,
    abilities: &[Ability],
) -> Result<BuildTable> {
    let field = match title {
        "소환사 주문" => "summoner_spells",
        "시작 아이템" => "starter_items",
        "신발" => "boots",
        "스킬 빌드" => "skills",
        "핵심 빌드" => "core_items",
        "프리즘 아이템" => "prism_items",
        _ => return Err(Error::Invalid),
    };
    let mut headers = vec![title.to_owned()];
    let placement = mode == "arena" && field != "skills";
    if placement {
        headers.extend(["평균 순위".into(), "1등 확률".into()]);
    }
    headers.extend(["픽률".into(), "승률".into()]);
    let rows = optional_rows(data, field)?;
    let mut result = if mode == "aram" && field == "starter_items" {
        starter_rows(rows, meta, false)
            .into_iter()
            .filter_map(|row| Some(row.stats?.into_cells(row.items)))
            .collect()
    } else {
        rows.iter()
            .filter_map(|row| table_row(data, row, field, title, meta, abilities, placement).ok())
            .collect::<Vec<_>>()
    };
    if mode == "arena"
        && field == "core_items"
        && !result.iter().flatten().any(|cell| !cell.images.is_empty())
    {
        let excluded = ["boots", "prism_items"]
            .into_iter()
            .flat_map(|field| optional_rows(data, field).unwrap_or_default())
            .filter_map(|row| asset_ids(row).ok())
            .flatten()
            .collect::<std::collections::HashSet<_>>();
        let fallback = optional_rows(data, "last_items")
            .unwrap_or_default()
            .iter()
            .filter_map(|row| {
                let ids = asset_ids(row).ok()?;
                let [id] = ids.as_slice() else {
                    return None;
                };
                if excluded.contains(id) {
                    return None;
                }
                let cells =
                    table_row(data, row, "last_items", title, meta, abilities, placement).ok()?;
                cells.first().filter(|cell| !cell.images.is_empty())?;
                Some(cells)
            })
            .collect::<Vec<_>>();
        if !fallback.is_empty() {
            result = fallback;
        }
    }
    if result.is_empty() && !data[field].is_null() {
        result.push(vec![text_cell("데이터가 존재하지 않습니다.".into())]);
    }
    Ok(BuildTable {
        title: title.into(),
        headers,
        rows: result,
    })
}

fn table_row(
    data: &Value,
    row: &Value,
    field: &str,
    title: &str,
    meta: &Catalog,
    abilities: &[Ability],
    placement: bool,
) -> Result<Vec<Cell>> {
    let first = if field == "skills" {
        skill_cell(data, row, abilities)?
    } else {
        asset_cell(&asset_ids(row)?, meta, title)?
    };
    let mut cells = vec![first];
    let play = number(row, "play")?;
    if placement {
        cells.push(text_cell(format!(
            "{:.2}",
            average(number(row, "total_place")?, play)?
        )));
        cells.push(text_cell(percent(rate(average(
            number(row, "first_place")?,
            play,
        )?)?)));
    }
    let mut picked = text_cell(percent(fraction(row, "pick_rate")?));
    picked.text.push(games(play.into()));
    cells.push(picked);
    cells.push(text_cell(percent(rate(average(
        number(row, "win")?,
        play,
    )?)?)));
    Ok(cells)
}

fn build(
    mode: &str,
    data: &Value,
    patch: String,
    champs: &Catalog,
    items: &Catalog,
    spells: Option<&Catalog>,
    rune_meta: Option<&Catalog>,
) -> Result<ModeBuild> {
    let summary = Summary::deserialize(&data["summary"]).map_err(|_| Error::Invalid)?;
    let s = summary.average_stats.ok_or(Error::Invalid)?;
    let champion = champion(mode, summary.id, &s, champs)?;
    let abilities = &champs.get(&summary.id).ok_or(Error::Invalid)?.spells;
    let mut teammates = Vec::new();
    let mut runes = Vec::new();
    let stats = if mode == "arena" {
        teammates.extend(
            rows(data, "synergies")
                .unwrap_or_default()
                .iter()
                .filter_map(|row| teammate(row, champs).ok()),
        );
        Some(ArenaStats {
            avg_place: average(s.total_place.ok_or(Error::Invalid)?, s.play)?,
            first_place: rate(average(s.first_place.ok_or(Error::Invalid)?, s.play)?)?,
            // The existing UI consumes ban_rate in percentage points.
            ban_rate: 100.0 * rate(s.ban_rate.unwrap_or_default())?,
        })
    } else {
        let meta = rune_meta.ok_or(Error::Invalid)?;
        if data["rune_pages"].is_null() {
            runes.extend(
                rows(data, "runes")
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|row| rune_build(row, meta).ok()),
            );
        } else {
            runes.extend(
                rows(data, "rune_pages")
                    .unwrap_or_default()
                    .iter()
                    .flat_map(|page| rows(page, "builds").unwrap_or_default())
                    .filter_map(|row| rune_build(row, meta).ok())
                    .take(MAX_ROWS),
            );
        }
        None
    };
    let mut tables = Vec::new();
    let mut failed_tables = Vec::new();
    for &title in if mode == "arena" {
        ARENA_TABLES
    } else {
        ARAM_TABLES
    } {
        let meta = if title == "소환사 주문" {
            spells.ok_or(Error::Invalid)?
        } else {
            items
        };
        match table(mode, data, title, meta, abilities) {
            Ok(value) => tables.push(value),
            Err(_) => failed_tables.push(title.to_owned()),
        }
    }
    Ok(ModeBuild {
        champion,
        patch,
        stats,
        teammates,
        runes,
        tables,
        failed_tables,
    })
}

fn teammate(row: &Value, champs: &Catalog) -> Result<Teammate> {
    let champion_id = number(row, "champion_id")?;
    let meta = champs.get(&champion_id).ok_or(Error::Invalid)?;
    Ok(Teammate {
        champion_id,
        champion_key: meta.key.clone(),
        champion_name: meta.name.clone(),
        champion_image_url: meta.image_url.clone(),
        avg_place: average(number(row, "total_place")?, number(row, "play")?)?,
        play: number(row, "play")?,
        pick_rate: rate(row["pick_rate"].as_f64().ok_or(Error::Invalid)?)?,
        first_place_rate: rate(average(number(row, "first_place")?, number(row, "play")?)?)?,
    })
}

fn rune_build(row: &Value, meta: &Catalog) -> Result<RuneBuild> {
    let ids = |key: &str| -> Result<Vec<u32>> {
        rows(row, key)?
            .iter()
            .map(|v| u32::deserialize(v).map_err(|_| Error::Invalid))
            .collect()
    };
    let primary_rune_ids = ids("primary_rune_ids")?;
    let secondary_rune_ids = ids("secondary_rune_ids")?;
    // Stat shards are separate from the rune metadata catalog.
    if primary_rune_ids.is_empty()
        || secondary_rune_ids.is_empty()
        || primary_rune_ids
            .iter()
            .chain(&secondary_rune_ids)
            .any(|id| !meta.contains_key(id))
    {
        return Err(Error::Invalid);
    }
    let play = number(row, "play")?;
    Ok(RuneBuild {
        primary_rune_ids,
        secondary_rune_ids,
        stat_mod_ids: ids("stat_mod_ids")?,
        play,
        win_rate: rate(average(number(row, "win")?, play)?)?,
        pick_rate: fraction(row, "pick_rate")?,
    })
}

fn augments(data: &Value, meta: &Catalog) -> Result<Vec<ArenaAugment>> {
    let mut result = Vec::new();
    let mut seen = [false; 3];
    for group in optional_rows(data, "augment_group")? {
        let rarity = match number(group, "rarity") {
            Ok(1) => 0,
            Ok(4) => 1,
            Ok(8) => 2,
            _ => continue,
        };
        let Ok(group_rows) = rows(group, "augments") else {
            continue;
        };
        if std::mem::replace(&mut seen[rarity as usize], true) {
            continue;
        }
        if result.len() + group_rows.len() > MAX_ROWS {
            return Err(Error::Invalid);
        }
        result.extend(
            group_rows
                .iter()
                .filter_map(|row| augment(row, rarity, meta).ok()),
        );
    }
    result.sort_by(|a, b| b.pick_rate.total_cmp(&a.pick_rate));
    Ok(result)
}

fn augment(row: &Value, rarity: u8, meta: &Catalog) -> Result<ArenaAugment> {
    let augment_id = number(row, "id")?;
    let asset = meta.get(&augment_id).ok_or(Error::Invalid)?;
    Ok(ArenaAugment {
        augment_id,
        name: asset.name.clone(),
        rarity,
        icon: (!asset.image_url.is_empty()).then(|| asset.image_url.clone()),
        description: description(&asset.desc)?,
        play: number(row, "play")?,
        win_rate: fraction(row, "win_rate")?,
        pick_rate: fraction(row, "pick_rate")?,
        avg_place: average_place(row),
    })
}

fn average_place(row: &Value) -> Option<f64> {
    let total = row["total_place"].as_f64()?;
    let play = row["play"].as_f64().filter(|play| *play > 0.0)?;
    Some(total / play).filter(|place| place.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARENA_BUILD: &str = include_str!("fixtures/arena-50.json");
    const ARAM_BUILD: &str = include_str!("fixtures/aram-50.json");

    fn fixture<T: DeserializeOwned>(raw: &str) -> T {
        serde_json::from_str::<Envelope<T>>(raw).unwrap().data
    }

    fn edit_fixture(raw: &str, edit: impl FnOnce(&mut Value)) -> String {
        let mut envelope: Value = serde_json::from_str(raw).unwrap();
        edit(&mut envelope["data"]);
        envelope.to_string()
    }

    fn meta(kind: &str) -> Catalog {
        let raw = match kind {
            "champions" => include_str!("fixtures/meta-champions.json"),
            "items" => include_str!("fixtures/meta-items.json"),
            "runes" => include_str!("fixtures/meta-runes.json"),
            "spells" => include_str!("fixtures/meta-spells.json"),
            "augments" => include_str!("fixtures/meta-augments.json"),
            _ => unreachable!(),
        };
        catalog(kind, fixture(raw)).unwrap()
    }

    #[tokio::test]
    async fn mayhem_build_uses_swain_aram_rows_with_stats_and_web_skills() {
        let opgg = Opgg {
            client: None,
            ..Opgg::default()
        };
        let path = "kr/champions/aram/50/none?tier=emerald_plus&version=16.23";
        opgg.api
            .details
            .get(path.into(), async {
                let mut response: Envelope<Value> =
                    serde_json::from_str(include_str!("fixtures/opgg-api-aram-50-platinum.json"))
                        .unwrap();
                // A top-ranked Exhaust pair must be dropped before the two-row cut.
                response.data["summoner_spells"]
                    .as_array_mut()
                    .unwrap()
                    .insert(
                        0,
                        serde_json::json!({"ids":[3,4],"win":900,"play":1600,"pick_rate":0.8}),
                    );
                Ok(response)
            })
            .await
            .unwrap();
        for kind in ["items", "spells"] {
            opgg.api
                .meta
                .get(kind, async { Ok(meta(kind)) })
                .await
                .unwrap();
        }

        let payload = rsc(include_str!("fixtures/opgg-mayhem-skill-build.html"))
            .unwrap()
            .replace(r#""key":"ahri""#, r#""key":"swain""#)
            .replace(r#""championKey":"ahri""#, r#""championKey":"swain""#)
            .replace(r#""name":"아리""#, r#""name":"스웨인""#)
            .replace(r#""id":103"#, r#""id":50"#)
            .replace("/champion/Ahri.png", "/champion/Swain.png")
            .replace("Builds Table", "Unknown Table");
        let detail = mayhem::build(&payload, "swain", async |id, patch| {
            opgg.mayhem_build_rows(id, patch).await
        })
        .await
        .unwrap();
        let detail = serde_json::to_value(detail).unwrap();
        assert_eq!(detail["patch"], "16.23");
        assert_eq!(detail["champion"]["name"], "스웨인");
        assert_eq!(detail["skillPriority"], serde_json::json!(["Q", "W", "E"]));
        assert_eq!(detail["skillOrder"].as_array().unwrap().len(), 15);

        let items = detail["coreItems"].as_array().unwrap();
        assert_eq!(items.len(), 6);
        assert_eq!(items[0]["winRate"], 142.0 / 284.0);
        assert_eq!(items[0]["pickRate"], 0.1842);
        assert_eq!(items[0]["games"], 284);
        assert_eq!(items[1]["pickRate"], 0.0713);
        assert_eq!(items[0]["assets"][0]["name"], "영겁의 지팡이");
        assert!(
            items[0]["assets"][0]["image_url"]
                .as_str()
                .unwrap()
                .ends_with("/item/6657.png")
        );

        for (field, limit, ids, wins, games, pick_rate) in [
            (
                "starterItems",
                2,
                &[3803][..],
                553,
                1174,
                0.3454 + 0.2092 + 0.0126,
            ),
            ("boots", 3, &[3111][..], 501, 1032, 0.5603),
            ("lastItems", 10, &[3116][..], 700, 1396, 0.682),
        ] {
            let rows = detail[field].as_array().unwrap();
            assert_eq!(rows.len(), limit, "{field}");
            let first = &rows[0];
            assert_eq!(first["winRate"], f64::from(wins) / f64::from(games));
            assert_eq!(first["pickRate"], pick_rate);
            assert_eq!(first["games"], games);
            let assets = first["assets"].as_array().unwrap();
            assert_eq!(assets.len(), ids.len());
            for (asset, id) in assets.iter().zip(ids) {
                assert!(
                    asset["image_url"]
                        .as_str()
                        .unwrap()
                        .ends_with(&format!("/item/{id}.png"))
                );
            }
        }
        assert!(
            detail["lastItems"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["assets"].as_array().unwrap().len() == 1)
        );

        let spells = detail["spells"].as_array().unwrap();
        assert_eq!(spells.len(), 2);
        assert_eq!(spells[0]["winRate"], 713.0 / 1507.0);
        assert_eq!(spells[0]["pickRate"], 0.7373);
        assert_eq!(spells[0]["games"], 1507);
        assert_eq!(spells[1]["pickRate"], 0.1977);
        assert_eq!(spells[0]["assets"][1]["name"], "표식");
        assert!(
            spells[0]["assets"][1]["image_url"]
                .as_str()
                .unwrap()
                .ends_with("/spell/SummonerSnowball.png")
        );
    }

    #[tokio::test]
    async fn mayhem_build_falls_back_to_web_rows_when_api_version_differs() {
        let opgg = Opgg {
            client: None,
            ..Opgg::default()
        };
        let mut response: Envelope<Value> =
            serde_json::from_str(include_str!("fixtures/opgg-api-aram-50-platinum.json")).unwrap();
        response.data["summary"]["id"] = 103.into();
        assert_eq!(response.meta["version"], "16.23");
        opgg.api
            .details
            .get(
                "kr/champions/aram/103/none?tier=emerald_plus&version=16.22".into(),
                async { Ok(response) },
            )
            .await
            .unwrap();
        for kind in ["items", "spells"] {
            opgg.api
                .meta
                .get(kind, async { Ok(meta(kind)) })
                .await
                .unwrap();
        }

        let payload = rsc(include_str!("../fixtures/opgg-mayhem-build.html"))
            .unwrap()
            .replace(r#""patch":"16.23""#, r#""patch":"16.22""#);
        let detail = mayhem::build(&payload, "ahri", async |id, patch| {
            opgg.mayhem_build_rows(id, patch).await
        })
        .await
        .unwrap();
        let detail = serde_json::to_value(detail).unwrap();
        assert_eq!(detail["patch"], "16.22");
        for group in ["starterItems", "boots", "lastItems"] {
            assert_eq!(detail[group], serde_json::json!([]));
        }
        for group in ["coreItems", "spells"] {
            let rows = detail[group].as_array().unwrap();
            assert_eq!(rows.len(), 2);
            for row in rows {
                for field in ["winRate", "pickRate", "games"] {
                    assert!(row.get(field).is_none());
                }
            }
        }
    }

    #[tokio::test]
    async fn mayhem_build_falls_back_per_field_and_discards_malformed_details() {
        let payload = rsc(include_str!("../fixtures/opgg-mayhem-build.html")).unwrap();
        for (field, value, caption, web_group, api_group, web_asset, discard) in [
            (
                "core_items",
                serde_json::json!([]),
                "Builds Table",
                "coreItems",
                "spells",
                "폭풍 쇄도",
                false,
            ),
            (
                "summoner_spells",
                serde_json::json!([]),
                "SummonerSpells Table",
                "spells",
                "coreItems",
                "표식",
                false,
            ),
            (
                "summoner_spells",
                serde_json::json!({}),
                "SummonerSpells Table",
                "spells",
                "coreItems",
                "표식",
                true,
            ),
        ] {
            let opgg = Opgg {
                client: None,
                ..Opgg::default()
            };
            let path = "kr/champions/aram/103/none?tier=emerald_plus&version=16.23";
            let mut response: Envelope<Value> =
                serde_json::from_str(include_str!("fixtures/opgg-api-aram-50-platinum.json"))
                    .unwrap();
            response.data["summary"]["id"] = 103.into();
            response.data[field] = value;
            response
                .data
                .as_object_mut()
                .unwrap()
                .remove("starter_items");
            response.data["boots"] = serde_json::json!({});
            opgg.api
                .details
                .get(path.into(), async { Ok(response.clone()) })
                .await
                .unwrap();
            for kind in ["items", "spells"] {
                opgg.api
                    .meta
                    .get(kind, async { Ok(meta(kind)) })
                    .await
                    .unwrap();
            }

            let detail = mayhem::build(&payload, "ahri", async |id, patch| {
                opgg.mayhem_build_rows(id, patch).await
            })
            .await
            .unwrap();
            let detail = serde_json::to_value(detail).unwrap();
            let web_row = &detail[web_group][0];
            assert_eq!(web_row["assets"][1]["name"], web_asset);
            assert!(web_row.get("games").is_none());
            assert!(detail[api_group][0]["games"].as_u64().unwrap() > 0);
            assert_eq!(detail["starterItems"], serde_json::json!([]));
            assert_eq!(detail["boots"], serde_json::json!([]));
            assert_eq!(detail["lastItems"].as_array().unwrap().len(), 10);
            assert_eq!(
                opgg.api
                    .details
                    .get(path.into(), async { Err(Error::Invalid) })
                    .await
                    .is_err(),
                discard
            );

            opgg.api
                .details
                .get(path.into(), async { Ok(response) })
                .await
                .unwrap();
            let missing_table = payload.replace(caption, "Unknown Table");
            let error = mayhem::build(&missing_table, "ahri", async |id, patch| {
                opgg.mayhem_build_rows(id, patch).await
            })
            .await;
            assert!(matches!(error, Err(Error::Invalid)));
        }
    }

    #[test]
    fn web_keys_resolve_to_the_same_champion() {
        let champs = meta("champions");
        assert_eq!(champs[&62].key, "monkeyking");
        assert_eq!(champs[&96].key, "kogmaw");
        assert!(champs.keys().all(|id| *id < 10000));
        let keys: HashMap<String, u32> =
            serde_json::from_str(include_str!("fixtures/opgg-web-champion-keys.json")).unwrap();
        assert_eq!(keys.len(), 173);
        for (key, id) in keys {
            assert_eq!(champs[&id].key, key);
        }

        for raw in [
            include_str!("fixtures/opgg-arena.html"),
            include_str!("../fixtures/opgg-arena-build.html"),
            include_str!("../fixtures/opgg-arena-list.html"),
            include_str!("../fixtures/opgg-aram-build.html"),
        ] {
            let payload = rsc(raw).unwrap();
            // The small augment-only fixture contains no champion rows.
            if payload.contains(r#""champions":["#) {
                let rows: Vec<ModeChampion> =
                    marked(&payload, r#""champions":["#, r#""champions":"#).unwrap();
                for row in rows {
                    assert_eq!(champs[&row.id].key, row.key);
                }
            }
        }
    }

    #[test]
    fn region_lists_exclude_missing_stats_and_sort_by_rank() {
        let champs = meta("champions");
        for (mode, raw, first_avg_place) in [
            (
                "arena",
                include_str!("fixtures/arena-list.json"),
                Some(33166.0 / 9898.0),
            ),
            (
                "arena",
                include_str!("fixtures/global-arena.json"),
                Some(339292.0 / 108707.0),
            ),
            ("aram", include_str!("fixtures/aram-list.json"), None),
            ("aram", include_str!("fixtures/global-aram-list.json"), None),
        ] {
            let rows: Vec<Value> = fixture(raw);
            let list = entries(mode, &rows, &champs).unwrap();
            assert_eq!(list.len(), 173);
            assert!(list.windows(2).all(|w| w[0].rank <= w[1].rank));
            assert!(list.iter().all(|c| safe_image(&c.image_url)));
            assert_eq!(list[0].avg_place, first_avg_place);
            // Previous patch rank minus current rank, not the previous data refresh (`rank_prev`).
            let change = list.iter().find(|c| c.id == 86).unwrap().rank_change;
            if raw == include_str!("fixtures/arena-list.json") {
                assert_eq!(change, Some(12));
            }
            if raw == include_str!("fixtures/aram-list.json") {
                assert_eq!(change, Some(-11));
            }
            if mode == "aram" {
                assert!(list.iter().all(|c| c.avg_place.is_none()));
            }
        }
    }

    #[test]
    fn lists_skip_only_rows_with_invalid_stats() {
        let champs = meta("champions");
        for (mode, raw, win_field) in [
            ("arena", include_str!("fixtures/arena-list.json"), "win"),
            ("aram", include_str!("fixtures/aram-list.json"), "win_rate"),
        ] {
            let original = entries(mode, &fixture::<Vec<Value>>(raw), &champs).unwrap();
            let ids = original.iter().map(|entry| entry.id).collect::<Vec<_>>();
            let modified = edit_fixture(raw, |data| {
                let rows = data.as_array_mut().unwrap();
                for (index, field) in ["play", win_field].into_iter().enumerate() {
                    for (offset, value) in [Some(Value::Null), None, Some(Value::from(0))]
                        .into_iter()
                        .enumerate()
                    {
                        let id = ids[3 * index + offset];
                        let row = rows.iter_mut().find(|row| row["id"] == id).unwrap();
                        let stats = row["average_stats"].as_object_mut().unwrap();
                        if let Some(value) = value {
                            stats.insert(field.into(), value);
                        } else {
                            stats.remove(field);
                        }
                    }
                }
                let row = rows.iter_mut().find(|row| row["id"] == ids[6]).unwrap();
                row["average_stats"]["pick_rate"] = Value::from(1.1);
                let row = rows.iter_mut().find(|row| row["id"] == ids[7]).unwrap();
                row["average_stats"] = Value::Null;
                let row = rows.iter_mut().find(|row| row["id"] == ids[8]).unwrap();
                row["average_stats"]
                    .as_object_mut()
                    .unwrap()
                    .remove("total_place");
            });
            let list = entries(mode, &fixture::<Vec<Value>>(&modified), &champs).unwrap();
            assert_eq!(
                list.iter().map(|entry| entry.id).collect::<Vec<_>>(),
                ids[8..]
            );
            assert_eq!(list[0].avg_place, None);
        }
    }

    fn parse_build(mode: &str, data: &Value) -> ModeBuild {
        build(
            mode,
            data,
            "16.23".into(),
            &meta("champions"),
            &meta("items"),
            Some(&meta("spells")),
            Some(&meta("runes")),
        )
        .unwrap()
    }

    #[test]
    fn aram_starter_items_merge_before_the_mayhem_limit_and_arena_keeps_potions() {
        let row = |ids: &[u32], play, win, pick_rate| {
            serde_json::json!({
                "ids": ids,
                "play": play,
                "win": win,
                "pick_rate": pick_rate,
                "total_place": play,
                "first_place": win,
            })
        };
        let data = serde_json::json!({
            "starter_items": [
                row(&[2031], 50, 25, 0.25),
                row(&[HEALTH_POTION_ID, HEALTH_POTION_ID, 3803], 20, 5, 0.10),
                row(&[HEALTH_POTION_ID], 100, 50, 0.50),
                row(&[3803], 40, 30, 0.20),
                row(&[3802], 10, 1, 0.05),
            ]
        });
        let items = meta("items");
        let mayhem = mayhem_rows(&data, "starter_items", &items, 2).unwrap();
        let mayhem = serde_json::to_value(mayhem).unwrap();
        assert_eq!(mayhem.as_array().unwrap().len(), 2);
        assert_eq!(mayhem[0]["games"], 60);
        assert_eq!(mayhem[0]["winRate"], 35.0 / 60.0);
        assert_eq!(mayhem[0]["pickRate"], 0.10 + 0.20);
        assert_eq!(mayhem[0]["assets"].as_array().unwrap().len(), 1);
        assert_eq!(mayhem[0]["assets"][0]["name"], items[&3803].name);
        assert_eq!(mayhem[1]["assets"].as_array().unwrap().len(), 1);
        assert_eq!(mayhem[1]["assets"][0]["name"], items[&2031].name);

        let aram = table("aram", &data, "시작 아이템", &items, &[]).unwrap();
        assert_eq!(aram.rows.len(), 3);
        for (row, id) in aram.rows.iter().zip([3803, 2031, 3802]) {
            assert_eq!(row[0].images.len(), 1);
            assert_eq!(row[0].images[0].name, items[&id].name);
        }
        assert_eq!(aram.rows[0][1].text, ["30.00%", "60게임"]);
        assert_eq!(aram.rows[0][2].text, ["58.33%"]);

        let arena = table("arena", &data, "시작 아이템", &items, &[]).unwrap();
        assert_eq!(arena.rows.len(), 5);
        let with_potions = &arena.rows[1];
        assert_eq!(with_potions[0].images.len(), 3);
        assert_eq!(
            with_potions[0].images[0].name,
            items[&HEALTH_POTION_ID].name
        );
        assert_eq!(
            with_potions[0].images[1].name,
            items[&HEALTH_POTION_ID].name
        );
        assert_eq!(with_potions[3].text, ["10.00%", "20게임"]);
        assert_eq!(
            arena.rows[2][0].images[0].name,
            items[&HEALTH_POTION_ID].name
        );
    }

    #[test]
    fn arena_build_matches_web_table_shapes_and_computes_rates() {
        let raw = fixture(ARENA_BUILD);
        let build = parse_build("arena", &raw);
        assert!(build.failed_tables.is_empty());
        assert_eq!(
            build
                .tables
                .iter()
                .map(|t| t.title.as_str())
                .collect::<Vec<_>>(),
            ARENA_TABLES
        );
        assert_eq!(build.champion.win_rate, Some(5343.0 / 9898.0));
        let stats = build.stats.unwrap();
        assert_eq!(stats.avg_place, 33166.0 / 9898.0);
        assert_eq!(stats.first_place, 1513.0 / 9898.0);
        assert_eq!(
            serde_json::to_value(&stats).unwrap()["first_place"],
            stats.first_place * 100.0
        );
        assert_eq!(stats.ban_rate, 0.329238 * 100.0);
        assert_eq!(build.teammates[0].champion_name, "이즈리얼");
        assert_eq!(build.teammates[0].avg_place, 1403.0 / 421.0);
        let boots = &build.tables[2];
        let web = build_tables(
            &rsc(include_str!("../fixtures/opgg-arena-build.html")).unwrap(),
            "arena",
        )
        .0;
        assert_eq!(boots.headers, web[0].headers);
        let row = &boots.rows[0];
        assert_eq!(row[0].text, web[0].rows[0][0].text);
        assert_eq!(row[0].images[0].name, web[0].rows[0][0].images[0].name);
        assert_eq!(row[1].text, ["3.80"]);
        assert_eq!(row[2].text, ["8.54%"]);
        assert_eq!(row[3].text, ["45.00%", "2,435게임"]);
        assert_eq!(row[4].text, ["41.15%"]);
        assert_eq!(
            build.tables[1].rows[0][0].text,
            ["데이터가 존재하지 않습니다."]
        );

        let web = build_tables(include_str!("fixtures/opgg-arena-skill.rsc"), "arena").0;
        let skill = &build.tables[0];
        assert_eq!(skill.headers, web[0].headers);
        let expected = &web[0].rows[0][0];
        let cell = &skill.rows[0][0];
        assert_eq!(cell.skill_order.len(), expected.skill_order.len());
        assert_eq!(cell.skill_order.len(), 15);
        assert_eq!(cell.skill_priority, ["Q", "W", "E"]);
        assert_eq!(cell.images.len(), expected.images.len());
        assert_eq!(cell.text.len(), expected.text.len());
        assert_eq!(
            cell.skill_order,
            skills(&raw["skills"][0], "order").unwrap()
        );
    }

    #[test]
    fn arena_core_items_fall_back_to_individual_item_picks() {
        let raw = edit_fixture(ARENA_BUILD, |data| {
            data["core_items"] = serde_json::json!([]);
        });
        let raw = fixture(&raw);
        let build = parse_build("arena", &raw);
        let core = build
            .tables
            .iter()
            .find(|table| table.title == "핵심 빌드")
            .unwrap();
        let items = meta("items");
        assert_eq!(
            core.rows[0][0].images[0].image_url,
            items[&226653].image_url
        );
        assert!(core.rows.iter().all(|row| row[0].images.len() == 1));
        assert!(
            core.rows
                .iter()
                .all(|row| row[0].images[0].image_url != items[&223020].image_url)
        );
    }

    #[test]
    fn arena_missing_synergies_leave_the_rest_of_the_build_available() {
        for missing in [false, true] {
            let raw = edit_fixture(ARENA_BUILD, |data| {
                if missing {
                    data.as_object_mut().unwrap().remove("synergies");
                } else {
                    data["synergies"] = Value::Null;
                }
            });
            let build = parse_build("arena", &fixture(&raw));
            assert!(build.teammates.is_empty());
            assert!(build.stats.is_some());
            assert!(build.failed_tables.is_empty());
            assert_eq!(build.tables.len(), ARENA_TABLES.len());
        }
        let raw = edit_fixture(ARENA_BUILD, |data| {
            data["synergies"][0]["play"] = Value::Null;
        });
        let original = parse_build("arena", &fixture(ARENA_BUILD));
        let build = parse_build("arena", &fixture(&raw));
        assert_eq!(build.teammates.len(), original.teammates.len() - 1);
        assert_eq!(
            build.teammates[0].champion_name,
            original.teammates[1].champion_name
        );
    }

    #[test]
    fn skill_orders_survive_missing_mastery_data() {
        for all_masteries in [true, false] {
            let raw = edit_fixture(ARENA_BUILD, |data| {
                if all_masteries {
                    data["skill_masteries"] = Value::Null;
                } else {
                    data["skill_masteries"][0]["builds"] = Value::Null;
                }
            });
            let data = fixture(&raw);
            let build = parse_build("arena", &data);
            assert!(build.failed_tables.is_empty());
            let table = &build.tables[0];
            assert_eq!(table.rows.len(), data["skills"].as_array().unwrap().len());
            for (index, row) in table.rows.iter().enumerate() {
                assert_eq!(
                    row[0].skill_order,
                    skills(&data["skills"][index], "order").unwrap()
                );
            }
            assert!(table.rows[0][0].skill_priority.is_empty());
            if all_masteries {
                assert!(
                    table
                        .rows
                        .iter()
                        .all(|row| row[0].skill_priority.is_empty())
                );
            } else {
                assert_eq!(table.rows[1][0].skill_priority, ["Q", "E", "W"]);
            }
        }
    }

    #[test]
    fn build_tables_skip_invalid_rows_and_allow_missing_sections() {
        let raw = edit_fixture(ARENA_BUILD, |data| {
            data["skills"][0]["order"] = Value::Null;
            data.as_object_mut().unwrap().remove("boots");
        });
        let data = fixture(&raw);
        let build = parse_build("arena", &data);
        assert!(build.failed_tables.is_empty());
        let skills_table = &build.tables[0];
        assert_eq!(
            skills_table.rows.len(),
            data["skills"].as_array().unwrap().len() - 1
        );
        assert_eq!(
            skills_table.rows[0][0].skill_order,
            skills(&data["skills"][1], "order").unwrap()
        );
        assert!(build.tables[2].rows.is_empty());
    }

    #[test]
    fn arena_augments_join_plain_text_and_sort_across_rarities() {
        let data = fixture(ARENA_BUILD);
        let mut catalog = meta("augments");
        catalog.get_mut(&218).unwrap().desc = "<b>A</b><br/>B".into();
        let rows = augments(&data, &catalog).unwrap();
        assert!(rows.windows(2).all(|w| w[0].pick_rate >= w[1].pick_rate));
        for (group, rarity) in data["augment_group"]
            .as_array()
            .unwrap()
            .iter()
            .zip([0, 1, 2])
        {
            let id = group["augments"][0]["id"].as_u64().unwrap() as u32;
            let row = rows.iter().find(|a| a.augment_id == id).unwrap();
            assert_eq!(row.rarity, rarity);
            assert_eq!(row.name, catalog[&id].name);
            assert!(row.icon.as_deref().is_some_and(safe_image));
        }
        let row = rows.iter().find(|a| a.augment_id == 218).unwrap();
        assert_eq!(row.description, "A\nB");
        assert_eq!(
            (row.play, row.pick_rate, row.win_rate),
            (761, 0.0888, 0.6005256241787122)
        );
    }

    #[test]
    fn arena_augments_accept_partial_or_empty_groups() {
        let catalog = meta("augments");
        let original = augments(&fixture(ARENA_BUILD), &catalog).unwrap();
        let raw = edit_fixture(ARENA_BUILD, |data| {
            data["augment_group"]
                .as_array_mut()
                .unwrap()
                .retain(|group| group["rarity"] != 8);
        });
        let partial = augments(&fixture(&raw), &catalog).unwrap();
        assert_eq!(
            partial.iter().map(|row| row.augment_id).collect::<Vec<_>>(),
            original
                .iter()
                .filter(|row| row.rarity != 2)
                .map(|row| row.augment_id)
                .collect::<Vec<_>>(),
        );
        assert!(!partial.is_empty());

        for raw in [
            edit_fixture(ARENA_BUILD, |data| {
                data["augment_group"] = serde_json::json!([])
            }),
            edit_fixture(ARENA_BUILD, |data| {
                data.as_object_mut().unwrap().remove("augment_group");
            }),
            edit_fixture(ARENA_BUILD, |data| data["augment_group"] = Value::Null),
            edit_fixture(ARENA_BUILD, |data| {
                for group in data["augment_group"].as_array_mut().unwrap() {
                    for row in group["augments"].as_array_mut().unwrap() {
                        row["id"] = Value::from(u32::MAX);
                    }
                }
            }),
        ] {
            assert!(augments(&fixture(&raw), &catalog).unwrap().is_empty());
        }
    }

    #[test]
    fn aram_build_preserves_spell_pairs_rune_ids_and_stat_shards() {
        let build = parse_build("aram", &fixture(ARAM_BUILD));
        assert!(build.failed_tables.is_empty());
        assert_eq!(
            build
                .tables
                .iter()
                .map(|t| t.title.as_str())
                .collect::<Vec<_>>(),
            ARAM_TABLES
        );
        assert_eq!(build.champion.win_rate, Some(0.504444));
        assert!(build.stats.is_none());
        let web = build_tables(
            &rsc(include_str!("../fixtures/opgg-aram-build.html")).unwrap(),
            "aram",
        )
        .0;
        assert_eq!(build.tables[0].headers, web[0].headers);
        assert_eq!(
            build.tables[0].rows[0][0]
                .images
                .iter()
                .map(|s| &s.name)
                .collect::<Vec<_>>(),
            web[0].rows[0][0]
                .images
                .iter()
                .map(|s| &s.name)
                .collect::<Vec<_>>()
        );
        assert_eq!(build.runes.len(), 25);
        let rune = &build.runes[0];
        assert_eq!(rune.primary_rune_ids, [8010, 8009, 9105, 8299]);
        assert_eq!(rune.secondary_rune_ids, [8429, 8451]);
        assert_eq!(rune.stat_mod_ids, [5008, 5008, 5001]);
        assert_eq!(
            (rune.play, rune.pick_rate, rune.win_rate),
            (272, 0.7794, 124.0 / 272.0)
        );
    }

    #[test]
    fn aram_runes_use_fallback_only_without_pages_and_skip_unknown_runes() {
        let original = parse_build("aram", &fixture(ARAM_BUILD));
        let raw = edit_fixture(ARAM_BUILD, |data| {
            data["rune_pages"][0]["builds"][0]["primary_rune_ids"][0] = Value::from(u32::MAX);
            data["rune_pages"][0]["builds"][1]["secondary_rune_ids"][0] = Value::from(u32::MAX);
        });
        let build = parse_build("aram", &fixture(&raw));
        assert_eq!(
            serde_json::to_value(&build.runes).unwrap(),
            serde_json::to_value(&original.runes[2..]).unwrap()
        );

        for pages in [None, Some(Value::Null), Some(serde_json::json!([]))] {
            let raw = edit_fixture(ARAM_BUILD, |data| {
                if let Some(pages) = pages.clone() {
                    data["rune_pages"] = pages;
                } else {
                    data.as_object_mut().unwrap().remove("rune_pages");
                }
            });
            let build = parse_build("aram", &fixture(&raw));
            if pages.as_ref().is_some_and(Value::is_array) {
                assert!(build.runes.is_empty());
            } else {
                assert_eq!(build.runes.len(), 5);
                assert_eq!(build.runes[0].pick_rate, 0.3063);
            }
        }
        for missing in [false, true] {
            let raw = edit_fixture(ARAM_BUILD, |data| {
                let fields = data.as_object_mut().unwrap();
                fields.remove("rune_pages");
                if missing {
                    fields.remove("runes");
                } else {
                    fields.insert("runes".into(), Value::Null);
                }
            });
            assert!(parse_build("aram", &fixture(&raw)).runes.is_empty());
        }
    }

    #[tokio::test]
    async fn empty_meta_catalogs_are_rejected_and_can_be_retried() {
        let raw = include_str!("fixtures/meta-champions.json");
        let filtered = edit_fixture(raw, |data| {
            for row in data.as_array_mut().unwrap() {
                row["id"] = Value::from(10000);
            }
        });
        assert!(matches!(
            catalog("champions", fixture(&filtered)),
            Err(Error::Invalid)
        ));

        let empty = edit_fixture(raw, |data| *data = serde_json::json!([]));
        let cache = ApiCache::default();
        for kind in ["champions", "items", "spells", "runes", "augments"] {
            assert!(matches!(
                cache
                    .meta
                    .get(kind, async { catalog(kind, fixture(&empty)) })
                    .await,
                Err(Error::Invalid)
            ));
            let retried = cache
                .meta
                .get(kind, async { Ok(meta(kind)) })
                .await
                .unwrap();
            assert!(!retried.is_empty());
        }
    }

    #[tokio::test]
    async fn cached_requests_use_resolved_version_region_tier_and_champion_id() {
        // No HTTP client: even a cache-key mismatch cannot access the network.
        let opgg = Opgg {
            client: None,
            ..Opgg::default()
        };
        for kind in ["champions", "items", "spells", "runes", "augments"] {
            opgg.api
                .meta
                .get(kind, async { Ok(meta(kind)) })
                .await
                .unwrap();
        }
        for (mode, region, tier, version_fixture, list_fixture, detail_fixture, suffix) in [
            (
                "arena",
                "kr",
                "all",
                include_str!("fixtures/arena-versions.json"),
                include_str!("fixtures/arena-list.json"),
                include_str!("fixtures/arena-50.json"),
                "",
            ),
            (
                "aram",
                "global",
                "emerald_plus",
                include_str!("fixtures/aram-versions.json"),
                include_str!("fixtures/global-aram-list.json"),
                include_str!("fixtures/aram-50.json"),
                "/none",
            ),
        ] {
            let base = format!("{region}/champions/{mode}");
            opgg.api
                .versions
                .get(format!("{base}/versions"), async {
                    Ok(fixture(version_fixture))
                })
                .await
                .unwrap();
            let params = format!("tier={tier}&version=16.23");
            opgg.api
                .lists
                .get(format!("{base}?{params}"), async {
                    Ok(fixture(list_fixture))
                })
                .await
                .unwrap();
            opgg.api
                .details
                .get(format!("{base}/50{suffix}?{params}"), async {
                    Ok(serde_json::from_str(detail_fixture).unwrap())
                })
                .await
                .unwrap();
            let query = || ModeQuery {
                region: region.into(),
                tier: (mode == "aram").then(|| tier.into()),
                patch: None,
            };
            assert_eq!(opgg.mode_list(mode, query()).await.unwrap().patch, "16.23");
            assert_eq!(
                opgg.mode_build(mode, "swain", query())
                    .await
                    .unwrap()
                    .champion
                    .id,
                50
            );
            if mode == "arena" {
                assert!(
                    !opgg
                        .mode_augments("swain", query())
                        .await
                        .unwrap()
                        .is_empty()
                );
            }
        }
    }
}
