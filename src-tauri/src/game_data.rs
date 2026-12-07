use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use reqwest::{Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tokio::{fs, sync::OnceCell};

const DDRAGON: &str = "https://ddragon.leagueoflegends.com";
const MAX_VERSIONS_BYTES: usize = 512 * 1024;
const MAX_CATALOG_BYTES: usize = 4 * 1024 * 1024;
const FLAT_HEALTH_SHARD: (u32, &str) = (5011, "HealthScaling");
const SCALING_HEALTH_SHARD: (u32, &str) = (5001, "HealthPlus");

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GameData {
    items: HashMap<u32, GameAsset>,
    spells: HashMap<u32, GameAsset>,
    runes: HashMap<u32, GameAsset>,
    rune_trees: Vec<RuneTree>,
    champions: HashMap<u32, ChampionName>,
}

#[derive(Clone, Deserialize, Serialize)]
struct RuneTree {
    id: u32,
    slots: Vec<Vec<u32>>,
}

#[derive(Clone, Deserialize, Serialize)]
struct ChampionName {
    name: String,
}

#[derive(Clone, Deserialize, Serialize)]
struct GameAsset {
    name: String,
    icon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gold: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cooldown: Option<String>,
}

#[derive(Default)]
pub(crate) struct GameDataCache(OnceCell<GameData>);

#[tauri::command]
pub(crate) async fn game_data(
    app: AppHandle,
    cache: State<'_, GameDataCache>,
) -> Result<GameData, String> {
    cache
        .0
        .get_or_try_init(|| async {
            let root = app
                .path()
                .app_cache_dir()
                .ok()
                .map(|root| root.join("game-data"));
            load(root.as_deref())
                .await
                .ok_or_else(|| "game-data-unavailable".to_string())
        })
        .await
        .cloned()
}

async fn load(root: Option<&Path>) -> Option<GameData> {
    if let Some(data) = refresh(root).await {
        return Some(data);
    }
    load_saved(root?).await
}

async fn refresh(root: Option<&Path>) -> Option<GameData> {
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(Policy::none())
        .build()
        .ok()?;
    let versions = fetch(&client, "api/versions.json", MAX_VERSIONS_BYTES).await?;
    let version = serde_json::from_slice::<Vec<String>>(&versions)
        .ok()?
        .into_iter()
        .next()?;
    version_key(&version)?;
    if let Some(root) = root
        && let Some(data) = read_saved(root, &version).await
        && has_catalog_descriptions(&data)
    {
        return Some(data);
    }

    let base = format!("cdn/{version}/data/ko_KR");
    let items = format!("{base}/item.json");
    let spells = format!("{base}/summoner.json");
    let runes = format!("{base}/runesReforged.json");
    let champions = format!("{base}/champion.json");
    let (items, spells, runes, champions) = tokio::join!(
        fetch(&client, &items, MAX_CATALOG_BYTES),
        fetch(&client, &spells, MAX_CATALOG_BYTES),
        fetch(&client, &runes, MAX_CATALOG_BYTES),
        fetch(&client, &champions, MAX_CATALOG_BYTES),
    );
    let data = parse_catalog(&version, &items?, &spells?, &runes?, &champions?)?;
    if let Some(root) = root
        && let Ok(bytes) = serde_json::to_vec(&data)
        && bytes.len() <= MAX_CATALOG_BYTES
    {
        let _ = write_saved(root, &version, &bytes).await;
    }
    Some(data)
}

async fn fetch(client: &Client, path: &str, limit: usize) -> Option<Vec<u8>> {
    let mut response = client.get(format!("{DDRAGON}/{path}")).send().await.ok()?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|length| length > limit as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > limit - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

fn version_key(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split('.');
    let key = (
        numeric_id(parts.next()?)?,
        numeric_id(parts.next()?)?,
        numeric_id(parts.next()?)?,
    );
    parts.next().is_none().then_some(key)
}

fn numeric_id(value: &str) -> Option<u32> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn safe_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn safe_filename(filename: &str) -> bool {
    filename.strip_suffix(".png").is_some_and(safe_segment)
}

fn safe_rune_path(path: &str) -> bool {
    let mut parts = path.rsplit('/');
    parts.next().is_some_and(safe_filename) && parts.all(safe_segment)
}

fn asset_prefix(version: &str, category: &str) -> String {
    format!("{DDRAGON}/cdn/{version}/img/{category}/")
}

const RUNE_PREFIX: &str = "https://ddragon.leagueoflegends.com/cdn/img/";

#[derive(Deserialize)]
struct AssetList<T> {
    data: HashMap<String, T>,
}

#[derive(Deserialize)]
struct ItemGold {
    total: u32,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    description: String,
    gold: Option<ItemGold>,
    name: String,
    image: Image,
}

#[derive(Deserialize)]
struct Image {
    full: String,
}

#[derive(Deserialize)]
struct Spell {
    key: String,
    name: String,
    image: Image,
    #[serde(default)]
    description: String,
    #[serde(rename = "cooldownBurn")]
    cooldown: Option<String>,
}

#[derive(Deserialize)]
struct Champion {
    key: String,
    name: String,
}

#[derive(Deserialize)]
struct RuneStyle {
    id: u32,
    name: String,
    icon: String,
    slots: Vec<RuneSlot>,
}

#[derive(Deserialize)]
struct RuneSlot {
    runes: Vec<Rune>,
}

#[derive(Deserialize)]
struct Rune {
    id: u32,
    name: String,
    icon: String,
    #[serde(rename = "longDesc", default)]
    long_desc: String,
}

fn has_catalog_descriptions(data: &GameData) -> bool {
    // An empty description is current. An absent field identifies an older cache.
    data.items.values().all(|item| item.description.is_some())
        && data
            .spells
            .values()
            .all(|spell| spell.description.is_some())
        && data
            .rune_trees
            .iter()
            .flat_map(|tree| tree.slots.iter().flatten())
            .all(|id| {
                data.runes
                    .get(id)
                    .is_some_and(|rune| rune.description.is_some())
            })
}

fn rune_description(mut html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    while let Some((leading, rest)) = html.split_once('<') {
        text.push_str(leading);
        if let Some(comment) = rest.strip_prefix("!--")
            && let Some((_, after)) = comment.split_once("-->")
        {
            html = after;
            continue;
        }

        let tag_start = rest.strip_prefix('/').unwrap_or(rest);
        if !tag_start
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        {
            text.push('<');
            html = rest;
            continue;
        }

        let mut quote = None;
        let Some(end) = rest.char_indices().find_map(|(index, ch)| {
            match (quote, ch) {
                (Some(delimiter), ch) if ch == delimiter => quote = None,
                (None, '\'' | '"') => quote = Some(ch),
                (None, '>') => return Some(index),
                _ => {}
            }
            None
        }) else {
            text.push('<');
            html = rest;
            break;
        };
        let tag = rest[..end]
            .trim_start_matches('/')
            .split(|ch: char| ch.is_ascii_whitespace() || ch == '/')
            .next()
            .unwrap_or_default();
        if tag.eq_ignore_ascii_case("br") {
            text.push('\n');
        }
        html = &rest[end + 1..];
    }
    text.push_str(html);
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

fn asset(name: String, prefix: &str, path: &str, valid: fn(&str) -> bool) -> Option<GameAsset> {
    valid(path).then(|| GameAsset {
        name,
        icon: format!("{prefix}{path}"),
        description: None,
        gold: None,
        cooldown: None,
    })
}

fn parse_catalog(
    version: &str,
    items: &[u8],
    spells: &[u8],
    runes: &[u8],
    champions: &[u8],
) -> Option<GameData> {
    let items = serde_json::from_slice::<AssetList<Item>>(items).ok()?.data;
    let spells = serde_json::from_slice::<AssetList<Spell>>(spells)
        .ok()?
        .data;
    let styles = serde_json::from_slice::<Vec<RuneStyle>>(runes).ok()?;
    let champions = serde_json::from_slice::<AssetList<Champion>>(champions)
        .ok()?
        .data;
    if items.is_empty() || spells.is_empty() || styles.is_empty() || champions.is_empty() {
        return None;
    }
    let champions = champions
        .into_values()
        .map(|champion| {
            Some((
                numeric_id(&champion.key)?,
                ChampionName {
                    name: champion.name,
                },
            ))
        })
        .collect::<Option<_>>()?;
    let item_prefix = asset_prefix(version, "item");
    let spell_prefix = asset_prefix(version, "spell");
    let items = items
        .into_iter()
        .map(|(key, item)| {
            let mut entry = asset(item.name, &item_prefix, &item.image.full, safe_filename)?;
            entry.description = Some(item.description);
            entry.gold = item.gold.map(|gold| gold.total);
            Some((numeric_id(&key)?, entry))
        })
        .collect::<Option<_>>()?;
    let spells = spells
        .into_values()
        .map(|spell| {
            let mut entry = asset(spell.name, &spell_prefix, &spell.image.full, safe_filename)?;
            entry.description = Some(spell.description);
            entry.cooldown = spell.cooldown;
            Some((numeric_id(&spell.key)?, entry))
        })
        .collect::<Option<_>>()?;
    let mut runes = HashMap::new();
    let mut rune_trees = Vec::with_capacity(styles.len());
    for style in styles {
        runes.insert(
            style.id,
            asset(style.name, RUNE_PREFIX, &style.icon, safe_rune_path)?,
        );
        let mut slots = Vec::with_capacity(style.slots.len());
        for slot in style.slots {
            let mut ids = Vec::with_capacity(slot.runes.len());
            for rune in slot.runes {
                ids.push(rune.id);
                let mut rune_asset = asset(rune.name, RUNE_PREFIX, &rune.icon, safe_rune_path)?;
                rune_asset.description = Some(rune_description(&rune.long_desc));
                runes.insert(rune.id, rune_asset);
            }
            slots.push(ids);
        }
        rune_trees.push(RuneTree {
            id: style.id,
            slots,
        });
    }
    for (id, name, suffix) in [
        (5008, "적응형 능력치", "AdaptiveForce"),
        (5005, "공격 속도", "AttackSpeed"),
        (5007, "스킬 가속", "CDRScaling"),
        (5010, "이동 속도", "MovementSpeed"),
        (
            SCALING_HEALTH_SHARD.0,
            "체력(레벨 비례)",
            SCALING_HEALTH_SHARD.1,
        ),
        (FLAT_HEALTH_SHARD.0, "체력", FLAT_HEALTH_SHARD.1),
        (5013, "강인함 및 둔화 저항", "Tenacity"),
    ] {
        runes.insert(
            id,
            GameAsset {
                name: name.to_owned(),
                icon: shard_icon(suffix),
                description: None,
                gold: None,
                cooldown: None,
            },
        );
    }
    Some(GameData {
        items,
        spells,
        runes,
        rune_trees,
        champions,
    })
}

fn shard_icon(suffix: &str) -> String {
    format!("{RUNE_PREFIX}perk-images/StatMods/StatMods{suffix}Icon.png")
}

fn valid_assets(assets: &HashMap<u32, GameAsset>, prefix: &str, valid: fn(&str) -> bool) -> bool {
    !assets.is_empty()
        && assets
            .values()
            .all(|asset| asset.icon.strip_prefix(prefix).is_some_and(valid))
}

async fn read_saved(root: &Path, version: &str) -> Option<GameData> {
    let path = root.join(format!("{version}.json"));
    let mut data: GameData = tokio::task::spawn_blocking(move || {
        let mut bytes = Vec::new();
        File::open(path)
            .ok()?
            .take(MAX_CATALOG_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > MAX_CATALOG_BYTES {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    })
    .await
    .ok()??;
    for (id, suffix) in [SCALING_HEALTH_SHARD, FLAT_HEALTH_SHARD] {
        if let Some(shard) = data.runes.get_mut(&id) {
            shard.icon = shard_icon(suffix);
        }
    }
    (valid_assets(&data.items, &asset_prefix(version, "item"), safe_filename)
        && valid_assets(&data.spells, &asset_prefix(version, "spell"), safe_filename)
        && valid_assets(&data.runes, RUNE_PREFIX, safe_rune_path)
        && !data.rune_trees.is_empty()
        && !data.champions.is_empty()
        && data.rune_trees.iter().all(|tree| {
            data.runes.contains_key(&tree.id)
                && tree
                    .slots
                    .iter()
                    .flatten()
                    .all(|id| data.runes.contains_key(id))
        }))
    .then_some(data)
}

async fn load_saved(root: &Path) -> Option<GameData> {
    let mut directory = fs::read_dir(root).await.ok()?;
    let mut versions = Vec::new();
    while let Some(entry) = directory.next_entry().await.ok()? {
        let name = entry.file_name();
        if let Some(version) = name.to_str().and_then(|name| name.strip_suffix(".json"))
            && let Some(key) = version_key(version)
        {
            versions.push((key, version.to_owned()));
        }
    }
    versions.sort_unstable();
    for (_, version) in versions.into_iter().rev() {
        if let Some(data) = read_saved(root, &version).await {
            return Some(data);
        }
    }
    None
}

async fn write_saved(root: &Path, version: &str, bytes: &[u8]) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    fs::create_dir_all(root).await?;
    let path = root.join(format!("{version}.json"));
    let temp = root.join(format!(
        "{version}.{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let result = async {
        fs::write(&temp, bytes).await?;
        fs::rename(&temp, path).await
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(temp).await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_catalog() -> GameData {
        let items = br#"{"data":{"1055":{"name":"Blade","gold":{"total":450},"description":"<stats>Health 80</stats>","image":{"full":"1055.png"}}}}"#;
        let spells = br#"{"data":{
            "SummonerFlash":{"key":"4","name":"Flash","description":"Teleport a <b>short distance</b>.","cooldownBurn":"300","image":{"full":"SummonerFlash.png"}},
            "SummonerHeal":{"key":"7","name":"Heal","description":"Restore health.","image":{"full":"SummonerHeal.png"}},
            "SummonerSmite":{"key":"11","name":"Smite","image":{"full":"SummonerSmite.png"}}
        }}"#;
        let runes = br#"[{"id":8000,"name":"Precision","icon":"perk-images/Styles/7201_Precision.png","slots":[{"runes":[{"id":8010,"name":"Conqueror","icon":"perk-images/Styles/Precision/Conqueror/Conqueror.png","shortDesc":"Short","longDesc":"<b>Gain stacks</b> &amp; strength.<BR />Keep fighting."}]}]}]"#;
        let champions = br#"{"data":{"Yasuo":{"key":"157","name":"Yasuo"}}}"#;
        parse_catalog("16.23.1", items, spells, runes, champions).unwrap()
    }

    #[test]
    fn retains_item_price_and_raw_description_and_detects_old_cache() {
        let data = sample_catalog();
        let item = &data.items[&1055];
        assert_eq!(item.gold, Some(450));
        assert_eq!(
            item.description.as_deref(),
            Some("<stats>Health 80</stats>")
        );

        let mut json = serde_json::to_value(data).unwrap();
        let item = json["items"]["1055"].as_object_mut().unwrap();
        item.remove("gold");
        item.remove("description");
        let legacy: GameData = serde_json::from_value(json).unwrap();
        assert!(!has_catalog_descriptions(&legacy));
    }

    #[test]
    fn retains_spell_cooldown_and_raw_description_and_detects_old_cache() {
        let data = sample_catalog();
        assert!(has_catalog_descriptions(&data));
        let mut json = serde_json::to_value(data).unwrap();
        assert_eq!(
            json["spells"]["4"]["description"],
            "Teleport a <b>short distance</b>."
        );
        assert_eq!(json["spells"]["4"]["cooldown"], "300");
        assert!(json["spells"]["7"].get("cooldown").is_none());
        assert_eq!(json["spells"]["11"]["description"], "");
        assert!(json["items"]["1055"].get("cooldown").is_none());
        assert!(json["runes"]["8010"].get("cooldown").is_none());

        let spell = json["spells"]["4"].as_object_mut().unwrap();
        spell.remove("description");
        spell.remove("cooldown");
        let legacy: GameData = serde_json::from_value(json).unwrap();
        assert!(legacy.spells[&4].cooldown.is_none());
        assert!(!has_catalog_descriptions(&legacy));
    }

    #[test]
    fn reduces_catalog_to_numeric_ids_and_absolute_icons() {
        let data = sample_catalog();
        assert!(has_catalog_descriptions(&data));
        let mut json = serde_json::to_value(data).unwrap();
        assert_eq!(
            json["items"]["1055"]["icon"],
            format!("{DDRAGON}/cdn/16.23.1/img/item/1055.png")
        );
        assert_eq!(json["spells"]["4"]["name"], "Flash");
        assert_eq!(json["runes"]["8000"]["name"], "Precision");
        assert_eq!(json["runes"]["8010"]["name"], "Conqueror");
        assert_eq!(
            json["runeTrees"],
            serde_json::json!([{"id": 8000, "slots": [[8010]]}])
        );
        assert_eq!(json["champions"]["157"]["name"], "Yasuo");
        assert_eq!(
            json["runes"]["5001"]["icon"],
            format!("{RUNE_PREFIX}perk-images/StatMods/StatModsHealthPlusIcon.png")
        );
        assert_eq!(
            json["runes"]["5011"]["icon"],
            format!("{RUNE_PREFIX}perk-images/StatMods/StatModsHealthScalingIcon.png")
        );
        assert_eq!(json["runes"].as_object().unwrap().len(), 9);
        assert_eq!(
            json["runes"]["8010"]["description"],
            "Gain stacks & strength.\nKeep fighting."
        );

        json["runes"]["8010"]
            .as_object_mut()
            .unwrap()
            .remove("description");
        let legacy: GameData = serde_json::from_value(json).unwrap();
        assert!(legacy.runes[&8010].description.is_none());
        assert!(!has_catalog_descriptions(&legacy));
    }

    #[test]
    fn rejects_unsafe_version_filename_and_rune_paths() {
        assert_eq!(version_key("16.23.1"), Some((16, 23, 1)));
        assert!(version_key("../16.23.1").is_none());
        assert!(!safe_filename("../1055.png"));
        for path in [
            "../x.png",
            "/x.png",
            "x//y.png",
            "x\\y.png",
            "%2e%2e/y.png",
            "x.png?q=1",
        ] {
            assert!(!safe_rune_path(path));
        }
    }
}
