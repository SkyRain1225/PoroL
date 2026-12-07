use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    hash::Hash,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use reqwest::{Client, StatusCode, redirect::Policy};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Number, Value};
use thiserror::Error;
use tokio::sync::{Mutex, OnceCell};

use crate::CacheEntry;

const BASE: &str = "https://lol.ps/aram-mayhem";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const TTL: Duration = Duration::from_secs(10 * 60);
const DETAIL_CAPACITY: usize = 16;
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_DECODED_VALUES: usize = 250_000;
// The largest saved 26.23 page expands to 95,932 bytes of strings and keys.
const MAX_DECODED_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

#[derive(Clone, Debug, Error)]
pub enum MayhemError {
    #[error("lol.ps Mayhem requests are unavailable")]
    Unavailable,
    #[error("the lol.ps Mayhem request timed out")]
    Timeout,
    #[error("could not read the lol.ps Mayhem response")]
    Transport,
    #[error("lol.ps Mayhem returned HTTP status {0}")]
    HttpStatus(u16),
    #[error("the lol.ps Mayhem response exceeds the size limit")]
    ResponseTooLarge,
    #[error("invalid lol.ps Mayhem response")]
    InvalidResponse,
}

type Result<T> = std::result::Result<T, MayhemError>;

#[derive(Clone, Serialize)]
pub struct MayhemList<T> {
    pub patch: Option<String>,
    pub entries: Vec<T>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct MayhemChampionInfo {
    #[serde(rename(deserialize = "id", serialize = "championId"))]
    pub champion_id: u32,
    pub name: String,
    #[serde(default = "lowest_tier", deserialize_with = "tier_number")]
    pub tier: u8,
    #[serde(default, deserialize_with = "optional_array")]
    pub roles: Vec<String>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MayhemRates {
    #[serde(default, deserialize_with = "percent_points")]
    pub win_rate: Option<f64>,
    #[serde(default, deserialize_with = "percent_points")]
    pub pick_rate: Option<f64>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MayhemRole {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default = "lowest_tier", deserialize_with = "tier_number")]
    pub tier: u8,
    #[serde(flatten)]
    pub rates: MayhemRates,
    pub perf: Option<f64>,
    pub fun: Option<f64>,
    pub games: Option<u32>,
    #[serde(default, deserialize_with = "optional_array")]
    pub spells: Vec<Vec<u32>>,
    #[serde(default, deserialize_with = "optional_array")]
    pub top_augments: Vec<u32>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MayhemChampionRow {
    #[serde(flatten)]
    pub champion: MayhemChampionInfo,
    #[serde(flatten)]
    pub rates: MayhemRates,
    pub role_tiers: Vec<MayhemRole>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MayhemAugmentInfo {
    #[serde(rename(deserialize = "id", serialize = "augmentId"))]
    pub augment_id: u32,
    pub name: String,
    pub rarity: Option<String>,
    pub description: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MayhemAugmentRow {
    #[serde(flatten)]
    pub augment: MayhemAugmentInfo,
    #[serde(default = "lowest_tier", deserialize_with = "tier_number")]
    pub tier: u8,
    #[serde(default, deserialize_with = "optional_array")]
    pub top_champions: Vec<u32>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MayhemRecommendation {
    #[serde(flatten)]
    pub augment: MayhemAugmentInfo,
    pub rank: u32,
    #[serde(default, deserialize_with = "optional_array")]
    pub items: Vec<u32>,
    #[serde(default, deserialize_with = "optional_array")]
    pub signature_items: Vec<u32>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct MayhemBuildStats {
    #[serde(default = "lowest_tier", deserialize_with = "tier_number")]
    pub tier: u8,
    #[serde(flatten)]
    pub rates: MayhemRates,
    pub share: Option<f64>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct MayhemBuild {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, deserialize_with = "optional_array")]
    pub items: Vec<u32>,
    #[serde(default, deserialize_with = "optional_array")]
    pub good: Vec<MayhemRecommendation>,
    #[serde(default, deserialize_with = "optional_array")]
    pub bad: Vec<MayhemRecommendation>,
    pub stats: Option<MayhemBuildStats>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct MayhemDetail {
    pub champion: MayhemChampionInfo,
    pub overall: Option<MayhemRates>,
    #[serde(default, deserialize_with = "optional_array")]
    pub spells: Vec<Vec<u32>>,
    #[serde(default, deserialize_with = "optional_array")]
    pub items: Vec<u32>,
    #[serde(default, deserialize_with = "optional_array")]
    pub good: Vec<MayhemRecommendation>,
    #[serde(default, deserialize_with = "optional_array")]
    pub bad: Vec<MayhemRecommendation>,
    #[serde(default, deserialize_with = "optional_array")]
    pub builds: Vec<MayhemBuild>,
}

#[derive(Clone, Serialize)]
pub struct MayhemChampionDetail {
    pub patch: Option<String>,
    #[serde(flatten)]
    pub detail: MayhemDetail,
}

fn lowest_tier() -> u8 {
    5
}

fn optional_array<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

fn tier_number<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<u8, D::Error> {
    Ok(match Value::deserialize(deserializer)?.as_str() {
        Some("S") => 1,
        Some("A") => 2,
        Some("B") => 3,
        Some("C") => 4,
        _ => lowest_tier(),
    })
}

fn percent_points<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<f64>, D::Error> {
    Ok(Option::<f64>::deserialize(deserializer)?.map(|rate| rate / 100.0))
}

fn decode_page(response: Value) -> Result<Value> {
    let flat = response["nodes"]
        .as_array()
        .filter(|_| response["type"] == "data")
        .and_then(|nodes| nodes.iter().rfind(|node| node["type"] == "data"))
        .and_then(|node| node["data"].as_array())
        .ok_or(MayhemError::InvalidResponse)?;
    let mut remaining = DecodeBudget {
        values: MAX_DECODED_VALUES,
        text_bytes: MAX_DECODED_TEXT_BYTES,
    };
    let page = decode(flat, 0, 0, &mut remaining)?;
    if !page.is_object() {
        return Err(MayhemError::InvalidResponse);
    }
    Ok(page)
}

struct DecodeBudget {
    values: usize,
    text_bytes: usize,
}

impl DecodeBudget {
    fn charge_text(&mut self, bytes: usize) -> Result<()> {
        self.text_bytes = self
            .text_bytes
            .checked_sub(bytes)
            .ok_or(MayhemError::InvalidResponse)?;
        Ok(())
    }
}

fn decode(flat: &[Value], index: i64, depth: usize, remaining: &mut DecodeBudget) -> Result<Value> {
    // Bound nesting (including cycles) and shared-reference expansion.
    if depth > MAX_DEPTH || remaining.values == 0 {
        return Err(MayhemError::InvalidResponse);
    }
    remaining.values -= 1;
    let value = match index {
        -5..=-1 => return Ok(Value::Null), // undefined, null, and non-finite numbers
        -6 => return Ok(Number::from_f64(-0.0).map_or(Value::Null, Value::Number)),
        _ => usize::try_from(index)
            .ok()
            .and_then(|index| flat.get(index)),
    }
    .ok_or(MayhemError::InvalidResponse)?;
    let follow = |reference: &Value, remaining: &mut DecodeBudget| {
        let index = reference.as_i64().ok_or(MayhemError::InvalidResponse)?;
        decode(flat, index, depth + 1, remaining)
    };
    match value {
        Value::Array(values) if values.first().is_some_and(Value::is_string) => Ok(Value::Null),
        Value::Array(values) => values
            .iter()
            .map(|reference| follow(reference, remaining))
            .collect::<Result<Vec<_>>>()
            .map(Value::Array),
        Value::Object(fields) => fields
            .iter()
            .map(|(key, reference)| {
                remaining.charge_text(key.len())?;
                Ok((key.clone(), follow(reference, remaining)?))
            })
            .collect::<Result<_>>()
            .map(Value::Object),
        Value::String(text) => {
            remaining.charge_text(text.len())?;
            Ok(Value::String(text.clone()))
        }
        _ => Ok(value.clone()),
    }
}

#[derive(Deserialize)]
struct RoleRecord {
    id: u32,
    #[serde(flatten)]
    role: MayhemRole,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChampionPage {
    champions: Vec<MayhemChampionInfo>,
    #[serde(default, deserialize_with = "optional_array")]
    role_tiers: Vec<RoleRecord>,
}

fn parse_list<T>(
    page: Value,
    entries: impl FnOnce(Value) -> Result<Vec<T>>,
) -> Result<MayhemList<T>> {
    let patch = page["patch"].as_str().map(str::to_owned);
    let entries = match page["hasData"].as_bool() {
        Some(true) => entries(page)?,
        Some(false) => Vec::new(),
        None => return Err(MayhemError::InvalidResponse),
    };
    Ok(MayhemList { patch, entries })
}

fn champion_list(page: Value) -> Result<MayhemList<MayhemChampionRow>> {
    parse_list(page, |page| {
        let page: ChampionPage =
            serde_json::from_value(page).map_err(|_| MayhemError::InvalidResponse)?;
        let mut by_champion: HashMap<u32, Vec<MayhemRole>> = HashMap::new();
        for record in page.role_tiers {
            by_champion.entry(record.id).or_default().push(record.role);
        }
        let mut entries: Vec<_> = page
            .champions
            .into_iter()
            .map(|champion| {
                let mut role_tiers = by_champion
                    .remove(&champion.champion_id)
                    .unwrap_or_default();
                role_tiers.sort_by(|a, b| {
                    b.rates
                        .pick_rate
                        .unwrap_or(f64::NEG_INFINITY)
                        .total_cmp(&a.rates.pick_rate.unwrap_or(f64::NEG_INFINITY))
                });
                let rates = role_tiers
                    .first()
                    .map(|role| role.rates.clone())
                    .unwrap_or_default();
                MayhemChampionRow {
                    champion,
                    rates,
                    role_tiers,
                }
            })
            .collect();
        entries.sort_by(|a, b| {
            a.champion.tier.cmp(&b.champion.tier).then_with(|| {
                b.rates
                    .win_rate
                    .unwrap_or(f64::NEG_INFINITY)
                    .total_cmp(&a.rates.win_rate.unwrap_or(f64::NEG_INFINITY))
            })
        });
        Ok(entries)
    })
}

fn augment_list(page: Value) -> Result<MayhemList<MayhemAugmentRow>> {
    #[derive(Deserialize)]
    struct AugmentPage {
        augments: Vec<MayhemAugmentRow>,
    }
    parse_list(page, |page| {
        let mut page: AugmentPage =
            serde_json::from_value(page).map_err(|_| MayhemError::InvalidResponse)?;
        // Stable sort preserves source order within the same tier.
        page.augments.sort_by_key(|augment| augment.tier);
        Ok(page.augments)
    })
}

fn champion_detail(mut page: Value, champion_id: u32) -> Result<Option<MayhemChampionDetail>> {
    if page["hasData"] == false || page.get("detail").is_some_and(Value::is_null) {
        return Ok(None);
    }
    let patch = page["patch"].as_str().map(str::to_owned);
    let detail: MayhemDetail =
        serde_json::from_value(page["detail"].take()).map_err(|_| MayhemError::InvalidResponse)?;
    if detail.champion.champion_id != champion_id {
        return Err(MayhemError::InvalidResponse);
    }
    Ok(Some(MayhemChampionDetail { patch, detail }))
}

type Pending<T> = OnceCell<Result<Arc<T>>>;

struct Cache<K, T> {
    entries: VecDeque<(K, CacheEntry<Arc<T>>)>,
    pending: HashMap<K, Weak<Pending<T>>>,
}

struct MayhemCache<K, T> {
    cache: Mutex<Cache<K, T>>,
    capacity: usize,
}

impl<K: Copy + Eq + Hash, T> MayhemCache<K, T> {
    fn new(capacity: usize) -> Self {
        Self {
            cache: Mutex::new(Cache {
                entries: VecDeque::new(),
                pending: HashMap::new(),
            }),
            capacity,
        }
    }

    async fn get(&self, key: K, fetch: impl Future<Output = Result<T>>) -> Result<Arc<T>> {
        let pending = {
            let mut cache = self.cache.lock().await;
            cache
                .entries
                .retain(|(_, entry)| entry.fetched_at.elapsed() < TTL);
            if let Some((_, entry)) = cache
                .entries
                .iter()
                .find(|(cached_key, _)| *cached_key == key)
            {
                return Ok(entry.value.clone());
            }
            if let Some(request) = cache.pending.get(&key).and_then(Weak::upgrade) {
                request
            } else {
                cache
                    .pending
                    .retain(|_, request| request.strong_count() != 0);
                let request = Arc::new(OnceCell::new());
                cache.pending.insert(key, Arc::downgrade(&request));
                request
            }
        };
        let result = pending
            .get_or_init(|| async { fetch.await.map(Arc::new) })
            .await;
        let mut cache = self.cache.lock().await;
        if cache
            .pending
            .get(&key)
            .is_some_and(|current| current.as_ptr() == Arc::as_ptr(&pending))
        {
            if let Ok(value) = result {
                if cache.entries.len() >= self.capacity {
                    cache.entries.pop_front();
                }
                cache.entries.push_back((
                    key,
                    CacheEntry {
                        fetched_at: Instant::now(),
                        value: value.clone(),
                    },
                ));
            }
            cache.pending.remove(&key);
        }
        result.clone()
    }
}

pub struct LolpsMayhem {
    client: Option<Client>,
    champions: MayhemCache<(), MayhemList<MayhemChampionRow>>,
    augments: MayhemCache<(), MayhemList<MayhemAugmentRow>>,
    details: MayhemCache<u32, Option<MayhemChampionDetail>>,
}

impl Default for LolpsMayhem {
    fn default() -> Self {
        Self {
            client: Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(Policy::none())
                .user_agent(USER_AGENT)
                .build()
                .ok(),
            champions: MayhemCache::new(1),
            augments: MayhemCache::new(1),
            details: MayhemCache::new(DETAIL_CAPACITY),
        }
    }
}

impl LolpsMayhem {
    pub async fn champions(&self) -> Result<MayhemList<MayhemChampionRow>> {
        let list = self
            .champions
            .get((), async { champion_list(self.page("").await?) })
            .await?;
        Ok((*list).clone())
    }

    pub async fn augments(&self) -> Result<MayhemList<MayhemAugmentRow>> {
        let list = self
            .augments
            .get((), async { augment_list(self.page("/augments").await?) })
            .await?;
        Ok((*list).clone())
    }

    pub async fn champion(&self, champion_id: u32) -> Result<Option<MayhemChampionDetail>> {
        let detail = self
            .details
            .get(champion_id, async {
                match self.page(&format!("/champion/{champion_id}")).await {
                    Ok(page) => champion_detail(page, champion_id),
                    Err(MayhemError::HttpStatus(404)) => Ok(None),
                    Err(error) => Err(error),
                }
            })
            .await?;
        Ok((*detail).clone())
    }

    async fn page(&self, path: &str) -> Result<Value> {
        let client = self.client.as_ref().ok_or(MayhemError::Unavailable)?;
        let mut response = client
            .get(format!("{BASE}{path}/__data.json"))
            .send()
            .await
            .map_err(transport_error)?;
        if response.status() != StatusCode::OK {
            return Err(MayhemError::HttpStatus(response.status().as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|size| size > MAX_RESPONSE_BYTES as u64)
        {
            return Err(MayhemError::ResponseTooLarge);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
                return Err(MayhemError::ResponseTooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        decode_page(serde_json::from_slice(&body).map_err(|_| MayhemError::InvalidResponse)?)
    }
}

fn transport_error(error: reqwest::Error) -> MayhemError {
    if error.is_timeout() {
        MayhemError::Timeout
    } else {
        MayhemError::Transport
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // Page-node excerpts from the 26.23 raw responses. Reference indices are
    // remapped after omitting unused fields and rows.
    const CHAMPIONS: &str = r#"{"type":"data","nodes":[null,{"type":"data","data":[{}]},{"type":"data","data":[
{"hasData":1,"patch":2,"champions":3,"roleTiers":63}, true, "26.23", [4,23,38,51], {"id":5,"name":6,"alias":7,"tier":8,"status":9,"roles":10,"spells":13,"topAugments":19},
22, "애쉬", "Ashe", "C", "ok", [11,12], "marksman", "support", [14,17], [15,16], 4, 6, [15,18],
32, [20,21,22], 2135, 2096, 2125, {"id":24,"name":25,"alias":26,"tier":27,"status":9,"roles":28,"spells":30,"topAugments":34},
81, "이즈리얼", "Ezreal", "B", [11,29], "mage", [31,32], [15,16], [15,33], 7, [35,36,37], 3048,
2136, 1134, {"id":39,"name":40,"alias":41,"tier":42,"status":9,"roles":43,"spells":44,"topAugments":47},
21, "미스 포츈", "MissFortune", "A", [11,29], [45,46], [15,16], [15,33], [48,49,50], 1113, 2054,
2103, {"id":52,"name":53,"alias":54,"tier":27,"status":9,"roles":55,"spells":56,"topAugments":59},
145, "카이사", "Kaisa", [11,29], [57,58], [15,16], [15,18], [60,61,62], 3075, 1029, 1325, [64,75,88,97,108,119,129,139],
{"id":5,"type":65,"tier":27,"perf":66,"fun":67,"winRate":68,"pickRate":69,"games":70,"spells":71,"topAugments":74},
"ad", 46.2, 52.7, 47.6, 7.39, 0, [72,73], [15,16], [15,18], [20,21,22], {"id":5,"type":76,"tier":8,"perf":77,"fun":78,"winRate":79,"pickRate":80,"games":70,"spells":81,"topAugments":84},
"ap", 16.2, 52, 41.7, 5.07, [82,83], [15,16], [15,18], [85,86,87], 2072, 2087, 2055, {"id":24,"type":65,"tier":42,"perf":89,"fun":90,"winRate":91,"pickRate":92,"games":70,"spells":93,"topAugments":96},
58.8, 100, 49.7, 10.65, [94,95], [15,16], [15,33], [35,36,37], {"id":24,"type":76,"tier":8,"perf":98,"fun":99,"winRate":100,"pickRate":101,"games":70,"spells":102,"topAugments":105},
19.5, 33.1, 45.2, 1.52, [103,104], [15,16], [15,18], [106,107,87], 3159, 3123, {"id":39,"type":76,"tier":109,"perf":110,"fun":111,"winRate":112,"pickRate":113,"games":70,"spells":114,"topAugments":117},
"S", 65.1, 52.2, 51.8, 7.53, [115,116], [15,16], [15,33], [48,50,118], 1151, {"id":39,"type":65,"tier":27,"perf":120,"fun":121,"winRate":122,"pickRate":123,"games":70,"spells":124,"topAugments":127},
40.8, 56.5, 47.5, 4.59, [125,126], [15,16], [15,33], [49,22,128], 3018, {"id":52,"type":76,"tier":27,"perf":130,"fun":131,"winRate":132,"pickRate":133,"games":70,"spells":134,"topAugments":137},
49.1, 65.4, 48.4, 6.96, [135,136], [15,16], [15,18], [60,62,138], 1150, {"id":52,"type":65,"tier":27,"perf":140,"fun":141,"winRate":66,"pickRate":142,"games":70,"spells":143,"topAugments":146},
36.1, 51.5, 5.16, [144,145], [15,16], [15,18], [147,148,149], 1054, 1051, 3058
]}]}"#;
    const AUGMENTS: &str = r#"{"type":"data","nodes":[null,{"type":"data","data":[{}]},{"type":"data","data":[
{"hasData":1,"patch":2,"augments":3}, true, "26.23", [4,19,31,42], {"id":5,"name":6,"nameId":7,"rarity":8,"tier":9,"status":10,"description":11,"roleFit":12,"topChampions":15},
1238, "전환: 프리즘", "ARAM_TransmutePrismatic", "gold", "A", "ok", "무작위 프리즘 증강을 획득합니다.", [13,14],
"assassin", "mage", [16,17,18], 114, 10, 799, {"id":20,"name":21,"nameId":22,"rarity":8,"tier":23,"status":10,"description":24,"roleFit":25,"topChampions":27},
1068, "되풀이", "ARAM_Recursion", "B", "스킬 가속이 증가합니다.", [14,26,13], "support", [28,29,30], 17,
26, 876, {"id":32,"name":33,"nameId":34,"rarity":35,"tier":23,"status":10,"description":36,"roleFit":37,"topChampions":38},
1048, "보석 건틀릿", "ARAM_JeweledGauntlet", "prismatic", "스킬에 치명타가 적용될 수 있습니다.\n치명타 확률을 얻습니다.",
[14,13], [39,40,41], 42, 901, 236, {"id":43,"name":44,"nameId":45,"rarity":8,"tier":46,"status":10,"description":47,"roleFit":48,"topChampions":51},
3078, "붐 앤 베이스", "TheBoomAndTheBass", "S", "스킬을 사용한 뒤 다음 기본 공격이 더 빨라지고 추가 마법 피해를 입히며 점차 사라지는 이동 속도를 얻습니다.",
[13,49,50], "fighter", "marksman", [16,52,53], 120, 904
]}]}"#;
    const DETAIL: &str = r#"{"type":"data","nodes":[null,{"type":"data","data":[{}]},{"type":"data","data":[
{"patch":1,"detail":2}, "26.23", {"champion":3,"spells":12,"items":18,"good":25,"bad":36,"builds":45,"overall":93},
{"id":4,"name":5,"alias":6,"tier":7,"status":8,"roles":9}, 22, "애쉬", "Ashe", "C", "ok", [10,11],
"marksman", "support", [13,16], [14,15], 4, 6, [14,17], 32, [19,20,21,22,23,24], 3032, 3085,
3153, 3031, 3036, 3006, [26], {"id":27,"rank":28,"name":29,"rarity":30,"description":31,"items":32,"signatureItems":33,"buildType":35},
2135, 1, "바늘꽂이", "prismatic", "지정한 스킬 지속시간 동안 기본 공격 시 대상에게 대못을 박습니다. 대못은 피해량을 축적하고 처형하며 만료 시 이동 속도를 부여합니다.",
[19,20,21,22,23,24], [34], 3091, "ad", [37], {"id":38,"rank":28,"name":39,"rarity":40,"description":41,"items":42,"signatureItems":43,"buildType":44},
1205, "적응형 능력치", "silver", "추가 공격력을 주문력으로 전환합니다. 주문력이 일정 비율 증가합니다.", [], [], null, [46,65],
{"type":35,"items":47,"good":48,"bad":52,"stats":59}, [19,20,21,22,23,24], [49], {"id":27,"rank":28,"name":29,"rarity":30,"description":31,"items":50,"signatureItems":51,"buildType":35},
[19,20,21,22,23,24], [34], [53], {"id":54,"rank":28,"name":55,"rarity":30,"description":56,"items":57,"signatureItems":58,"buildType":44},
2141, "궁극의 히드라", "히드라 아이템을 완성하면 티아맷을 획득합니다.\n퀘스트: 굶주린 히드라, 불경한 히드라, 거대한 히드라를 획득해야 합니다.\n보상: 궁극의 히드라를 획득합니다.",
[], [], {"tier":60,"winRate":61,"pickRate":62,"games":63,"share":64}, "B", 47.6, 7.39, 0,
0.59, {"type":66,"items":67,"good":74,"bad":82,"stats":89}, "ap", [68,69,70,71,72,73], 3118,
4005, 6696, 4628, 4646, 3158, [75], {"id":76,"rank":28,"name":77,"rarity":30,"description":78,"items":79,"signatureItems":81,"buildType":66},
2072, "주문 분산", "지정한 스킬 투사체가 적중하거나 최대 사거리에 도달하거나 재사용 시 두 개로 나뉩니다.", [68,69,70,71,80,73], 3089,
[], [83], {"id":84,"rank":28,"name":85,"rarity":30,"description":86,"items":87,"signatureItems":88,"buildType":44},
1134, "검을 뽑아라", "이제 근접 챔피언으로 간주됩니다. 공격력, 체력, 공격 속도, 생명력 흡수 효과, 이동 속도를 얻습니다. 각 능력치는 잃은 공격 사거리에 따라 추가로 증가합니다.",
[], [], {"tier":7,"winRate":90,"pickRate":91,"games":63,"share":92}, 41.7, 5.07, 0.41, {"winRate":94,"pickRate":95,"games":63},
45.2, 12.5
]}]}"#;

