use super::*;
#[path = "opgg_api.rs"]
pub(super) mod api;
use serde_json::Value;

#[derive(Deserialize)]
pub struct ModeQuery {
    region: String,
    tier: Option<String>,
    patch: Option<String>,
}

const TIERS: &[&str] = &[
    "all",
    "challenger",
    "grandmaster",
    "master_plus",
    "master",
    "diamond_plus",
    "diamond",
    "emerald_plus",
    "emerald",
    "platinum_plus",
    "platinum",
    "gold_plus",
    "gold",
    "silver",
    "bronze",
    "iron",
];

pub(super) fn valid_patch(patch: &str) -> bool {
    patch.split_once('.').is_some_and(|(major, minor)| {
        [major, minor]
            .iter()
            .all(|s| (1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
    })
}

#[derive(Deserialize, Serialize)]
pub struct ModeChampion {
    id: u32,
    key: String,
    name: String,
    image_url: String,
    tier: Option<u8>,
    rank: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rank_change: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    avg_place: Option<f64>,
    win_rate: Option<f64>,
    pick_rate: Option<f64>,
}

#[derive(Serialize)]
pub struct ModeList {
    entries: Vec<ModeChampion>,
    versions: Vec<String>,
    patch: String,
}

pub(super) fn safe_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
pub(super) fn safe_image(url: &str) -> bool {
    url.starts_with("https://opgg-static.akamaized.net/") && url.len() <= 2048
}

#[derive(Serialize, Default)]
pub(super) struct Cell {
    text: Vec<String>,
    pub(super) images: Vec<Asset>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) skill_order: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) skill_priority: Vec<String>,
}
#[derive(Clone, Serialize)]
pub(super) struct Asset {
    name: String,
    image_url: String,
}
#[derive(Serialize)]
pub(super) struct BuildTable {
    pub(super) title: String,
    headers: Vec<String>,
    pub(super) rows: Vec<Vec<Cell>>,
}

const HEALTH_POTION_ID: u32 = 2003;
/// 충전형 물약은 시작 아이템 조합에서 맨 뒤에 둔다.
const REFILLABLE_POTION_ID: u32 = 2031;

struct StarterStats {
    play: u64,
    win: u64,
    pick_rate: f64,
}

impl StarterStats {
    fn win_rate(&self) -> f64 {
        self.win as f64 / self.play as f64
    }

    fn into_cells(self, items: Cell) -> Vec<Cell> {
        vec![
            items,
            Cell {
                text: vec![percent(self.pick_rate), games(self.play)],
                ..Default::default()
            },
            Cell {
                text: vec![percent(self.win_rate())],
                ..Default::default()
            },
        ]
    }
}

struct StarterRow {
    ids: Vec<u32>,
    items: Cell,
    stats: Option<StarterStats>,
}

fn merge_starter_rows(rows: impl IntoIterator<Item = StarterRow>) -> Vec<StarterRow> {
    let mut indices = HashMap::new();
    let mut merged: Vec<StarterRow> = Vec::new();
    for mut row in rows {
        row.ids.sort_unstable();
        let index = indices
            .entry(std::mem::take(&mut row.ids))
            .or_insert(merged.len());
        if let Some(previous) = merged.get_mut(*index) {
            if let (Some(total), Some(stats)) = (&mut previous.stats, row.stats) {
                total.play += stats.play;
                total.win += stats.win;
                total.pick_rate += stats.pick_rate;
            }
        } else {
            merged.push(row);
        }
    }
    merged.sort_by_key(|row| std::cmp::Reverse(row.stats.as_ref().map(|stats| stats.play)));
    merged
}

fn percent(rate: f64) -> String {
    format!("{:.2}%", rate * 100.0)
}

fn games(play: u64) -> String {
    let digits = play.to_string();
    let mut text = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            text.push(',');
        }
        text.push(c);
    }
    text.push_str("게임");
    text
}

type Records = HashMap<String, Value>;
fn resolved<'a>(v: &'a Value, records: &'a Records) -> &'a Value {
    v.as_str()
        .and_then(|s| s.strip_prefix("$L"))
        .and_then(|id| records.get(id))
        .unwrap_or(v)
}
fn tag(v: &Value) -> Option<&str> {
    (v.get(0)?.as_str()? == "$")
        .then(|| v.get(1)?.as_str())
        .flatten()
}

