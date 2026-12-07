use std::{
    collections::HashMap,
    future::Future,
    hash::Hash,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use reqwest::{Client, RequestBuilder, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use thiserror::Error;
use tokio::sync::{Mutex, OnceCell};

use crate::CacheEntry;

const API: &str = "https://data.v2.iesdev.com/api/v1/query_objects/prod/lol";
const ASSETS: &str = "https://utils.iesdev.com/static/json/lol/arena";
const AUGMENT_ICONS: &str = "https://blitz-cdn.blitz.gg/blitz/lol/arena/augments";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const TTL: Duration = Duration::from_secs(60 * 60);
const DETAIL_CAPACITY: usize = 16;
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Error)]
pub enum ArenaError {
    #[error("Blitz arena requests are unavailable")]
    Unavailable,
    #[error("the Blitz arena request timed out")]
    Timeout,
    #[error("could not read the Blitz arena response")]
    Transport,
    #[error("Blitz returned HTTP status {0}")]
    HttpStatus(u16),
    #[error("the Blitz arena response exceeds the size limit")]
    ResponseTooLarge,
    #[error("invalid Blitz arena response")]
    InvalidResponse,
}

type Result<T> = std::result::Result<T, ArenaError>;

#[derive(Clone, Serialize)]
pub struct ArenaList<T> {
    pub patch: Option<String>,
    pub entries: Vec<T>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct ArenaStats {
    pub tier: u8,
    pub avg_placement: f64,
    pub pick_rate: f64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct ChampionStats {
    #[serde(flatten)]
    pub stats: ArenaStats,
    #[serde(rename(deserialize = "top_1_percent"))]
    pub top_one_rate: f64,
    pub ban_rate: f64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaChampionRow {
    pub champion_id: u32,
    #[serde(flatten)]
    pub stats: ChampionStats,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaAugment {
    pub augment_id: u32,
    #[serde(flatten)]
    pub stats: ArenaStats,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub description: Option<String>,
    pub rarity: Option<u8>,
}

#[derive(Clone, Serialize)]
pub struct ArenaOption {
    pub id: u32,
    #[serde(flatten)]
    pub stats: ArenaStats,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaChampionDetail {
    pub champion_id: u32,
    pub patch: String,
    #[serde(flatten)]
    pub stats: ChampionStats,
    pub augments: Vec<ArenaAugment>,
    pub items: Vec<ArenaOption>,
    pub skill_order: Vec<char>,
    pub teammates: Vec<ArenaOption>,
}

#[derive(Deserialize)]
struct Response<T> {
    data: Vec<T>,
}

#[derive(Deserialize)]
struct ChampionRecord {
    champion_id: String,
    patch: String,
    stats: ChampionStats,
}

#[derive(Deserialize)]
struct AugmentRecord {
    augment_id: String,
    patch: String,
    stats: ArenaStats,
}

#[derive(Deserialize)]
struct DetailRecord {
    champion_id: String,
    patch: String,
    data: DetailData,
}

#[derive(Deserialize)]
struct DetailData {
    #[serde(flatten)]
    stats: ChampionStats,
    #[serde(default)]
    augments: HashMap<u32, ArenaStats>,
    #[serde(default)]
    items: HashMap<u32, ItemStats>,
    #[serde(default)]
    skill_orders: Vec<SkillOrder>,
    #[serde(default)]
    teammates: HashMap<u32, ArenaStats>,
}

#[derive(Deserialize)]
struct ItemStats {
    #[serde(flatten)]
    stats: ArenaStats,
    tier_filtered: Option<u8>,
}

#[derive(Deserialize)]
struct SkillOrder {
    skill_order: Vec<usize>,
    skill_order_rank: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AugmentMetadata {
    name: String,
    display_name: String,
    icon_large: String,
    tooltip: Option<String>,
    description: Option<String>,
    rarity: u8,
}

type AugmentCatalog = HashMap<u32, AugmentMetadata>;

impl ArenaAugment {
    fn new(augment_id: u32, stats: ArenaStats) -> Self {
        Self {
            augment_id,
            stats,
            name: None,
            icon: None,
            description: None,
            rarity: None,
        }
    }
}

fn apply_augment_catalog(augments: &mut [ArenaAugment], catalog: &AugmentCatalog) {
    for augment in augments {
        if let Some(entry) = catalog.get(&augment.augment_id) {
            augment.name = Some(entry.display_name.clone());
            augment.icon = entry.icon_url();
            augment.description = entry
                .tooltip
                .as_ref()
                .filter(|text| !text.trim().is_empty())
                .or(entry.description.as_ref())
                .cloned();
            augment.rarity = Some(entry.rarity);
        }
    }
}

impl AugmentMetadata {
    fn icon_url(&self) -> Option<String> {
        if self.icon_large.starts_with("https://") {
            return Some(self.icon_large.clone());
        }
        // Blitz's CDN preserves the icon filename (including aliases) and serves WebP.
        let filename = self.icon_large.rsplit('/').next()?;
        let stem = filename.rsplit_once('.').map_or(filename, |(stem, _)| stem);
        let safe = |value: &str| {
            !value.is_empty()
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        };
        if safe(stem) {
            Some(format!("{AUGMENT_ICONS}/{stem}.webp"))
        } else if safe(&self.name) {
            Some(format!(
                "{AUGMENT_ICONS}/{}_large.webp",
                self.name.to_ascii_lowercase()
            ))
        } else {
            None
        }
    }
}

fn valid_patch(patch: &str) -> bool {
    patch.split_once('.').is_some_and(|(major, minor)| {
        [major, minor]
            .into_iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    })
}

fn parse_id(id: &str) -> Result<u32> {
    id.parse().map_err(|_| ArenaError::InvalidResponse)
}

fn compare_stats(left: &ArenaStats, right: &ArenaStats) -> std::cmp::Ordering {
    left.tier
        .cmp(&right.tier)
        .then_with(|| left.avg_placement.total_cmp(&right.avg_placement))
}

fn champion_list(records: Response<ChampionRecord>) -> Result<ArenaList<ArenaChampionRow>> {
    let patch = records.data.first().map(|record| record.patch.clone());
    let mut entries = records
        .data
        .into_iter()
        .map(|row| {
            Ok(ArenaChampionRow {
                champion_id: parse_id(&row.champion_id)?,
                stats: row.stats,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    entries.sort_by(|a, b| {
        compare_stats(&a.stats.stats, &b.stats.stats).then(a.champion_id.cmp(&b.champion_id))
    });
    Ok(ArenaList { patch, entries })
}

fn augment_list(records: Response<AugmentRecord>) -> Result<ArenaList<ArenaAugment>> {
    let patch = records.data.first().map(|record| record.patch.clone());
    let mut entries = records
        .data
        .into_iter()
        .map(|row| Ok(ArenaAugment::new(parse_id(&row.augment_id)?, row.stats)))
        .collect::<Result<Vec<_>>>()?;
    entries.sort_by(|a, b| compare_stats(&a.stats, &b.stats).then(a.augment_id.cmp(&b.augment_id)));
    Ok(ArenaList { patch, entries })
}

impl DetailRecord {
    fn into_detail(self, champion_id: u32) -> ArenaChampionDetail {
        let DetailData {
            stats,
            augments,
            items,
            teammates,
            skill_orders,
        } = self.data;
        let mut augments: Vec<_> = augments
            .into_iter()
            .map(|(id, stats)| ArenaAugment::new(id, stats))
            .collect();
        augments.sort_by(|a, b| {
            compare_stats(&a.stats, &b.stats).then(a.augment_id.cmp(&b.augment_id))
        });
        let mut items: Vec<_> = items
            .into_iter()
            .map(|(id, item)| {
                let mut stats = item.stats;
                stats.tier = item.tier_filtered.unwrap_or(stats.tier);
                ArenaOption { id, stats }
            })
            .collect();
        items.sort_by(|a, b| compare_stats(&a.stats, &b.stats).then(a.id.cmp(&b.id)));
        let mut teammates: Vec<_> = teammates
            .into_iter()
            .map(|(id, stats)| ArenaOption { id, stats })
            .collect();
        teammates.sort_by(|a, b| compare_stats(&a.stats, &b.stats).then(a.id.cmp(&b.id)));
        let skill_order = skill_orders
            .into_iter()
            .filter_map(|order| {
                let skills = order
                    .skill_order
                    .into_iter()
                    .map(|slot| ['Q', 'W', 'E', 'R'].get(slot.checked_sub(1)?).copied())
                    .collect::<Option<Vec<_>>>()?;
                (!skills.is_empty()).then_some((order.skill_order_rank, skills))
            })
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, skills)| skills)
            .unwrap_or_default();
        ArenaChampionDetail {
            champion_id,
            patch: self.patch,
            stats,
            augments,
            items,
            skill_order,
            teammates,
        }
    }
}

type Pending<T> = OnceCell<Result<Arc<T>>>;

struct Cache<K, T> {
    entries: HashMap<K, CacheEntry<Arc<T>>>,
    pending: HashMap<K, Weak<Pending<T>>>,
}

impl<K, T> Default for Cache<K, T> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            pending: HashMap::new(),
        }
    }
}

struct ArenaCache<K, T> {
    cache: Mutex<Cache<K, T>>,
    capacity: usize,
}

impl<K: Clone + Eq + Hash, T> ArenaCache<K, T> {
    fn new(capacity: usize) -> Self {
        Self {
            cache: Mutex::default(),
            capacity,
        }
    }

    async fn get<F: Future<Output = Result<T>>>(
        &self,
        key: K,
        fetch: impl FnOnce() -> F,
    ) -> Result<Arc<T>> {
        let pending = {
            let mut cache = self.cache.lock().await;
            cache
                .entries
                .retain(|_, entry| entry.fetched_at.elapsed() < TTL);
            if let Some(entry) = cache.entries.get(&key) {
                return Ok(entry.value.clone());
            }
            if let Some(request) = cache.pending.get(&key).and_then(Weak::upgrade) {
                request
            } else {
                cache
                    .pending
                    .retain(|_, request| request.strong_count() != 0);
                let request = Arc::new(OnceCell::new());
                cache.pending.insert(key.clone(), Arc::downgrade(&request));
                request
            }
        };

        pending
            .get_or_init(|| async {
                let value = Arc::new(fetch().await?);
                let mut cache = self.cache.lock().await;
                if cache.entries.len() >= self.capacity
                    && let Some(oldest) = cache
                        .entries
                        .iter()
                        .min_by_key(|(_, entry)| entry.fetched_at)
                        .map(|(key, _)| key.clone())
                {
                    cache.entries.remove(&oldest);
                }
                cache.entries.insert(
                    key,
                    CacheEntry {
                        fetched_at: Instant::now(),
                        value: value.clone(),
                    },
                );
                Ok(value)
            })
            .await
            .clone()
    }
}

pub struct BlitzArena {
    client: Option<Client>,
    champions: ArenaCache<(), ArenaList<ArenaChampionRow>>,
    augments: ArenaCache<(), ArenaList<ArenaAugment>>,
    catalog: ArenaCache<String, AugmentCatalog>,
    details: ArenaCache<u32, Option<ArenaChampionDetail>>,
}

impl Default for BlitzArena {
    fn default() -> Self {
        Self {
            client: Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(Policy::none())
                .user_agent(USER_AGENT)
                .build()
                .ok(),
            champions: ArenaCache::new(1),
            augments: ArenaCache::new(1),
            catalog: ArenaCache::new(2),
            details: ArenaCache::new(DETAIL_CAPACITY),
        }
    }
}

impl BlitzArena {
    fn client(&self) -> Result<&Client> {
        self.client.as_ref().ok_or(ArenaError::Unavailable)
    }

    async fn catalog(&self, patch: &str) -> Result<Arc<AugmentCatalog>> {
        if !valid_patch(patch) {
            return Err(ArenaError::InvalidResponse);
        }
        self.catalog
            .get(patch.to_owned(), || async {
                read_response(
                    self.client()?
                        .get(format!("{ASSETS}/{patch}/augments_ko_kr")),
                )
                .await
            })
            .await
    }

    // Enrich a copy after reading the stats cache so failed metadata can be retried.
    async fn enrich_augments(&self, patch: &str, augments: &mut [ArenaAugment]) -> Result<()> {
        if !augments.is_empty() {
            let catalog = self.catalog(patch).await?;
            apply_augment_catalog(augments, &catalog);
        }
        Ok(())
    }

    pub async fn champions(&self) -> Result<ArenaList<ArenaChampionRow>> {
        let list = self
            .champions
            .get((), || async {
                champion_list(
                    read_response(self.client()?.get(format!("{API}/arena_champions"))).await?,
                )
            })
            .await?;
        Ok((*list).clone())
    }

    pub async fn augments(&self) -> Result<ArenaList<ArenaAugment>> {
        let list = self
            .augments
            .get((), || async {
                augment_list(
                    read_response(self.client()?.get(format!("{API}/arena_augments"))).await?,
                )
            })
            .await?;
        let mut list = (*list).clone();
        if let Some(patch) = list.patch.as_deref() {
            let _ = self.enrich_augments(patch, &mut list.entries).await;
        }
        Ok(list)
    }

    async fn champion_stats(&self, champion_id: u32) -> Result<Arc<Option<ArenaChampionDetail>>> {
        self.details
            .get(champion_id, || async {
                let response: Response<DetailRecord> = read_response(
                    self.client()?
                        .get(format!("{API}/arena_champion"))
                        .query(&[("champion_id", champion_id)]),
                )
                .await?;
                let Some(record) = response.data.into_iter().next() else {
                    return Ok(None);
                };
                if parse_id(&record.champion_id)? != champion_id {
                    return Err(ArenaError::InvalidResponse);
                }
                Ok(Some(record.into_detail(champion_id)))
            })
            .await
    }

    pub async fn champion(&self, champion_id: u32) -> Result<Option<ArenaChampionDetail>> {
        let mut detail = (*self.champion_stats(champion_id).await?).clone();
        if let Some(detail) = detail.as_mut() {
            let _ = self
                .enrich_augments(&detail.patch, &mut detail.augments)
                .await;
        }
        Ok(detail)
    }

    pub async fn champion_augments(&self, champion_id: u32) -> Result<Vec<ArenaAugment>> {
        let stats = self.champion_stats(champion_id).await?;
        let Some(detail) = stats.as_ref() else {
            return Ok(Vec::new());
        };
        let mut augments = detail.augments.clone();
        self.enrich_augments(&detail.patch, &mut augments).await?;
        Ok(augments)
    }
}

async fn read_response<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    let transport_error = |error: reqwest::Error| {
        if error.is_timeout() {
            ArenaError::Timeout
        } else {
            ArenaError::Transport
        }
    };
    let mut response = request.send().await.map_err(transport_error)?;
    if !response.status().is_success() {
        return Err(ArenaError::HttpStatus(response.status().as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(ArenaError::ResponseTooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
            return Err(ArenaError::ResponseTooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| ArenaError::InvalidResponse)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Trimmed from the local Blitz captures. Keep the original wire types and icon aliases.
    const CHAMPIONS: &str = r###"{"data":[{"champion_id":"117","patch":"16.23","stats":{"tier":3,"avg_placement":3.498829739554803,"pick_rate":0.0044754590794474775,"top_1_percent":0.17484189034410638,"ban_rate":0.01881337596396989}},{"champion_id":"103","patch":"16.23","stats":{"tier":1,"avg_placement":3.366222638730839,"pick_rate":0.006658919694025782,"top_1_percent":0.18645826360532833,"ban_rate":0.016475911951956287}},{"champion_id":"266","patch":"16.23","stats":{"tier":5,"avg_placement":3.6506946025962197,"pick_rate":0.004893118076254637,"top_1_percent":0.13381917558642678,"ban_rate":0.03812821016850334}},{"champion_id":"86","patch":"16.23","stats":{"tier":1,"avg_placement":3.3797870409583157,"pick_rate":0.0073676473406889455,"top_1_percent":0.17469296388166253,"ban_rate":0.020812522816349946}}]}"###;
    const AUGMENTS: &str = r###"{"data":[{"augment_id":"346","patch":"16.23","stats":{"tier":5,"avg_placement":3.158095238095238,"pick_rate":6.394875134886188e-05}},{"augment_id":"39","patch":"16.23","stats":{"tier":3,"avg_placement":3.4082812186628257,"pick_rate":0.0033403782526009785}},{"augment_id":"1","patch":"16.23","stats":{"tier":3,"avg_placement":3.3885222662169427,"pick_rate":0.002491808773987938}}]}"###;
    const METADATA: &str = r###"{"1":{"name":"AcceleratingSorcery","displayName":"마법 가속","iconLarge":"acceleratingsorcery_large.png","tooltip":"스킬 사용 시 <scaleAbilityHaste>스킬 가속이 8/12/18</scaleAbilityHaste> 증가하고 무한히 중첩됩니다. 이 효과는 매 라운드 초기화됩니다.","description":"스킬 사용 시 중첩되는 <scaleAbilityHaste>스킬 가속</scaleAbilityHaste>을 얻습니다.<br><br><rules>이 효과는 매 라운드 초기화됩니다.</rules>","rarity":2},"39":{"name":"FrostWraith","displayName":"서리 망령","iconLarge":"frostwraith_large.png","tooltip":"<keywordMajor>자동 사용</keywordMajor> 6.5초마다 주변 적을 1.25초 동안 <status>속박</status>합니다.<br><br>이 라운드에 속박한 적: ?<br>총 속박한 적: ?","description":"<keywordMajor>자동 사용</keywordMajor> 6.5초마다 주변 적을 1.25초 동안 <status>속박</status>합니다.<br>","rarity":0},"310":{"name":"ClownCollege","displayName":"광대 대학","iconLarge":"clowncollege_large.png","tooltip":"<spellName>암습</spellName>: 뒤에서 공격 시 20–35 (+35% %i:scaleAP%) (+50% %i:scaleAD%)의 <physicalDamage>추가 물리 피해</physicalDamage>를 입힙니다.<br><br><spellName>속임수</spellName>: 근처로 순간이동해 3초 동안 <keywordStealth>투명</keywordStealth> 상태가 됩니다. <keywordStealth>투명</keywordStealth> 상태에서 다음 기본 공격 시 <physicalDamage>100 (+150% %i:scaleAD%) (+55% %i:scaleAP%)의 물리 피해</physicalDamage>를 추가로 입힙니다. 뒤에서 기본 공격 시 치명타가 적용되어 155% (+100% %i:scaleCritMult%)의 피해를 입힙니다.<br><br><spellName>환각: 죽음</spellName>: 사망 시 <magicDamage>최대 체력의 25%에 해당하는 마법 피해</magicDamage>를 입히고 주변을 1초 동안 공포에 빠뜨립니다.","description":"<spellName>속임수</spellName> 소환사 주문을 얻습니다.<br><br><spellName>속임수</spellName>: 근처로 순간이동해 <keywordStealth>투명</keywordStealth> 상태가 됩니다. <keywordStealth>투명</keywordStealth> 상태에서 다음 기본 공격 시 <physicalDamage>물리 피해</physicalDamage>를 추가로 입힙니다. <br><br>사망 시, 폭발하는 상자를 생성하여 엄청난 <magicDamage>마법 피해</magicDamage>를 입히고 주변 적을 <status>공포</status>에 빠뜨립니다.","rarity":2},"346":{"name":"BreadSandwich","displayName":"샌드위치 빵","iconLarge":"bread_sandwhich.png","tooltip":"스킬 가속이 200/300/400 증가합니다.<br><br>스킬을 사용하면 <speed>2초 동안 이동 속도가 40%</speed> 증가합니다.<br><br><flavorText>세상 만물이 두려워 벌벌 떠는 궁극적인 식품 공학의 결정체가 됐습니다. 다들 토핑을 조금 더 얹어달라 아우성치지만, 당신은 나긋한 목소리로 속삭입니다. '싫어.'</flavorText>","description":"스킬 가속이 200/300/400 증가합니다.<br><br>스킬을 사용하면 2초 동안 40%의 효과를 얻습니다.","rarity":2}}"###;
    const GAREN: &str = r###"{"data":[{"champion_id":"86","patch":"16.23","data":{"tier":1,"avg_placement":3.3797870409583157,"pick_rate":0.0073676473406889455,"top_1_percent":0.17469296388166253,"ban_rate":0.020812522816349946,"augments":{"39":{"tier":2,"avg_placement":3.3699324324324325,"pick_rate":0.017907919414362636},"310":{"tier":2,"avg_placement":2.7555910543130993,"pick_rate":0.018936414786133463}},"items":{"222512":{"tier":4,"avg_placement":3.3376068376068377,"pick_rate":0.007078468146893339,"tier_filtered":5},"224401":{"tier":2,"avg_placement":2.7564102564102564,"pick_rate":0.011797446911488898,"tier_filtered":1}},"skill_orders":[{"skill_order":[1,2,3,3,3,4,3,3,1,4,1,1,1,2,2],"skill_order_rank":2},{"skill_order":[1,2,3,3,3,4,3,3,1,4,1,1,1,2,2,4,2,2],"skill_order_rank":1}],"teammates":{"127":{"tier":3,"avg_placement":3.364705882352941,"pick_rate":0.003847894975101856}}}}]}"###;

    #[test]
    fn parses_champion_rows_with_fractional_rates_and_numeric_tiers() {
        let list = champion_list(serde_json::from_str(CHAMPIONS).unwrap()).unwrap();
        assert_eq!(list.patch.as_deref(), Some("16.23"));
        assert_eq!(
            list.entries
                .iter()
                .map(|entry| entry.champion_id)
                .collect::<Vec<_>>(),
            [103, 86, 117, 266]
        );
        let lulu = list
            .entries
            .iter()
            .find(|entry| entry.champion_id == 117)
            .unwrap();
        let dto = serde_json::to_value(lulu).unwrap();
        assert_eq!(dto["tier"], 3);
        assert_eq!(dto["topOneRate"], 0.17484189034410638);
        assert_eq!(dto["pickRate"], 0.0044754590794474775);
    }

    #[test]
    fn joins_augment_stats_and_korean_metadata() {
        let catalog = serde_json::from_str(METADATA).unwrap();
        let mut list = augment_list(serde_json::from_str(AUGMENTS).unwrap()).unwrap();
        apply_augment_catalog(&mut list.entries, &catalog);
        assert_eq!(list.patch.as_deref(), Some("16.23"));
        assert_eq!(
            list.entries
                .iter()
                .map(|row| row.augment_id)
                .collect::<Vec<_>>(),
            [1, 39, 346]
        );
        let sandwich = list
            .entries
            .iter()
            .find(|row| row.augment_id == 346)
            .unwrap();
        assert_eq!(sandwich.name.as_deref(), Some("샌드위치 빵"));
        assert_eq!(sandwich.rarity, Some(2));
        assert_eq!(
            sandwich.icon.as_deref(),
            Some("https://blitz-cdn.blitz.gg/blitz/lol/arena/augments/bread_sandwhich.webp")
        );
        assert_eq!(sandwich.stats.pick_rate, 6.394875134886188e-05);
        assert!(sandwich.description.is_some());
    }

    #[test]
    fn parses_detail_maps_filtered_item_tier_and_ordered_skills() {
        let catalog = serde_json::from_str(METADATA).unwrap();
        let response: Response<DetailRecord> = serde_json::from_str(GAREN).unwrap();
        let row = response.data.into_iter().next().unwrap();
        let mut detail = row.into_detail(86);
        apply_augment_catalog(&mut detail.augments, &catalog);
        assert_eq!(detail.patch, "16.23");
        assert_eq!(detail.stats.stats.tier, 1);
        assert_eq!(detail.augments[0].augment_id, 310);
        assert_eq!(detail.augments[0].name.as_deref(), Some("광대 대학"));
        assert_eq!(detail.items[0].id, 224401);
        assert_eq!(detail.items[0].stats.tier, 1);
        assert_eq!(&detail.skill_order[..6], ['Q', 'W', 'E', 'E', 'E', 'R']);
        assert_eq!(detail.skill_order.len(), 18);
        assert_eq!(detail.teammates[0].id, 127);
        let dto = serde_json::to_value(detail).unwrap();
        assert_eq!(dto["championId"], 86);
        assert_eq!(dto["skillOrder"][0], "Q");
        assert_eq!(dto["teammates"][0]["avgPlacement"], 3.364705882352941);
    }

    #[tokio::test]
    async fn metadata_failure_preserves_cached_stats_and_allows_recovery() {
        let arena = BlitzArena {
            client: None,
            champions: ArenaCache::new(1),
            augments: ArenaCache::new(1),
            catalog: ArenaCache::new(2),
            details: ArenaCache::new(DETAIL_CAPACITY),
        };
        arena
            .augments
            .get((), || async {
                augment_list(serde_json::from_str(AUGMENTS).unwrap())
            })
            .await
            .unwrap();
        arena
            .details
            .get(86, || async {
                let response: Response<DetailRecord> = serde_json::from_str(GAREN).unwrap();
                Ok(Some(
                    response.data.into_iter().next().unwrap().into_detail(86),
                ))
            })
            .await
            .unwrap();

        for error in [
            ArenaError::HttpStatus(404),
            ArenaError::Timeout,
            ArenaError::InvalidResponse,
        ] {
            // Both public calls share the in-flight fixture error for their patch.
            let (metadata, list, detail, champion_augments) = tokio::join!(
                biased;
                arena.catalog.get("16.23".to_owned(), || async {
                    tokio::task::yield_now().await;
                    Err(error)
                }),
                arena.augments(),
                arena.champion(86),
                arena.champion_augments(86),
            );
            assert!(metadata.is_err());
            assert!(champion_augments.is_err());
            let list = list.unwrap();
            let detail = detail.unwrap().unwrap();
            assert_eq!(list.entries.len(), 3);
            assert_eq!(list.entries[0].augment_id, 1);
            assert_eq!(list.entries[0].stats.pick_rate, 0.002491808773987938);
            assert_eq!(detail.augments.len(), 2);
            assert_eq!(detail.augments[0].augment_id, 310);
            assert_eq!(detail.items[0].id, 224401);
            assert_eq!(detail.skill_order.len(), 18);
            assert_eq!(detail.teammates[0].id, 127);
            for augment in list.entries.iter().chain(&detail.augments) {
                assert!(augment.name.is_none());
                assert!(augment.icon.is_none());
                assert!(augment.description.is_none());
                assert!(augment.rarity.is_none());
            }
        }

        arena
            .catalog
            .get("16.23".to_owned(), || async {
                Ok(serde_json::from_str(METADATA).unwrap())
            })
            .await
            .unwrap();
        let list = arena.augments().await.unwrap();
        let detail = arena.champion(86).await.unwrap().unwrap();
        assert!(list.entries[0].name.is_some());
        assert!(list.entries[0].icon.is_some());
        assert!(detail.augments[0].name.is_some());
        assert!(detail.augments[0].icon.is_some());
        let champion_augments = arena.champion_augments(86).await.unwrap();
        assert_eq!(champion_augments.len(), 2);
        assert_eq!(champion_augments[0].rarity, Some(2));
        assert_eq!(champion_augments[1].rarity, Some(0));
    }

    #[tokio::test]
    async fn cache_shares_an_in_flight_request_and_evicts_oldest_fetch() {
        let cache = ArenaCache::new(DETAIL_CAPACITY);
        let (first, second) = tokio::join!(
            cache.get(0, || async {
                tokio::task::yield_now().await;
                Ok(12)
            }),
            cache.get(0, || async { panic!("duplicate fetch") }),
        );
        assert!(Arc::ptr_eq(&first.unwrap(), &second.unwrap()));
        // Make the first fetch unambiguously oldest, even on a coarse clock.
        cache
            .cache
            .lock()
            .await
            .entries
            .get_mut(&0)
            .unwrap()
            .fetched_at = Instant::now() - Duration::from_secs(1);
        for id in 1..=DETAIL_CAPACITY {
            cache.get(id, || async { Ok(id) }).await.unwrap();
        }
        let stored = cache.cache.lock().await;
        assert_eq!(stored.entries.len(), DETAIL_CAPACITY);
        assert!(!stored.entries.contains_key(&0));
    }
}