    fn fixture(raw: &str) -> Value {
        decode_page(serde_json::from_str(raw).unwrap()).unwrap()
    }

    fn with_empty_arrays(raw: &str, fields: &[&str], reference: Option<i64>) -> Value {
        let mut response: Value = serde_json::from_str(raw).unwrap();
        let flat = response["nodes"][2]["data"].as_array_mut().unwrap();
        let null = flat.len() as i64;
        flat.push(Value::Null);
        for object in flat.iter_mut().filter_map(Value::as_object_mut) {
            for field in fields {
                if let Some(value) = reference {
                    if let Some(entry) = object.get_mut(*field) {
                        *entry = json!(if value == 0 { null } else { value });
                    }
                } else {
                    object.remove(*field);
                }
            }
        }
        decode_page(response).unwrap()
    }

    #[test]
    fn optional_arrays_accept_missing_null_and_undefined() {
        for reference in [None, Some(0), Some(-1)] {
            let page = with_empty_arrays(CHAMPIONS, &["roles", "spells", "topAugments"], reference);
            let list = champion_list(page).unwrap();
            assert_eq!(list.entries.len(), 4);
            assert!(
                list.entries
                    .iter()
                    .all(|entry| entry.champion.roles.is_empty())
            );
            let roles: Vec<_> = list
                .entries
                .iter()
                .flat_map(|entry| &entry.role_tiers)
                .collect();
            assert_eq!(roles.len(), 8);
            assert!(
                roles
                    .iter()
                    .all(|role| role.spells.is_empty() && role.top_augments.is_empty())
            );
            let page = with_empty_arrays(CHAMPIONS, &["roleTiers"], reference);
            assert!(
                champion_list(page)
                    .unwrap()
                    .entries
                    .iter()
                    .all(|entry| entry.role_tiers.is_empty())
            );

            let page = with_empty_arrays(AUGMENTS, &["topChampions"], reference);
            let list = augment_list(page).unwrap();
            assert_eq!(list.entries.len(), 4);
            assert!(
                list.entries
                    .iter()
                    .all(|entry| entry.top_champions.is_empty())
            );

            let page = with_empty_arrays(DETAIL, &["items", "spells", "signatureItems"], reference);
            let detail = champion_detail(page, 22).unwrap().unwrap().detail;
            assert!(detail.items.is_empty() && detail.spells.is_empty());
            assert!(detail.builds[0].items.is_empty());
            assert!(detail.good[0].items.is_empty() && detail.good[0].signature_items.is_empty());
            let page = with_empty_arrays(DETAIL, &["good", "bad"], reference);
            let detail = champion_detail(page, 22).unwrap().unwrap().detail;
            assert!(detail.good.is_empty() && detail.bad.is_empty());
            assert!(detail.builds[0].good.is_empty() && detail.builds[0].bad.is_empty());
            let page = with_empty_arrays(DETAIL, &["builds"], reference);
            assert!(
                champion_detail(page, 22)
                    .unwrap()
                    .unwrap()
                    .detail
                    .builds
                    .is_empty()
            );

            assert!(
                champion_list(with_empty_arrays(CHAMPIONS, &["champions"], reference)).is_err()
            );
            assert!(augment_list(with_empty_arrays(AUGMENTS, &["augments"], reference)).is_err());
        }
        let mut page = fixture(DETAIL);
        page["detail"]["spells"] = json!([null]);
        assert!(matches!(
            champion_detail(page, 22),
            Err(MayhemError::InvalidResponse)
        ));
        let mut page = fixture(DETAIL);
        page["detail"]["champion"]["name"] = Value::Null;
        assert!(matches!(
            champion_detail(page, 22),
            Err(MayhemError::InvalidResponse)
        ));
    }

