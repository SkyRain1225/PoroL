use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use domain::{ChampionId, Lane};
use serde::Serialize;
use serde_json::Value;

use crate::{
    CachedTierSource, Result, TierFilter, TierSource, TierSourceError,
    counters::{
        CounterQuery, LolpsCounters, resolve, resolved_field, rift_lane_id, summary_values,
    },
    lolps::{detail_attempt, read_response, retry_detail},
};

const MAX_SAVED_BUILDS: usize = 500;
// Match the body limit in lolps::read_response.
const MAX_BODY_BYTES: u64 = 2 * 1024 * 1024;
const SPELLITEM_TIMEOUT: Duration = Duration::from_millis(2500);
static CACHE_WRITER: Mutex<()> = Mutex::new(());

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RiftBuild {
    tier: Option<u32>,
    lanes: Vec<LaneShare>,
    core_items: Vec<Row>,
    core4_items: Vec<Row>,
    core5_items: Vec<Row>,
    starter_items: Vec<Row>,
    spells: Vec<Row>,
    last_items: Vec<u32>,
    boots: Vec<u32>,
    skill_priority: Vec<String>,
    skill_order: Vec<String>,
    skill_builds: Vec<SkillBuild>,
    runes: Vec<RuneBuild>,
    rune_pages: Vec<RunePageStat>,
    shard_options: Vec<ShardOption>,
    rune_stats: BTreeMap<u32, RuneStat>,
    weak: Vec<Opponent>,
    strong: Vec<Opponent>,
}