// Follow only React children. A shared visit budget also bounds cyclic or repeated references.
fn walk<'a>(
    v: &'a Value,
    records: &'a Records,
    depth: usize,
    budget: &mut usize,
    visit: &mut impl FnMut(&'a Value) -> bool,
) -> Result<()> {
    if depth > 96 || *budget == 0 {
        return Err(Error::TooLarge);
    }
    *budget -= 1;
    if let Some(id) = v.as_str().and_then(|s| s.strip_prefix("$L")) {
        if !records.contains_key(id) {
            return Err(Error::Invalid);
        }
    }
    let v = resolved(v, records);
    if !visit(v) {
        return Ok(());
    }
    if tag(v).is_some() {
        if let Some(child) = v[3].get("children") {
            walk(child, records, depth + 1, budget, visit)?;
        }
    } else if let Some(children) = v.as_array() {
        for child in children {
            walk(child, records, depth + 1, budget, visit)?;
        }
    }
    Ok(())
}

fn nodes<'a>(
    v: &'a Value,
    records: &'a Records,
    name: &str,
    budget: &mut usize,
) -> Result<Vec<&'a Value>> {
    let mut nodes = Vec::new();
    walk(v, records, 0, budget, &mut |v| {
        if tag(v) == Some(name) {
            nodes.push(v);
            false
        } else {
            true
        }
    })?;
    Ok(nodes)
}

fn cell(v: &Value, records: &Records, budget: &mut usize) -> Result<Cell> {
    let mut cell = Cell::default();
    walk(v, records, 0, budget, &mut |v| {
        if tag(v) == Some("svg") {
            return false;
        }
        if let Some(props) = v.get(3).filter(|_| tag(v).is_some()) {
            if let (Some(src), Some(name)) = (props["src"].as_str(), props["alt"].as_str()) {
                if safe_image(src) {
                    cell.images.push(Asset {
                        image_url: src.into(),
                        name: name.into(),
                    });
                }
            }
        }
        if let Some(s) = v
            .as_str()
            .filter(|s| !s.starts_with('$') && !s.trim().is_empty())
        {
            cell.text.push(s.to_owned());
        } else if let Value::Number(number) = v {
            cell.text.push(number.to_string());
        }
        true
    })?;
    Ok(cell)
}

// Tables can live inside a larger record, with caption, body or individual rows in lazy records.
fn table_roots<'a>(v: &'a Value, records: &'a Records, roots: &mut Vec<(&'a str, &'a Value)>) {
    if let Some(children) = v
        .get(3)
        .and_then(|p| p.get("children"))
        .filter(|_| tag(v).is_some())
    {
        if let Some(caption) = children
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| resolved(v, records))
            .find(|v| tag(v) == Some("caption"))
            .and_then(|v| v[3]["children"].as_str())
        {
            roots.push((caption, v));
            return;
        }
        table_roots(children, records, roots);
    } else if let Some(a) = v.as_array() {
        for x in a {
            table_roots(x, records, roots);
        }
    }
}

const ARENA_TABLES: &[&str] = &[
    "스킬 빌드",
    "시작 아이템",
    "신발",
    "프리즘 아이템",
    "핵심 빌드",
];
const ARAM_TABLES: &[&str] = &[
    "소환사 주문",
    "스킬 빌드",
    "시작 아이템",
    "신발",
    "핵심 빌드",
];