    #[test]
    fn decode_charges_each_shared_string_and_key_in_utf8_bytes() {
        // Two expanded "é" keys and two "한" values consume ten bytes.
        let flat = [json!([1, 1]), json!({"é": 2}), json!("한")];
        let mut budget = DecodeBudget {
            values: 5,
            text_bytes: 10,
        };
        assert_eq!(
            decode(&flat, 0, 0, &mut budget).unwrap(),
            json!([{"é":"한"},{"é":"한"}])
        );
        assert_eq!(budget.text_bytes, 0);
        for text_bytes in [6, 9] {
            let mut budget = DecodeBudget {
                values: 5,
                text_bytes,
            };
            assert!(matches!(
                decode(&flat, 0, 0, &mut budget),
                Err(MayhemError::InvalidResponse)
            ));
        }
    }

    #[test]
    fn page_rejects_string_expansion_beyond_the_byte_limit() {
        let response = json!({
            "type": "data",
            "nodes": [{"type": "data", "data": [
                {"values": 1}, [2, 2, 2], "x".repeat(MAX_DECODED_TEXT_BYTES / 2)
            ]}]
        });
        assert!(matches!(
            decode_page(response),
            Err(MayhemError::InvalidResponse)
        ));
    }

    #[tokio::test]
    async fn cache_keeps_the_pending_cell_until_its_result_is_published() {
        let cache = MayhemCache::new(1);
        let (send, recv) = tokio::sync::oneshot::channel();
        let mut request = std::pin::pin!(cache.get(1, async { Ok(recv.await.unwrap()) }));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(request.as_mut().poll(&mut context).is_pending());

        let state = cache.cache.lock().await;
        let pending = state.pending[&1].upgrade().unwrap();
        assert!(pending.get().is_none());
        send.send(42).unwrap();
        assert!(request.as_mut().poll(&mut context).is_pending());
        let published = pending.get().unwrap().as_ref().unwrap();
        assert!(Arc::ptr_eq(&pending, &state.pending[&1].upgrade().unwrap()));
        drop(state);

        let value = request.await.unwrap();
        assert!(Arc::ptr_eq(published, &value));
        assert!(cache.cache.lock().await.pending.is_empty());
        assert!(Arc::ptr_eq(
            &cache.get(1, async { Ok(99) }).await.unwrap(),
            &value
        ));
    }