#[derive(Serialize)]
struct LaneShare {
    lane: &'static str,
    ratio: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Opponent {
    champion_id: u32,
    win_rate: f64,
    games: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    ids: Vec<u32>,
    win_rate: Option<f64>,
    pick_rate: Option<f64>,
    games: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillBuild {
    priority: Vec<String>,
    order: Vec<String>,
    win_rate: Option<f64>,
    pick_rate: Option<f64>,
    games: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuneBuild {
    primary_style: u32,
    sub_style: u32,
    primary: Vec<u32>,
    secondary: Vec<u32>,
    shards: Vec<u32>,
    win_rate: Option<f64>,
    pick_rate: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuneStat {
    win_rate: f64,
    pick_rate: f64,
    games: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RunePageStat {
    primary_style: u32,
    sub_style: u32,
    primary: [u32; 4],
    secondary: [u32; 2],
    #[serde(flatten)]
    stats: RuneStat,
}

#[derive(Serialize)]
struct ShardOption {
    shards: [u32; 3],
    #[serde(flatten)]
    stats: RuneStat,
}

pub async fn lookup(
    counters: &LolpsCounters,
    champion: ChampionId,
    lane: Lane,
    filter: TierFilter,
    tiers: &CachedTierSource<impl TierSource>,
    cache_dir: Option<PathBuf>,
) -> Result<RiftBuild> {
    let query = counters.query(champion, lane, filter, tiers).await?;
    // A build can hold its summary while fetching supplements and saving to disk.
    let permit = counters
        .build_requests
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| TierSourceError::Unavailable)?;
    let summary = async {
        let body = retry_detail(|| detail_attempt(counters.summary(query))).await?;
        let Some(build) = parse(&body, query) else {
            counters.discard_summary(query, &body);
            return Err(TierSourceError::InvalidLolpsResponse);
        };
        Ok::<_, TierSourceError>((body, build))
    };
    let optional_body = |request| async move {
        let body = tokio::time::timeout(SPELLITEM_TIMEOUT, read_response(request))
            .await
            .ok()
            .and_then(std::result::Result::ok);
        Ok(body)
    };
    let ((body, mut build), spellitem, runes, versus) = tokio::try_join!(
        summary,
        optional_body(counters.spellitem_request(query)),
        optional_body(counters.runestatperk_request(query)),
        optional_body(counters.versus_request(query)),
    )?;
    let spellitem = spellitem.filter(|body| apply_spellitem(&mut build, body, query));
    let runes = runes.filter(|body| apply_runestatperk(&mut build, body, query));
    let versus = versus.filter(|body| apply_versus(&mut build, body));
    if let Some(dir) = cache_dir {
        let path = saved_path(&dir, champion, query.lane_id, filter);
        let _ = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            save(
                &path,
                query.version_id,
                &body,
                spellitem.as_deref(),
                runes.as_deref(),
                versus.as_deref(),
            )
        })
        .await;
    }
    Ok(build)
}

pub async fn saved(
    cache_dir: PathBuf,
    champion: ChampionId,
    lane: Lane,
    filter: TierFilter,
) -> Option<RiftBuild> {
    let lane_id = rift_lane_id(lane)?;
    let path = saved_path(&cache_dir, champion, lane_id, filter);
    tokio::task::spawn_blocking(move || {
        let (version_id, body, spellitem, runes, versus) = {
            let _writer = CACHE_WRITER.lock().ok()?;
            let (version_id, body) = read_saved_body(&path)?;
            if filter.version_id.is_some_and(|id| id != version_id) {
                return None;
            }
            let spellitem = read_saved_body(&path.with_extension("cores"));
            let runes = read_saved_body(&path.with_extension("runes"));
            let versus = read_saved_body(&path.with_extension("versus"));
            (version_id, body, spellitem, runes, versus)
        };
        let query = CounterQuery {
            champion_id: champion,
            lane_id,
            tier_id: filter.tier_id,
            version_id,
        };
        let mut build = parse(&body, query)?;
        if let Some((cores_version, body)) = spellitem
            && cores_version == version_id
        {
            apply_spellitem(&mut build, &body, query);
        }
        if let Some((runes_version, body)) = runes
            && runes_version == version_id
        {
            apply_runestatperk(&mut build, &body, query);
        }
        if let Some((versus_version, body)) = versus
            && versus_version == version_id
        {
            apply_versus(&mut build, &body);
        }
        Some(build)
    })
    .await
    .ok()?
}

fn read_saved_body(path: &Path) -> Option<(u32, String)> {
    let mut file = fs::File::open(path).ok()?;
    // The resolved patch precedes the unmodified body, including for "latest" requests.
    let mut version_bytes = [0; 4];
    file.read_exact(&mut version_bytes).ok()?;
    let mut body = String::new();
    file.take(MAX_BODY_BYTES + 1)
        .read_to_string(&mut body)
        .ok()?;
    (body.len() as u64 <= MAX_BODY_BYTES).then_some((u32::from_le_bytes(version_bytes), body))
}

fn saved_path(dir: &Path, champion: ChampionId, lane_id: u32, filter: TierFilter) -> PathBuf {
    let version = filter
        .version_id
        .map_or_else(|| "latest".into(), |id| id.to_string());
    dir.join(format!(
        "{}-{lane_id}-{}-{version}.build",
        champion.0, filter.tier_id
    ))
}

fn save(
    path: &Path,
    version_id: u32,
    body: &str,
    spellitem: Option<&str>,
    runes: Option<&str>,
    versus: Option<&str>,
) -> io::Result<()> {
    let _writer = CACHE_WRITER
        .lock()
        .map_err(|_| io::Error::other("build cache lock poisoned"))?;
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("missing build cache directory"))?;
    fs::create_dir_all(dir)?;
    let cores_path = path.with_extension("cores");
    // Clear the previous supplement before publishing a new summary for the same key.
    let runes_path = path.with_extension("runes");
    remove_if_present(&cores_path)?;
    remove_if_present(&runes_path)?;
    let versus_path = path.with_extension("versus");
    remove_if_present(&versus_path)?;
    write_saved_body(path, version_id, body)?;
    let cores_result = spellitem.map_or(Ok(()), |body| {
        write_saved_body(&cores_path, version_id, body)
    });

    let runes_result = runes.map_or(Ok(()), |body| {
        write_saved_body(&runes_path, version_id, body)
    });

    let versus_result = versus.map_or(Ok(()), |body| {
        write_saved_body(&versus_path, version_id, body)
    });

    let mut entries: Vec<_> = fs::read_dir(dir)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.extension()?.to_str()? != "build" || !entry.file_type().ok()?.is_file() {
                return None;
            }
            let modified = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .ok();
            Some((modified, path))
        })
        .collect();
    if entries.len() > MAX_SAVED_BUILDS {
        entries.sort_unstable();
        let excess = entries.len() - MAX_SAVED_BUILDS;
        for (_, path) in entries.into_iter().take(excess) {
            if remove_if_present(&path.with_extension("cores")).is_ok()
                && remove_if_present(&path.with_extension("runes")).is_ok()
                && remove_if_present(&path.with_extension("versus")).is_ok()
            {
                let _ = fs::remove_file(path);
            }
        }
    }
    cores_result.and(runes_result).and(versus_result)
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn write_saved_body(path: &Path, version_id: u32, body: &str) -> io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".{}.tmp", std::process::id()));
    let temp = PathBuf::from(temp);
    let result = (|| {
        {
            let mut file = fs::File::create(&temp)?;
            file.write_all(&version_id.to_le_bytes())?;
            file.write_all(body.as_bytes())?;
        }
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn apply_spellitem(build: &mut RiftBuild, body: &str, query: CounterQuery) -> bool {
    let Ok(response) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    let cores = parse_core_rows(&response, query);
    let core4_items = parse_late_core_rows(&response, query, "till4", 4);
    let core5_items = parse_late_core_rows(&response, query, "till5", 5);
    let spells = parse_spell_rows(&response, query);
    let starters = parse_starter_rows(&response, query);
    let last_items = parse_five_core_items(&response, query);
    let boots = parse_boots(&response, query);
    let applied = cores.is_some()
        || !core4_items.is_empty()
        || !core5_items.is_empty()
        || spells.is_some()
        || starters.is_some()
        || last_items.is_some()
        || boots.is_some();
    if let Some(rows) = cores {
        build.core_items = rows;
    }
    build.core4_items = core4_items;
    build.core5_items = core5_items;
    if let Some(rows) = spells {
        build.spells = rows;
    }
    if let Some(rows) = starters {
        build.starter_items = rows;
    }
    if let Some(ids) = last_items {
        build.last_items = ids;
    }
    if let Some(ids) = boots {
        build.boots = ids;
    }
    applied
}

const MIN_VERSUS_GAMES: u32 = 100;
const MATCHUP_POOL: usize = 20;

/// Win rate of `champion` against one lane opponent (fraction 0..1).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneMatchup {
    pub win_rate: f64,
    pub games: Option<u32>,
}

/// Looks up `champion` vs `opponent` in the lane's versus table.
pub async fn matchup(
    counters: &LolpsCounters,
    champion: ChampionId,
    opponent: u32,
    lane: Lane,
    filter: TierFilter,
    tiers: &CachedTierSource<impl TierSource>,
) -> Result<Option<LaneMatchup>> {
    let query = counters.query(champion, lane, filter, tiers).await?;
    let body = read_response(counters.versus_request(query)).await?;
    Ok(versus_row(&body, opponent))
}

fn versus_row(body: &str, opponent: u32) -> Option<LaneMatchup> {
    let response = serde_json::from_str::<Value>(body).ok()?;
    let data = &response["data"];
    let ids = as_list(data.get("counterChampionIdList"));
    let rates = as_list(data.get("counterWinrateList"));
    let counts = as_list(data.get("counterCountList"));
    if ids.len() != rates.len() || ids.len() != counts.len() {
        return None;
    }
    ids.iter().zip(rates).zip(counts).find_map(|((id, rate_value), count)| {
        (asset_id(Some(id)) == Some(opponent)).then(|| {
            rate(Some(rate_value)).map(|win_rate| LaneMatchup {
                win_rate,
                games: integer(Some(count)),
            })
        })?
    })
}

/// Replaces the 5-entry matchup lists with the full versus table: the lower
/// half by win rate are counters, the upper half easy matchups.
fn apply_versus(build: &mut RiftBuild, body: &str) -> bool {
    let Ok(response) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    let data = &response["data"];
    let ids = as_list(data.get("counterChampionIdList"));
    let rates = as_list(data.get("counterWinrateList"));
    let counts = as_list(data.get("counterCountList"));
    if ids.is_empty() || ids.len() != rates.len() || ids.len() != counts.len() {
        return false;
    }
    let mut rows = Vec::with_capacity(ids.len());
    for ((id, rate_value), count) in ids.iter().zip(rates).zip(counts) {
        let (Some(champion_id), Some(win_rate)) = (asset_id(Some(id)), rate(Some(rate_value)))
        else {
            return false;
        };
        rows.push(Opponent {
            champion_id,
            win_rate,
            games: integer(Some(count)),
        });
    }
    // The full table includes one- or two-game matchups at 0% / 100%; keep
    // sampled ones, or the most played when too few pass.
    let played = |o: &Opponent| o.games.unwrap_or(0);
    if rows.iter().filter(|o| played(o) >= MIN_VERSUS_GAMES).count() >= 12 {
        rows.retain(|o| played(o) >= MIN_VERSUS_GAMES);
    } else {
        rows.sort_by_key(|o| std::cmp::Reverse(played(o)));
        rows.truncate(12);
    }
    rows.sort_by(|a, b| a.win_rate.total_cmp(&b.win_rate));
    // The UI keeps only opponents that play this lane, then shows six of each.
    let weak_len = rows.len().div_ceil(2).min(MATCHUP_POOL);
    let strong_len = (rows.len() - weak_len).min(MATCHUP_POOL);
    let mut strong = rows.split_off(rows.len() - strong_len);
    strong.reverse();
    rows.truncate(weak_len);
    build.weak = rows;
    build.strong = strong;
    true
}

fn rune_stat(row: &Value) -> Option<RuneStat> {
    Some(RuneStat {
        win_rate: rate(row.get("winRate").filter(|v| v.is_string()))?,
        pick_rate: rate(row.get("pickRate").filter(|v| v.is_string()))?,
        games: integer(row.get("count"))?,
    })
}

fn rune_ids<const N: usize>(row: &Value, key: &str) -> Option<[u32; N]> {
    let values = row.get(key)?.as_array()?;
    if values.len() != N {
        return None;
    }
    let mut ids = [0; N];
    for (id, value) in ids.iter_mut().zip(values) {
        *id = asset_id(Some(value))?;
    }
    Some(ids)
}

fn apply_runestatperk(build: &mut RiftBuild, body: &str, query: CounterQuery) -> bool {
    let Ok(response) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    let data = &response["data"];
    let runes = &data["runeWinrates"];
    if matches_query(runes, query) {
        build.rune_pages = as_list(runes.get("total"))
            .iter()
            .filter_map(|row| {
                Some(RunePageStat {
                    primary_style: asset_id(row.get("runeCategory1"))?,
                    sub_style: asset_id(row.get("runeCategory2"))?,
                    primary: rune_ids(row, "category1RuneIdList")?,
                    secondary: rune_ids(row, "category2RuneIdList")?,
                    stats: rune_stat(row)?,
                })
            })
            .collect();
        build
            .rune_pages
            .sort_by(|a, b| b.stats.pick_rate.total_cmp(&a.stats.pick_rate));
        for slot in ["main1", "main2", "main3", "main4", "sub1", "sub2"] {
            for row in as_list(runes.get(slot)) {
                if let (Some(id), Some(stats)) = (asset_id(row.get("runeId")), rune_stat(row)) {
                    build.rune_stats.entry(id).or_insert(stats);
                }
            }
        }
    }
    build.shard_options = as_list(data.get("statperkWinrates"))
        .iter()
        .filter(|row| matches_query(row, query))
        .filter_map(|row| {
            Some(ShardOption {
                shards: rune_ids(row, "statperkIdList")?,
                stats: rune_stat(row)?,
            })
        })
        .collect();
    build
        .shard_options
        .sort_by(|a, b| b.stats.pick_rate.total_cmp(&a.stats.pick_rate));
    !build.rune_pages.is_empty() || !build.shard_options.is_empty() || !build.rune_stats.is_empty()
}

fn matching_item_winrates(response: &Value, query: CounterQuery) -> Option<&Value> {
    let item_winrates = response.get("data")?.get("itemWinrates")?;
    matches_query(item_winrates, query).then_some(item_winrates)
}

fn by_pick_rate<'a>(rows: &'a Value) -> Option<Vec<&'a Value>> {
    let mut rows: Vec<_> = rows
        .as_array()?
        .iter()
        .filter_map(|row| Some((rate(row.get("pickRate").filter(|v| v.is_string()))?, row)))
        .collect();
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    Some(rows.into_iter().map(|(_, row)| row).collect())
}