pub(super) fn build_tables(payload: &str, mode: &str) -> (Vec<BuildTable>, Vec<String>) {
    let expected = match mode {
        "arena" => ARENA_TABLES,
        "aram-mayhem" => &["소환사 주문", "핵심 빌드"],
        _ => ARAM_TABLES,
    };
    let mut records = Records::new();
    let mut malformed = false;
    for (id, raw) in payload.lines().filter_map(|l| l.split_once(':')) {
        if raw.starts_with('[') && !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            match serde_json::from_str(raw) {
                Ok(record) => {
                    records.insert(id.to_owned(), record);
                }
                Err(_) => malformed = true,
            }
        }
    }
    let mut roots = Vec::new();
    let mut visited = std::collections::HashSet::new();
    // Preserve page order, including spell alternatives.
    for id in payload
        .lines()
        .filter_map(|l| l.split_once(':').map(|(id, _)| id))
    {
        if !visited.insert(id) {
            continue;
        }
        if let Some(v) = records.get(id) {
            table_roots(v, &records, &mut roots);
        }
    }
    let mut tables: Vec<BuildTable> = Vec::new();
    let mut budget = 150_000;
    let mut failed = Vec::new();
    for (caption, root) in roots {
        let title = match caption {
            "SummonerSpells Table" => "소환사 주문",
            "Items Table" => "시작 아이템",
            "Boots Table" => "신발",
            "Builds Table" => "핵심 빌드",
            "SkillOrder Table" => "스킬 빌드",
            "프리즘 아이템" | "핵심 빌드" | "시작 아이템" | "신발" => caption,
            _ => continue,
        };
        // Mayhem publishes skill builds when available, but only requires spells and core items.
        if mode == "aram-mayhem" && !expected.contains(&title) && title != "스킬 빌드" {
            continue;
        }
        let Ok((headers, rows)) = table_contents(root, caption, &records, &mut budget) else {
            if !failed.iter().any(|name| name == title) {
                failed.push(title.to_owned());
            }
            continue;
        };
        if let Some(previous) = tables
            .iter_mut()
            .find(|t| t.title == title && t.headers == headers)
        {
            previous.rows.extend(rows);
        } else {
            tables.push(BuildTable {
                title: title.into(),
                headers,
                rows,
            });
        }
    }
    if mode == "aram" {
        for table in tables
            .iter_mut()
            .filter(|table| table.title == "시작 아이템")
        {
            table.rows = web_starter_rows(std::mem::take(&mut table.rows));
        }
    }
    for &title in expected {
        if !tables.iter().any(|t| t.title == title) && !failed.iter().any(|name| name == title) {
            failed.push(title.to_owned());
        }
    }
    if malformed && failed.is_empty() {
        failed.push("빌드 표 일부".into());
    }
    (tables, failed)
}

fn web_item_id(asset: &Asset) -> Option<u32> {
    let (_, filename) = asset.image_url.rsplit_once("/item/")?;
    filename
        .split('?')
        .next()?
        .strip_suffix(".png")?
        .parse()
        .ok()
}

fn web_starter_stats(picked: &Cell, won: &Cell) -> Option<StarterStats> {
    let percentage = |text: &str| {
        let points = text.trim().strip_suffix('%')?.parse::<f64>().ok()?;
        (0.0..=100.0).contains(&points).then_some(points / 100.0)
    };
    let [pick_rate, games] = picked.text.as_slice() else {
        return None;
    };
    let [win_rate] = won.text.as_slice() else {
        return None;
    };
    let play: u32 = games
        .trim()
        .strip_suffix("게임")?
        .trim()
        .replace(',', "")
        .parse()
        .ok()?;
    if play == 0 {
        return None;
    }
    Some(StarterStats {
        play: play.into(),
        // The web table publishes win percentages rounded for display.
        win: (percentage(win_rate)? * f64::from(play)).round() as u64,
        pick_rate: percentage(pick_rate)?,
    })
}

fn web_starter_rows(rows: Vec<Vec<Cell>>) -> Vec<Vec<Cell>> {
    let mut other_rows = Vec::new();
    let combinations = rows.into_iter().filter_map(|mut row| {
        let items = row.first_mut()?;
        let has_items = !items.images.is_empty();
        items
            .images
            .retain(|asset| web_item_id(asset) != Some(HEALTH_POTION_ID));
        items
            .images
            .sort_by_key(|asset| web_item_id(asset) == Some(REFILLABLE_POTION_ID));
        if has_items && items.images.is_empty() {
            return None;
        }
        let ids = items
            .images
            .iter()
            .map(web_item_id)
            .collect::<Option<Vec<_>>>();
        let stats = match row.as_slice() {
            [_, picked, won] => web_starter_stats(picked, won),
            _ => None,
        };
        if let Some(ids) = ids.filter(|ids| !ids.is_empty())
            && (row.len() == 1 || stats.is_some())
        {
            return Some(StarterRow {
                ids,
                items: std::mem::take(&mut row[0]),
                stats,
            });
        }
        other_rows.push(row);
        None
    });
    let mut merged: Vec<_> = merge_starter_rows(combinations)
        .into_iter()
        .map(|row| match row.stats {
            Some(stats) => stats.into_cells(row.items),
            None => vec![row.items],
        })
        .collect();
    merged.extend(other_rows);
    merged
}