    #[tokio::test]
    async fn cache_shares_failure_and_allows_a_retry() {
        let cache = MayhemCache::new(1);
        let (first, second) = tokio::join!(
            cache.get(1, async {
                tokio::task::yield_now().await;
                Err(MayhemError::Timeout)
            }),
            cache.get(1, async { Ok(99) }),
        );
        assert!(matches!(first, Err(MayhemError::Timeout)));
        assert!(matches!(second, Err(MayhemError::Timeout)));
        assert!(cache.cache.lock().await.pending.is_empty());
        assert_eq!(*cache.get(1, async { Ok(42) }).await.unwrap(), 42);
    }

    #[tokio::test]
    async fn cache_joins_concurrent_fetches_and_expires_or_evicts_old_entries() {
        let cache = MayhemCache::new(DETAIL_CAPACITY);
        let (first, second) = tokio::join!(
            cache.get(0, async {
                tokio::task::yield_now().await;
                Ok(1)
            }),
            cache.get(0, async { Ok(99) }),
        );
        assert!(Arc::ptr_eq(&first.unwrap(), &second.unwrap()));

        for key in 1..DETAIL_CAPACITY {
            cache.get(key, async { Ok(key) }).await.unwrap();
        }
        assert_eq!(*cache.get(0, async { Ok(99) }).await.unwrap(), 1);
        cache.get(DETAIL_CAPACITY, async { Ok(16) }).await.unwrap();
        assert_eq!(*cache.get(0, async { Ok(99) }).await.unwrap(), 99);
        {
            let mut state = cache.cache.lock().await;
            assert_eq!(state.entries.len(), DETAIL_CAPACITY);
            state.entries.back_mut().unwrap().1.fetched_at = Instant::now() - TTL;
        }
        assert_eq!(*cache.get(0, async { Ok(100) }).await.unwrap(), 100);
    }