const CORE_ITEM_MIN_GAMES: u32 = 20;
const CORE_ITEM_MIN_PICK_RATE: f64 = 0.01;
const CORE_ITEM_FILL_PICK_RATE: f64 = 0.005;
const CORE_ITEM_LIMIT: usize = 10;

fn parse_late_core_rows(response: &Value, query: CounterQuery, key: &str, core: usize) -> Vec<Row> {
    let Some(rows) = matching_item_winrates(response, query)
        .and_then(|winrates| winrates.get(key))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let observations = rows.iter().filter_map(|row| {
        let ids = row.get("itemIdList")?.as_array()?;
        let games = integer(row.get("count"))?;
        if ids.len() != core {
            return None;
        }
        Some((
            asset_id(ids.last())?,
            games,
            rate(row.get("winRate"))?,
            rate(row.get("pickRate"))?,
        ))
    });
    let mut totals = BTreeMap::<u32, (u64, f64, f64)>::new();
    for (id, games, win_rate, pick_rate) in observations {
        let (total_games, weighted_wins, total_pick_rate) = totals.entry(id).or_default();
        *total_games += u64::from(games);
        *weighted_wins += win_rate * f64::from(games);
        *total_pick_rate += pick_rate;
    }
    let mut ranked: Vec<_> = totals
        .into_iter()
        .filter_map(|(id, (games, weighted_wins, pick_rate))| {
            let games = u32::try_from(games).ok()?;
            if games < CORE_ITEM_MIN_GAMES {
                return None;
            }
            Some((
                pick_rate,
                Row {
                    ids: vec![id],
                    win_rate: Some(weighted_wins / f64::from(games)),
                    pick_rate: Some(pick_rate),
                    games: Some(games),
                },
            ))
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    ranked.into_iter().take(6).map(|(_, row)| row).collect()
}

/// lol.ps "3코어 조합" then "5코어 조합" tables: distinct items from combos with
/// enough games (20+) and pick rate (1%+), in table, pick-rate, then list order, at most 10.
/// If that gives fewer than 10, combos with 0.5%..1% pick rate fill the rest in the same order.
fn parse_five_core_items(response: &Value, query: CounterQuery) -> Option<Vec<u32>> {
    let winrates = matching_item_winrates(response, query)?;
    let rows: Vec<_> = ["till3", "till5"]
        .into_iter()
        .filter_map(|key| by_pick_rate(winrates.get(key)?))
        .flatten()
        .filter(|row| integer(row.get("count")).is_some_and(|games| games >= CORE_ITEM_MIN_GAMES))
        .filter_map(|row| Some((rate(row.get("pickRate"))?, row)))
        .collect();
    let mut ids = Vec::new();
    for pass in [
        CORE_ITEM_MIN_PICK_RATE..=1.0,
        CORE_ITEM_FILL_PICK_RATE..=CORE_ITEM_MIN_PICK_RATE,
    ] {
        for id in rows
            .iter()
            .filter(|(pick, _)| pass.contains(pick))
            .filter_map(|(_, row)| row.get("itemIdList")?.as_array())
            .flatten()
            .filter_map(|id| asset_id(Some(id)))
        {
            if ids.len() == CORE_ITEM_LIMIT {
                break;
            }
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    (!ids.is_empty()).then_some(ids)
}

/// lol.ps "신발" table: top four boots by pick rate.
fn parse_boots(response: &Value, query: CounterQuery) -> Option<Vec<u32>> {
    let rows = by_pick_rate(matching_item_winrates(response, query)?.get("shoes")?)?;
    let mut ids = Vec::new();
    for id in rows.iter().filter_map(|row| asset_id(row.get("itemId"))) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids.truncate(4);
    (!ids.is_empty()).then_some(ids)
}

#[cfg(test)]
fn parse_spellitem(body: &str, query: CounterQuery) -> Option<Vec<Row>> {
    parse_core_rows(&serde_json::from_str(body).ok()?, query)
}

fn query_fields(query: CounterQuery) -> [(&'static str, u32); 5] {
    [
        ("regionId", 0),
        ("versionId", query.version_id),
        ("tierId", query.tier_id),
        ("laneId", query.lane_id),
        ("championId", query.champion_id.0),
    ]
}

fn matches_query(value: &Value, query: CounterQuery) -> bool {
    query_fields(query)
        .into_iter()
        .all(|(key, id)| integer(value.get(key)) == Some(id))
}

/// lol.ps "스펠" table: every spell pair with its own win/pick rate, top two by pick rate.
fn parse_spell_rows(response: &Value, query: CounterQuery) -> Option<Vec<Row>> {
    let mut rows: Vec<_> = response
        .get("data")?
        .get("spellWinrates")?
        .as_array()?
        .iter()
        .filter(|row| matches_query(row, query))
        .filter_map(|row| {
            Some(Row {
                ids: vec![
                    asset_id(row.get("spell1Id"))?,
                    asset_id(row.get("spell2Id"))?,
                ],
                win_rate: Some(rate(row.get("winRate").filter(|value| value.is_string()))?),
                pick_rate: Some(rate(row.get("pickRate").filter(|value| value.is_string()))?),
                games: Some(integer(row.get("count"))?),
            })
        })
        .collect();
    rows.sort_by(|a, b| b.pick_rate.partial_cmp(&a.pick_rate).unwrap());
    rows.truncate(2);
    (!rows.is_empty()).then_some(rows)
}

/// lol.ps "시작 아이템" table: item sets with their own win/pick rate, top two by pick rate.
fn parse_starter_rows(response: &Value, query: CounterQuery) -> Option<Vec<Row>> {
    let mut rows: Vec<_> = by_pick_rate(matching_item_winrates(response, query)?.get("starting")?)?
        .into_iter()
        .filter_map(|row| {
            let ids = row
                .get("itemIdList")?
                .as_array()?
                .iter()
                .flat_map(|group| {
                    group
                        .as_array()
                        .cloned()
                        .unwrap_or_else(|| vec![group.clone()])
                })
                .map(|id| asset_id(Some(&id)))
                .collect::<Option<Vec<_>>>()?;
            (!ids.is_empty()).then_some(Row {
                ids,
                win_rate: Some(rate(row.get("winRate").filter(|value| value.is_string()))?),
                pick_rate: Some(rate(row.get("pickRate"))?),
                games: Some(integer(row.get("count"))?),
            })
        })
        .collect();
    rows.truncate(2);
    (!rows.is_empty()).then_some(rows)
}

fn parse_core_rows(response: &Value, query: CounterQuery) -> Option<Vec<Row>> {
    let item_winrates = response.get("data")?.get("itemWinrates")?;
    if !matches_query(item_winrates, query) {
        return None;
    }
    let mut rows: Vec<_> = item_winrates
        .get("till3")?
        .as_array()?
        .iter()
        .filter_map(|row| {
            let [first, second, third] = row.get("itemIdList")?.as_array()?.as_slice() else {
                return None;
            };
            let win_rate = rate(row.get("winRate").filter(|value| value.is_string()))?;
            let pick_rate = rate(row.get("pickRate").filter(|value| value.is_string()))?;
            Some(Row {
                ids: vec![
                    asset_id(Some(first))?,
                    asset_id(Some(second))?,
                    asset_id(Some(third))?,
                ],
                win_rate: Some(win_rate),
                pick_rate: Some(pick_rate),
                games: Some(integer(row.get("count"))?),
            })
        })
        .collect();
    rows.sort_by(|a, b| b.pick_rate.partial_cmp(&a.pick_rate).unwrap());
    rows.truncate(6);
    (!rows.is_empty()).then_some(rows)
}

fn parse(body: &str, query: CounterQuery) -> Option<RiftBuild> {
    let response: Value = serde_json::from_str(body).ok()?;
    let values = summary_values(&response)?;
    let root = values.first()?;
    let refs = resolved_field(values, root, "champSummary")?.as_array()?;
    let mut summaries = [None, None];
    for reference in refs {
        let row = resolve(values, reference)?;
        if !query.matches_summary(values, row) {
            return None;
        }
        let summary = Summary { values, row };
        if let Some(kind @ 0..=1) = integer(summary.field("buildTypeId")) {
            summaries[kind as usize] = Some(summary);
        }
    }
    let first = summaries.into_iter().flatten().next();
    if first.is_none()
        && (integer(resolved_field(values, root, "championId")) != Some(query.champion_id.0)
            || !query.matches_filter(values, resolved_field(values, root, "championArguments")?))
    {
        return None;
    }
    let mut build = RiftBuild {
        tier: first.and_then(|s| asset_id(s.field("psTier"))),
        lanes: first.map_or_else(Vec::new, Summary::lanes),
        core_items: vec![],
        core4_items: vec![],
        core5_items: vec![],
        starter_items: vec![],
        spells: vec![],
        boots: vec![],
        runes: vec![],
        rune_pages: vec![],
        shard_options: vec![],
        rune_stats: BTreeMap::new(),
        last_items: first
            .map(|s| s.ids(s.list("coreItemIdList")))
            .unwrap_or_default(),
        skill_priority: vec![],
        skill_order: vec![],
        skill_builds: skill_builds(summaries.into_iter().flatten()),
        weak: first.map(|s| s.opponents("counter")).unwrap_or_default(),
        strong: first
            .map(|s| s.opponents("counterEasy"))
            .unwrap_or_default(),
    };
    if let Some(top) = build.skill_builds.first() {
        build.skill_priority = top.priority.clone();
        build.skill_order = top.order.clone();
    }
    for s in summaries.into_iter().flatten() {
        for rank in 1..=5 {
            let prefix = format!("top{rank}ThreeCore");
            let ids = s.ids(s.list(&format!("{prefix}IdList")));
            if ids.len() == 3 {
                insert(&mut build.core_items, s.row(ids, &prefix));
            }
        }
        let starters = s
            .list("startingItemIdList")
            .iter()
            .flat_map(|r| s.ids(as_list(resolve(values, r))))
            .collect();
        insert(&mut build.starter_items, s.row(starters, "starting"));
        let spells = s.field_ids(&["spell1Id", "spell2Id"]);
        if spells.len() == 2 {
            insert(&mut build.spells, s.row(spells, "spell"));
        }
        if let Some(id) = asset_id(s.field("shoesId"))
            && !build.boots.contains(&id)
        {
            build.boots.push(id);
        }
        if let Some(rune) = s.runes()
            && !build.runes.iter().any(|r| {
                r.primary_style == rune.primary_style
                    && r.sub_style == rune.sub_style
                    && r.primary == rune.primary
                    && r.secondary == rune.secondary
                    && r.shards == rune.shards
            })
        {
            build.runes.push(rune);
        }
    }
    build.core_items.sort_by(|a, b| {
        b.pick_rate
            .partial_cmp(&a.pick_rate)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    build.core_items.truncate(5);
    Some(build)
}

fn insert(rows: &mut Vec<Row>, row: Row) {
    if !row.ids.is_empty() && !rows.iter().any(|r| r.ids == row.ids) {
        rows.push(row);
    }
}
#[derive(Clone, Copy)]
struct Summary<'a> {
    values: &'a [Value],
    row: &'a Value,
}

impl<'a> Summary<'a> {
    fn field(self, name: &str) -> Option<&'a Value> {
        resolved_field(self.values, self.row, name)
    }

    fn list(self, name: &str) -> &'a [Value] {
        as_list(self.field(name))
    }

    fn ids(self, references: &[Value]) -> Vec<u32> {
        references
            .iter()
            .filter_map(|reference| asset_id(resolve(self.values, reference)))
            .collect()
    }

    fn field_ids(self, fields: &[&str]) -> Vec<u32> {
        fields
            .iter()
            .filter_map(|name| asset_id(self.field(name)))
            .collect()
    }

    fn skills(self, name: &str) -> impl Iterator<Item = String> + 'a {
        // A missing entry stays as "" so later levels keep their position.
        self.list(name).iter().map(move |reference| {
            resolve(self.values, reference)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
    }

    fn row(self, ids: Vec<u32>, prefix: &str) -> Row {
        Row {
            ids,
            win_rate: rate(self.field(&format!("{prefix}Winrate"))),
            pick_rate: rate(self.field(&format!("{prefix}Pickrate"))),
            games: integer(self.field(&format!("{prefix}Count"))),
        }
    }
    fn opponents(self, prefix: &str) -> Vec<Opponent> {
        let rates = self.list(&format!("{prefix}WinrateList"));
        let counts = self.list(&format!("{prefix}CountList"));
        self.list(&format!("{prefix}ChampionIdList"))
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                Some(Opponent {
                    champion_id: asset_id(resolve(self.values, r))?,
                    win_rate: rate(resolve(self.values, rates.get(i)?))?,
                    games: integer(counts.get(i).and_then(|r| resolve(self.values, r))),
                })
            })
            .collect()
    }
    fn lanes(self) -> Vec<LaneShare> {
        let names = ["top", "jungle", "mid", "bottom", "support"];
        let mut lanes: Vec<_> = (1..=5)
            .filter_map(|rank| {
                let id = integer(self.field(&format!("top{rank}LaneId")))?;
                let lane = *names.get(id as usize)?;
                let ratio = rate(self.field(&format!("top{rank}LaneRatio")))?;
                (ratio > 0.0).then_some(LaneShare { lane, ratio })
            })
            .collect();
        lanes.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
        lanes
    }

    fn runes(self) -> Option<RuneBuild> {
        Some(RuneBuild {
            primary_style: asset_id(self.field("mainRuneCategory"))?,
            sub_style: asset_id(self.field("subRuneCategory"))?,
            primary: self.field_ids(&["mainRune1", "mainRune2", "mainRune3", "mainRune4"]),
            secondary: self.field_ids(&["subRune1", "subRune2"]),
            shards: ["statperk1Id", "statperk2Id", "statperk3Id"]
                .map(|key| asset_id(self.field(key)).unwrap_or_default())
                .to_vec(),
            win_rate: rate(self.field("runeTotalWinrate")),
            pick_rate: rate(self.field("runeTotalPickrate")),
        })
    }
}
fn as_list(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// Both summary rows as skill builds, most picked first, without duplicate orders.
fn skill_builds<'a>(summaries: impl Iterator<Item = Summary<'a>>) -> Vec<SkillBuild> {
    let mut builds: Vec<SkillBuild> = vec![];
    for s in summaries {
        let order: Vec<String> = s.skills("skillLv15List").take(15).collect();
        if order.iter().all(String::is_empty) || builds.iter().any(|b| b.order == order) {
            continue;
        }
        builds.push(SkillBuild {
            priority: s
                .skills("skillMasterList")
                .filter(|v| !v.is_empty())
                .collect(),
            order,
            win_rate: rate(s.field("skillMasterWinrate")),
            pick_rate: rate(s.field("skillMasterPickrate")),
            games: integer(s.field("skillMasterCount")),
        });
    }
    // Stable sort keeps buildTypeId order when pick rates tie or are missing.
    builds.sort_by(|a, b| {
        b.pick_rate
            .unwrap_or(0.0)
            .total_cmp(&a.pick_rate.unwrap_or(0.0))
    });
    builds
}

fn integer(value: Option<&Value>) -> Option<u32> {
    u32::try_from(value?.as_u64()?).ok()
}

fn asset_id(value: Option<&Value>) -> Option<u32> {
    integer(value).filter(|&id| id != 0)
}

fn rate(value: Option<&Value>) -> Option<f64> {
    let value = value?;
    let percentage = value.as_f64().or_else(|| value.as_str()?.parse().ok())?;
    (0.0..=100.0)
        .contains(&percentage)
        .then_some(percentage / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    const BODY: &str = include_str!("fixtures/lolps-rift-103-mid.json");
    const SPELLITEM: &str = include_str!("fixtures/lolps_spellitem_15_bottom.json");

    const RUNES: &str = include_str!("fixtures/lolps_runestatperk_39_top.json");

    fn versus_body(count: usize) -> String {
        let ids: Vec<_> = (1..=count).map(|i| (i + 10).to_string()).collect();
        let rates: Vec<_> = (0..count).map(|i| format!("{}.5", 40 + i)).collect();
        let games: Vec<_> = (0..count).map(|_| "100".to_string()).collect();
        format!(
            r#"{{"data":{{"counterChampionIdList":[{}],"counterWinrateList":[{}],"counterCountList":[{}]}}}}"#,
            ids.join(","),
            rates.join(","),
            games.join(",")
        )
    }

    #[test]
    fn versus_row_finds_the_lane_opponent() {
        let row = versus_row(&versus_body(5), 13).unwrap();
        assert!((row.win_rate - 0.425).abs() < 1e-9);
        assert_eq!(row.games, Some(100));
        assert!(versus_row(&versus_body(5), 99).is_none());
        assert!(versus_row("not json", 13).is_none());
    }

    #[test]
    fn versus_splits_into_weak_and_strong_pools() {
        let mut build = parse(BODY, query()).unwrap();
        assert!(apply_versus(&mut build, &versus_body(20)));
        let weak: Vec<_> = build.weak.iter().map(|o| o.champion_id).collect();
        let strong: Vec<_> = build.strong.iter().map(|o| o.champion_id).collect();
        assert_eq!(weak, [11, 12, 13, 14, 15, 16, 17, 18, 19, 20]);
        assert_eq!(strong, [30, 29, 28, 27, 26, 25, 24, 23, 22, 21]);
    }

    #[test]
    fn versus_with_few_opponents_does_not_overlap() {
        let mut build = parse(BODY, query()).unwrap();
        assert!(apply_versus(&mut build, &versus_body(8)));
        assert_eq!(build.weak.len(), 4);
        assert_eq!(build.strong.len(), 4);
        for w in &build.weak {
            assert!(build.strong.iter().all(|s| s.champion_id != w.champion_id));
        }
        assert!(apply_versus(&mut build, &versus_body(1)));
        assert_eq!((build.weak.len(), build.strong.len()), (1, 0));
    }

    #[test]
    fn versus_ignores_tiny_samples_when_enough_remain() {
        let mut build = parse(BODY, query()).unwrap();
        let ids: Vec<_> = (1..=20).map(|i| (i + 10).to_string()).collect();
        let rates: Vec<_> = (0..20).map(|i| if i == 0 { "0".into() } else { format!("{}.5", 40 + i) }).collect();
        let games: Vec<_> = (0..20).map(|i| if i == 0 { "2" } else { "300" }.to_string()).collect();
        let body = format!(
            r#"{{"data":{{"counterChampionIdList":[{}],"counterWinrateList":[{}],"counterCountList":[{}]}}}}"#,
            ids.join(","), rates.join(","), games.join(",")
        );
        assert!(apply_versus(&mut build, &body));
        assert!(build.weak.iter().chain(&build.strong).all(|o| o.champion_id != 11));
    }

    #[test]
    fn invalid_versus_keeps_existing_matchups() {
        let mut build = parse(BODY, query()).unwrap();
        let before: Vec<_> = build.weak.iter().map(|o| o.champion_id).collect();
        let mismatch = r#"{"data":{"counterChampionIdList":[1,2],"counterWinrateList":[40.0],"counterCountList":[1,2]}}"#;
        for invalid in ["garbage", "{}", mismatch] {
            assert!(!apply_versus(&mut build, invalid));
        }
        let after: Vec<_> = build.weak.iter().map(|o| o.champion_id).collect();
        assert_eq!(before, after);
    }

    #[test]
    fn parses_ranked_rune_pages_shards_and_slot_stats() {
        let q = CounterQuery {
            champion_id: ChampionId(39),
            lane_id: 0,
            ..query()
        };
        let mut build = parse(BODY, query()).unwrap();
        for invalid in ["garbage", "{}", RUNES] {
            assert!(!apply_runestatperk(&mut build, invalid, query()));
            assert!(
                build.rune_pages.is_empty()
                    && build.shard_options.is_empty()
                    && build.rune_stats.is_empty()
            );
        }
        assert!(apply_runestatperk(&mut build, RUNES, q));
        assert_eq!(build.rune_pages.len(), 10);
        let mut groups = BTreeMap::new();
        for page in &build.rune_pages {
            *groups.entry((page.primary[0], page.sub_style)).or_insert(0) += 1;
        }
        assert_eq!(
            groups,
            BTreeMap::from([((8010, 8300), 6), ((8010, 8400), 4)])
        );
        let first = &build.rune_pages[0];
        assert_eq!(first.primary_style, 8000);
        assert_eq!(first.primary, [8010, 9111, 9104, 8299]);
        assert_eq!(first.secondary, [8313, 8316]);
        assert_eq!(
            (
                first.stats.win_rate,
                first.stats.pick_rate,
                first.stats.games
            ),
            (51.65 / 100., 71.45 / 100., 27544)
        );
        let shard = &build.shard_options[0];
        assert_eq!(shard.shards, [5005, 5008, 5011]);
        assert_eq!(
            (
                shard.stats.win_rate,
                shard.stats.pick_rate,
                shard.stats.games
            ),
            (51.26 / 100., 83.99 / 100., 34335)
        );
        assert!(build.rune_stats.contains_key(&9104));
    }

    fn query() -> CounterQuery {
        CounterQuery {
            champion_id: ChampionId(103),
            lane_id: 2,
            tier_id: 2,
            version_id: 160,
        }
    }

    fn temp_cache_dir() -> PathBuf {
        std::env::temp_dir().join(format!(
            "porol-builds-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[tokio::test]
    async fn saved_build_round_trips_under_the_requested_patch_key() {
        let dir = temp_cache_dir();
        let q = query();
        let latest = TierFilter {
            tier_id: q.tier_id,
            version_id: None,
        };
        let explicit = TierFilter {
            version_id: Some(q.version_id),
            ..latest
        };
        let path = saved_path(&dir, q.champion_id, q.lane_id, latest);
        save(&path, q.version_id, BODY, None, None, None).unwrap();

        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[4..], BODY.as_bytes());
        let load = |filter| saved(dir.clone(), q.champion_id, Lane::Mid, filter);
        let build = load(latest).await.unwrap();
        let expected = parse(BODY, q).unwrap();
        assert_eq!(
            serde_json::to_value(build).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
        assert!(load(explicit).await.is_none());
        assert!(
            saved(dir.clone(), q.champion_id, Lane::Top, latest)
                .await
                .is_none()
        );

        save(&path, q.version_id, "corrupt response", None, None, None).unwrap();
        assert!(load(latest).await.is_none());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn applies_spell_pairs_with_rates_from_spellitem() {
        let q = CounterQuery {
            champion_id: ChampionId(15),
            lane_id: 3,
            ..query()
        };
        let response: Value = serde_json::from_str(SPELLITEM).unwrap();
        let rows = parse_spell_rows(&response, q).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].ids, [4, 21]);
        assert!((rows[0].pick_rate.unwrap() - 0.5899).abs() < 1e-8);
        assert!((rows[0].win_rate.unwrap() - 0.5053).abs() < 1e-8);
        assert_eq!(rows[0].games, Some(16415));
        assert_eq!(rows[1].ids, [3, 4]);
        assert!(parse_spell_rows(&response, query()).is_none());
    }

    #[test]
    fn parses_and_ranks_spellitem_triples_including_different_item_orders() {
        let q = CounterQuery {
            champion_id: ChampionId(15),
            lane_id: 3,
            ..query()
        };
        let mut response: Value = serde_json::from_str(SPELLITEM).unwrap();
        let rows = response["data"]["itemWinrates"]["till3"]
            .as_array_mut()
            .unwrap();
        rows.reverse();
        for (field, value) in [
            ("itemIdList", serde_json::json!([1, 2, 0])),
            ("itemIdList", serde_json::json!([1, 2, 3, 4])),
            ("winRate", serde_json::json!("NaN")),
            ("winRate", serde_json::json!("101")),
            ("pickRate", serde_json::json!(100)),
            ("count", serde_json::json!(-1)),
        ] {
            let mut invalid = serde_json::json!({
                "itemIdList": [1, 2, 3], "winRate": "100", "pickRate": "100", "count": 100
            });
            invalid[field] = value;
            rows.push(invalid);
        }
        for body in [SPELLITEM, response.to_string().as_str()] {
            let rows = parse_spellitem(body, q).unwrap();
            assert_eq!(rows.len(), 6);
            assert_eq!(rows[0].ids, [3032, 6675, 3031]);
            assert!((rows[0].win_rate.unwrap() - 0.5917).abs() < 1e-8);
            assert!((rows[0].pick_rate.unwrap() - 0.3518).abs() < 1e-8);
            assert_eq!(rows[0].games, Some(6907));
            assert_eq!(rows[3].ids, [3032, 3031, 6675]);
            assert_eq!(rows[4].ids, [3508, 6675, 3033]);
            assert_eq!(rows[5].ids, [3032, 6675, 3036]);
        }
    }

    #[tokio::test]
    async fn saved_cores_round_trip_and_unusable_cores_fall_back() {
        let dir = temp_cache_dir();
        let q = query();
        let filter = TierFilter {
            tier_id: q.tier_id,
            version_id: None,
        };
        let path = saved_path(&dir, q.champion_id, q.lane_id, filter);
        let cores_path = path.with_extension("cores");
        let mut response: Value = serde_json::from_str(SPELLITEM).unwrap();
        // Reuse the captured triples with the query from the captured summary.
        let item_winrates = &mut response["data"]["itemWinrates"];
        item_winrates["championId"] = q.champion_id.0.into();
        item_winrates["laneId"] = q.lane_id.into();
        let matching = response.to_string();
        let expected = serde_json::to_value(parse(BODY, q).unwrap()).unwrap();
        let load = || saved(dir.clone(), q.champion_id, Lane::Mid, filter);

        let mut runes: Value = serde_json::from_str(RUNES).unwrap();
        let data = &mut runes["data"];
        for (field, id) in query_fields(q) {
            data["runeWinrates"][field] = id.into();
            for row in data["statperkWinrates"].as_array_mut().unwrap() {
                row[field] = id.into();
            }
        }
        let runes = runes.to_string();
        let runes_path = path.with_extension("runes");
        save(
            &path,
            q.version_id,
            BODY,
            Some(&matching),
            Some(&runes),
            None,
        )
        .unwrap();
        assert_eq!(
            read_saved_body(&runes_path),
            Some((q.version_id, runes.clone()))
        );
        let restored = load().await.unwrap();
        assert_eq!(restored.rune_pages.len(), 10);
        assert_eq!(restored.shard_options[0].shards, [5005, 5008, 5011]);
        assert!(restored.rune_stats.contains_key(&9104));
        for (version, body) in [(q.version_id, "{"), (q.version_id + 1, runes.as_str())] {
            write_saved_body(&runes_path, version, body).unwrap();
            let restored = load().await.unwrap();
            assert!(
                restored.rune_pages.is_empty()
                    && restored.shard_options.is_empty()
                    && restored.rune_stats.is_empty()
            );
        }
        let bytes = fs::read(&cores_path).unwrap();
        assert_eq!(&bytes[..4], &q.version_id.to_le_bytes());
        assert_eq!(&bytes[4..], matching.as_bytes());
        let build = load().await.unwrap();
        assert_eq!(build.core_items.len(), 6);
        assert_eq!(build.core_items[0].ids, [3032, 6675, 3031]);
        assert_eq!(build.core_items[4].ids, [3508, 6675, 3033]);
        assert_eq!(
            build.last_items,
            [3032, 6675, 3031, 3508, 3033, 3036, 6676, 3026, 3072, 3156]
        );
        assert_eq!(build.boots, [3006, 3008, 3009, 3047]);
        let mut actual = serde_json::to_value(build).unwrap();
        assert_eq!(actual["core4Items"][0]["ids"], serde_json::json!([3036]));
        assert_eq!(actual["core5Items"][0]["ids"], serde_json::json!([3026]));
        for key in [
            "coreItems",
            "core4Items",
            "core5Items",
            "lastItems",
            "boots",
            "starterItems",
        ] {
            actual[key] = expected[key].clone();
        }
        assert_eq!(actual, expected);

        let mut build = parse(BODY, q).unwrap();
        assert!(!apply_spellitem(&mut build, SPELLITEM, q));
        assert_eq!(serde_json::to_value(build).unwrap(), expected);
        for key in ["till3", "till4", "till5", "shoes", "starting"] {
            response["data"]["itemWinrates"][key] = serde_json::json!([]);
        }
        let empty = response.to_string();
        let oversized = format!("{matching}{}", " ".repeat(MAX_BODY_BYTES as usize));
        for (version, body) in [
            (q.version_id, "corrupt response"),
            (q.version_id, SPELLITEM),
            (q.version_id + 1, matching.as_str()),
            (q.version_id, empty.as_str()),
            (q.version_id, oversized.as_str()),
        ] {
            write_saved_body(&cores_path, version, body).unwrap();
            assert_eq!(
                serde_json::to_value(load().await.unwrap()).unwrap(),
                expected
            );
        }

        save(&path, q.version_id, BODY, None, None, None).unwrap();
        assert!(!cores_path.exists());
        assert!(!runes_path.exists());
        assert_eq!(
            serde_json::to_value(load().await.unwrap()).unwrap(),
            expected
        );
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn pruning_removes_the_oldest_build_and_its_cores() {
        let dir = temp_cache_dir();
        let oldest = dir.join("oldest.build");
        save(&oldest, 160, BODY, Some(SPELLITEM), Some(RUNES), None).unwrap();
        fs::File::options()
            .write(true)
            .open(&oldest)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
        for index in 1..MAX_SAVED_BUILDS {
            write_saved_body(&dir.join(format!("{index}.build")), 160, "").unwrap();
        }
        let newest = dir.join("newest.build");
        save(&newest, 160, BODY, Some(SPELLITEM), Some(RUNES), None).unwrap();
        assert!(!oldest.exists());
        assert!(!oldest.with_extension("cores").exists());
        assert!(!oldest.with_extension("runes").exists());
        assert!(newest.with_extension("runes").exists());
        assert!(newest.exists());
        assert!(newest.with_extension("cores").exists());
        let mut builds = 0;
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().unwrap() == "build" {
                builds += 1;
            }
            fs::remove_file(path).unwrap();
        }
        assert_eq!(builds, MAX_SAVED_BUILDS);
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn parses_captured_mid_summary() {
        let b = parse(BODY, query()).unwrap();
        assert_eq!(b.core_items[0].ids, [3118, 4645, 3157]);
        assert_eq!(b.core_items[0].games, Some(8251));
        assert!((b.core_items[0].pick_rate.unwrap() - 0.2474).abs() < 1e-8);
        assert_eq!(b.core_items.len(), 5);
        assert_eq!(b.last_items, [3118, 4645, 3157, 3089]);
        assert!(!b.starter_items.is_empty());
        assert!(!b.boots.is_empty());
        assert_eq!(b.skill_order.len(), 15);
        assert!((1..=2).contains(&b.skill_builds.len()));
        assert_eq!(b.skill_builds[0].order, b.skill_order);
        assert_eq!(b.skill_builds[0].priority, b.skill_priority);
        assert!(b.skill_builds.windows(2).all(|w| w[0].order != w[1].order
            && w[0].pick_rate.unwrap_or(0.0) >= w[1].pick_rate.unwrap_or(0.0)));
        assert_eq!(b.runes.len(), 2);
        assert_eq!(b.strong[0].games, Some(706));
        assert_eq!(b.spells.len(), 1);
        assert!(b.spells[0].games.is_none());
        assert!(
            parse(
                BODY,
                CounterQuery {
                    lane_id: 3,
                    ..query()
                }
            )
            .is_none()
        );
    }

    #[test]
    fn ranks_unique_triples_from_both_summaries_and_caps_at_five() {
        let mut response: Value = serde_json::from_str(BODY).unwrap();
        let values = response["nodes"][3]["data"].as_array_mut().unwrap();
        let second = values[2][1].as_u64().unwrap() as usize;
        for rank in 1..=3 {
            let list = values.len();
            values.push(serde_json::json!([list + 1, list + 2, list + 3]));
            values.extend([1000 + rank, 2000, 3000].map(Value::from));
            values[second][format!("top{rank}ThreeCoreIdList")] = list.into();
            let rate = values.len();
            values.push((30 + rank).into());
            values[second][format!("top{rank}ThreeCorePickrate")] = rate.into();
        }
        let build = parse(&response.to_string(), query()).unwrap();
        assert_eq!(build.core_items.len(), 5);
        assert_eq!(build.core_items[0].ids, [1003, 2000, 3000]);
        assert_eq!(build.core_items[4].ids, [3118, 3100, 3157]);
    }

    #[test]
    fn accepts_empty_matching_summary() {
        let mut response: Value = serde_json::from_str(BODY).unwrap();
        response["nodes"][3]["data"][2] = serde_json::json!([]);
        let body = response.to_string();
        assert!(parse(&body, query()).unwrap().runes.is_empty());
        assert!(
            parse(
                &body,
                CounterQuery {
                    tier_id: 13,
                    ..query()
                }
            )
            .is_none()
        );
    }

    #[test]
    fn late_core_rows_aggregate_the_final_item_and_rank_by_pick_rate() {
        let q = CounterQuery {
            champion_id: ChampionId(15),
            lane_id: 3,
            ..query()
        };
        let mut response: Value = serde_json::from_str(SPELLITEM).unwrap();
        response["data"]["itemWinrates"]["till4"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "itemIdList": [3032, 6675, 3031, 9999], "count": 19,
                "winRate": "100", "pickRate": "90"
            }));

        let fourth = parse_late_core_rows(&response, q, "till4", 4);
        assert_eq!(fourth.len(), 6);
        assert_eq!(fourth[0].ids, [3036]);
        assert_eq!(fourth[0].games, Some(3960));
        assert!((fourth[0].pick_rate.unwrap() - 0.3513).abs() < 1e-8);
        assert!((fourth[0].win_rate.unwrap() - 0.6156702525252525).abs() < 1e-8);

        let fifth = parse_late_core_rows(&response, q, "till5", 5);
        assert_eq!(fifth[0].ids, [3026]);
        assert_eq!(fifth[0].games, Some(1877));
        assert!((fifth[0].pick_rate.unwrap() - 0.4054).abs() < 1e-8);
        assert!((fifth[0].win_rate.unwrap() - 0.6451832711774107).abs() < 1e-8);
        assert!(parse_late_core_rows(&response, query(), "till5", 5).is_empty());
    }

    #[test]
    fn late_core_rows_apply_the_minimum_after_aggregation() {
        let q = query();
        let mut winrates = serde_json::json!({
            "till5": [
                {"itemIdList": [1, 2, 3, 4, 5], "count": 10, "winRate": "20", "pickRate": "1"},
                {"itemIdList": [2, 1, 3, 4, 5], "count": 10, "winRate": "50", "pickRate": "2"},
                {"itemIdList": [3, 1, 2, 4, 5], "count": 10, "winRate": "80", "pickRate": "3"},
                {"itemIdList": [1, 2, 3, 4, 6], "count": 10, "winRate": "50", "pickRate": "1"},
                {"itemIdList": [2, 1, 3, 4, 6], "count": 5, "winRate": "60", "pickRate": "1"},
            ],
        });
        for (key, id) in query_fields(q) {
            winrates[key] = id.into();
        }
        let response = serde_json::json!({"data": {"itemWinrates": winrates}});

        let rows = parse_late_core_rows(&response, q, "till5", 5);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].ids, [5]);
        assert_eq!(rows[0].games, Some(30));
        assert!((rows[0].win_rate.unwrap() - 0.5).abs() < 1e-8);
        assert!((rows[0].pick_rate.unwrap() - 0.06).abs() < 1e-8);
    }

    #[test]
    fn core_items_skip_small_samples_and_cap_at_ten() {
        let q = query();
        let row = |ids: [u32; 3], pick: &str, count: u32| serde_json::json!({"itemIdList": ids, "pickRate": pick, "winRate": "50", "count": count});
        let mut winrates = serde_json::json!({
            "till3": [
                row([1, 2, 3], "5.0", 100),
                row([4, 5, 6], "4.0", 19),
                row([7, 8, 9], "0.9", 100),
                row([10, 11, 12], "3.0", 50),
            ],
            "till5": [row([13, 14, 15], "2.0", 20), row([16, 17, 18], "1.0", 20)],
        });
        for (key, id) in query_fields(q) {
            winrates[key] = id.into();
        }
        let response = serde_json::json!({"data": {"itemWinrates": winrates}});
        assert_eq!(
            parse_five_core_items(&response, q).unwrap(),
            [1, 2, 3, 10, 11, 12, 13, 14, 15, 16]
        );
    }

    #[test]
    fn starter_items_take_top_two_by_pick_rate() {
        let q = query();
        let row = |ids: serde_json::Value, pick: &str| serde_json::json!({"itemIdList": ids, "pickRate": pick, "winRate": "51.17", "count": 100});
        let mut winrates = serde_json::json!({"starting": [
            row(serde_json::json!([[1086], [2003, 2003]]), "2.71"),
            row(serde_json::json!([[1055], [2003]]), "96.55"),
            row(serde_json::json!([[1054], [2003]]), "0.5"),
        ]});
        for (key, id) in query_fields(q) {
            winrates[key] = id.into();
        }
        let response = serde_json::json!({"data": {"itemWinrates": winrates}});
        let rows = parse_starter_rows(&response, q).unwrap();
        let ids: Vec<_> = rows.iter().map(|row| row.ids.clone()).collect();
        assert_eq!(ids, [vec![1055, 2003], vec![1086, 2003, 2003]]);
        assert_eq!(rows[0].games, Some(100));
    }

    #[test]
    fn core_items_fill_from_half_percent_combos_when_short() {
        let q = query();
        let row = |ids: [u32; 3], pick: &str, count: u32| serde_json::json!({"itemIdList": ids, "pickRate": pick, "winRate": "50", "count": count});
        let mut winrates = serde_json::json!({
            "till3": [
                row([1, 2, 3], "5.0", 100),
                row([1, 2, 4], "0.9", 100),
                row([1, 5, 6], "0.4", 100),
                row([1, 7, 8], "0.6", 19),
            ],
            "till5": [row([1, 2, 9], "0.5", 30)],
        });
        for (key, id) in query_fields(q) {
            winrates[key] = id.into();
        }
        let response = serde_json::json!({"data": {"itemWinrates": winrates}});
        assert_eq!(
            parse_five_core_items(&response, q).unwrap(),
            [1, 2, 3, 4, 9]
        );
    }
}