fn table_contents(
    root: &Value,
    caption: &str,
    records: &Records,
    budget: &mut usize,
) -> Result<(Vec<String>, Vec<Vec<Cell>>)> {
    let mut headers = Vec::new();
    for th in nodes(root, records, "th", budget)? {
        headers.push(cell(th, records, budget)?.text.join(" "));
    }
    let mut rows = Vec::new();
    for tr in nodes(root, records, "tr", budget)? {
        let mut row = Vec::new();
        for td in nodes(tr, records, "td", budget)? {
            let mut value = cell(td, records, budget)?;
            if caption == "SkillOrder Table" && row.is_empty() {
                walk(td, records, 0, budget, &mut |node| {
                    if tag(node).is_some() && node[3]["metaType"] == "skill" {
                        if let Some(skill @ ("Q" | "W" | "E" | "R")) = node[3]["extraData"].as_str()
                        {
                            value.skill_priority.push(skill.to_owned());
                        }
                    }
                    true
                })?;
                for span in nodes(td, records, "span", budget)? {
                    if span[2]
                        .as_str()
                        .and_then(|s| s.parse::<usize>().ok())
                        .is_some()
                    {
                        let step = cell(span, records, budget)?;
                        if let Some(skill) = step
                            .text
                            .last()
                            .filter(|s| matches!(s.as_str(), "Q" | "W" | "E" | "R"))
                        {
                            value.skill_order.push(skill.clone());
                        }
                    }
                }
            }
            row.push(value);
        }
        if !row.is_empty() {
            rows.push(row);
        }
    }
    if matches!(caption, "Items Table" | "Boots Table" | "Builds Table")
        && headers.len() == 1
        && rows.iter().any(|r| r.len() == 3)
    {
        headers.extend(["픽률".into(), "승률".into()]);
    }
    if headers.is_empty()
        || rows.is_empty()
        || rows.iter().any(|row| {
            row.len() != headers.len()
                && !matches!(row.as_slice(), [cell] if cell.text == ["데이터가 존재하지 않습니다."] || cell.text == ["데이터 표본 수가 부족합니다."])
        })
        || rows
            .iter()
            .flatten()
            .any(|cell| cell.text.is_empty() && cell.images.is_empty())
    {
        return Err(Error::Invalid);
    }
    Ok((headers, rows))
}

#[derive(Deserialize, Serialize)]
struct ArenaStats {
    avg_place: f64,
    #[serde(with = "placement_percent")]
    first_place: f64,
    ban_rate: f64,
}
// Store a fraction in Rust while preserving the percentage points consumed by the UI.
mod placement_percent {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        fraction: &f64,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(fraction * 100.0)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        Ok(f64::deserialize(deserializer)? / 100.0)
    }
}

#[derive(Deserialize, Serialize)]
struct Teammate {
    champion_name: String,
    avg_place: f64,
    champion_image_url: String,
    // 함께 뛴 게임 수와 비율(0~1). 예전 캐시에는 없을 수 있다.
    #[serde(default)]
    champion_id: u32,
    #[serde(default)]
    champion_key: String,
    #[serde(default)]
    play: u32,
    #[serde(default)]
    pick_rate: f64,
    #[serde(default)]
    first_place_rate: f64,
}
#[derive(Deserialize, Serialize)]
struct RuneBuild {
    primary_rune_ids: Vec<u32>,
    secondary_rune_ids: Vec<u32>,
    stat_mod_ids: Vec<u32>,
    play: u32,
    win_rate: f64,
    pick_rate: f64,
}
#[derive(Serialize)]
pub struct ModeBuild {
    champion: ModeChampion,
    patch: String,
    tables: Vec<BuildTable>,
    failed_tables: Vec<String>,
    stats: Option<ArenaStats>,
    teammates: Vec<Teammate>,
    runes: Vec<RuneBuild>,
}