    #[test]
    fn decodes_references_sentinels_and_tagged_values() {
        let page = decode_page(json!({
            "type": "data",
            "nodes": [{"type": "data", "data": [
                {"values": 1, "num": 2},
                [2, -1, -2, -3, -4, -5, -6, 3],
                42,
                ["Date", "2026-12-03"]
            ]}]
        }))
        .unwrap();
        assert_eq!(page["num"], 42);
        let values = page["values"].as_array().unwrap();
        assert_eq!(values[0], 42);
        assert!(values[1..6].iter().all(Value::is_null));
        assert!(values[6].as_f64().unwrap().is_sign_negative());
        assert!(values[7].is_null());
        for invalid in [json!({"bad": 0}), json!({"bad": 1}), json!({"bad": "1"})] {
            assert!(
                decode_page(json!({
                    "type": "data", "nodes": [{"type": "data", "data": [invalid]}]
                }))
                .is_err()
            );
        }
    }

    #[test]
    fn champion_rows_follow_the_champion_catalog_and_use_the_most_picked_role() {
        let list = champion_list(fixture(CHAMPIONS)).unwrap();
        assert_eq!(list.patch.as_deref(), Some("26.23"));
        assert_eq!(list.entries.len(), 4);
        assert!(list.entries.windows(2).all(|rows| {
            rows[0].champion.tier < rows[1].champion.tier
                || (rows[0].champion.tier == rows[1].champion.tier
                    && rows[0].rates.win_rate >= rows[1].rates.win_rate)
        }));
        let ashe = list
            .entries
            .iter()
            .find(|row| row.champion.champion_id == 22)
            .unwrap();
        assert_eq!(ashe.champion.name, "애쉬");
        assert_eq!(ashe.champion.tier, 4);
        assert_eq!(ashe.role_tiers.len(), 2);
        assert_eq!(ashe.role_tiers[0].kind, "ad");
        assert_eq!(ashe.rates.win_rate, Some(47.6 / 100.0));
        assert_eq!(ashe.rates.pick_rate, Some(7.39 / 100.0));
        assert_eq!(serde_json::to_value(ashe).unwrap()["championId"], 22);
    }

    #[test]
    fn augment_rows_preserve_source_order_in_each_tier_and_fall_back_to_tier_five() {
        let mut page = fixture(AUGMENTS);
        let rows = page["augments"].as_array_mut().unwrap();
        rows[1]["tier"] = json!("D");
        rows[2]["tier"] = json!("unknown");
        let list = augment_list(page).unwrap();
        assert_eq!(list.patch.as_deref(), Some("26.23"));
        let first = list
            .entries
            .iter()
            .find(|row| row.augment.augment_id == 1238)
            .unwrap();
        assert_eq!(first.tier, 2);
        assert_eq!(first.augment.rarity.as_deref(), Some("gold"));
        assert_eq!(first.top_champions, [114, 10, 799]);
        let tail = &list.entries[2..];
        assert!(tail.iter().all(|row| row.tier == 5));
        let original = fixture(AUGMENTS);
        for (row, source) in tail
            .iter()
            .zip(&original["augments"].as_array().unwrap()[1..3])
        {
            assert_eq!(json!(row.augment.augment_id), source["id"]);
        }
        let empty = fixture(
            r#"{"type":"data","nodes":[{"type":"data","data":[{"hasData":1,"patch":2},false,"26.23"]}]}"#,
        );
        assert!(champion_list(empty.clone()).unwrap().entries.is_empty());
        assert!(augment_list(empty).unwrap().entries.is_empty());
    }