pub(super) fn verify_champion(payload: &str, key: &str) -> Result<()> {
    let page_key: String = marked(payload, r#""championKey":""#, r#""championKey":"#)?;
    if page_key == key {
        Ok(())
    } else {
        Err(Error::Invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aram_web_starter_items_merge_and_arena_keeps_potions() {
        use serde_json::json;

        let row = |ids: &[u32], stats: Option<(&str, &str, &str)>| {
            let images: Vec<_> = ids
                .iter()
                .map(|id| {
                    json!(["$", "img", null, {
                        "src": format!("https://opgg-static.akamaized.net/meta/item/{id}.png"),
                        "alt": id.to_string(),
                    }])
                })
                .collect();
            let mut cells = vec![json!(["$", "td", null, {"children": images}])];
            if let Some((picked, played, won)) = stats {
                cells.extend([
                    json!(["$", "td", null, {"children": [picked, played]}]),
                    json!(["$", "td", null, {"children": won}]),
                ]);
            }
            json!(["$", "tr", null, {"children": cells}])
        };
        let payload = |with_stats: bool| {
            let stats = |pick, play, win| with_stats.then_some((pick, play, win));
            let table = json!(["$", "table", null, {"children": [
                ["$", "caption", null, {"children": "Items Table"}],
                ["$", "tr", null, {"children": ["$", "th", null, {"children": "시작 아이템"}]}],
                row(&[2031], stats("25.00%", "50게임", "50.00%")),
                row(&[HEALTH_POTION_ID, 3803, HEALTH_POTION_ID], stats("10.00%", "20게임", "25.00%")),
                row(&[HEALTH_POTION_ID], stats("50.00%", "100게임", "50.00%")),
                row(&[3803], stats("20.00%", "40게임", "75.00%")),
            ]}]);
            format!("0:{table}")
        };

        let with_stats = payload(true);
        let (aram, _) = build_tables(&with_stats, "aram");
        let rows = &aram[0].rows;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0].images.len(), 1);
        assert_eq!(rows[0][0].images[0].name, "3803");
        assert_eq!(rows[0][1].text, ["30.00%", "60게임"]);
        assert_eq!(rows[0][2].text, ["58.33%"]);
        assert_eq!(rows[1][0].images.len(), 1);
        assert_eq!(rows[1][0].images[0].name, "2031");

        let (arena, _) = build_tables(&with_stats, "arena");
        assert_eq!(arena[0].rows.len(), 4);
        assert_eq!(arena[0].rows[1][0].images.len(), 3);
        assert_eq!(
            web_item_id(&arena[0].rows[1][0].images[0]),
            Some(HEALTH_POTION_ID)
        );
        assert_eq!(arena[0].rows[1][1].text, ["10.00%", "20게임"]);

        let (without_stats, _) = build_tables(&payload(false), "aram");
        let rows = &without_stats[0].rows;
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .all(|row| row.len() == 1 && row[0].images.len() == 1)
        );
        assert_eq!(rows[0][0].images[0].name, "2031");
        assert_eq!(rows[1][0].images[0].name, "3803");
    }

    #[test]
    fn reads_numeric_placement_and_keeps_master_priority_separate_from_level_order() {
        let (tables, missing) =
            build_tables(include_str!("../fixtures/opgg-build-tables.rsc"), "arena");
        assert_eq!(missing, ["신발", "프리즘 아이템"]);
        assert_eq!(tables[0].headers, ["평균 순위", "1등 확률"]);
        assert_eq!(tables[0].rows[0][0].text, ["3.18"]);
        assert_eq!(tables[0].rows[0][1].text, ["15.38%"]);
        assert_eq!(tables[1].rows[0][0].text, ["데이터가 존재하지 않습니다."]);
        assert_eq!(tables[2].rows[0][0].skill_priority, ["Q", "W", "E"]);
        assert_eq!(tables[2].rows[0][0].skill_order, ["W", "Q"]);
    }

    #[test]
    fn malformed_table_does_not_hide_readable_sections() {
        let payload = include_str!("../fixtures/opgg-build-tables.rsc").replace("0:[", "0:[!");
        let (tables, missing) = build_tables(&payload, "arena");
        assert!(missing.iter().any(|name| name == "핵심 빌드"));
        assert_eq!(tables[0].title, "시작 아이템");
        assert_eq!(tables.len(), 2);
        let (tables, missing) = build_tables("0:[!", "arena");
        assert!(tables.is_empty());
        assert_eq!(missing, ARENA_TABLES);
    }
}