    #[test]
    fn detail_decodes_nested_builds_and_normalizes_rates_but_keeps_share() {
        let detail = champion_detail(fixture(DETAIL), 22).unwrap().unwrap();
        assert_eq!(detail.patch.as_deref(), Some("26.23"));
        assert_eq!(detail.detail.champion.champion_id, 22);
        assert_eq!(detail.detail.overall.unwrap().win_rate, Some(45.2 / 100.0));
        assert_eq!(detail.detail.spells[0], [4, 6]);
        assert_eq!(detail.detail.items[0], 3032);
        assert_eq!(detail.detail.good[0].signature_items, [3091]);
        assert_eq!(detail.detail.bad[0].rank, 1);
        assert_eq!(detail.detail.builds.len(), 2);
        let ad = &detail.detail.builds[0];
        assert_eq!(ad.kind, "ad");
        assert_eq!(ad.good[0].augment.augment_id, 2135);
        let stats = ad.stats.as_ref().unwrap();
        assert_eq!(stats.tier, 3);
        assert_eq!(stats.rates.win_rate, Some(47.6 / 100.0));
        assert_eq!(stats.share, Some(0.59));
        assert!(champion_detail(fixture(DETAIL), 999).is_err());
        assert!(
            champion_detail(json!({"detail": null}), 22)
                .unwrap()
                .is_none()
        );
    }
}
