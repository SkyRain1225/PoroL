use std::{
    collections::HashMap,
    fs,
    future::Future,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex as SyncMutex, OnceLock, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use domain::{ChampionId, Lane};
use futures_util::{
    FutureExt,
    future::{BoxFuture, WeakShared},
};
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{Mutex, Semaphore, watch};

use crate::{
    CacheEntry, CachedTierSource, Result, TierFilter, TierSource, TierSourceError, insert_bounded,
    lolps::{LolpsTierSource, read_response},
};

const CACHE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const CACHE_CAPACITY: usize = 2048;
const CACHE_SCHEMA_VERSION: u32 = 1;
const MAX_CACHE_FILE_BYTES: u64 = 2 * 1024 * 1024;
const CACHE_WRITE_DELAY: Duration = Duration::from_secs(2);
const MAX_COUNTERS_PER_LIST: usize = 3;
const MAX_CONCURRENT_REQUESTS: usize = 6;
const SUMMARY_TTL: Duration = Duration::from_secs(15);
const SUMMARY_CAPACITY: usize = 4;

type SummaryFetch = BoxFuture<'static, Result<Arc<str>>>;

#[derive(Default)]
struct Summaries {
    recent: HashMap<CounterQuery, CacheEntry<Arc<str>>>,
    in_flight: HashMap<CounterQuery, WeakShared<SummaryFetch>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ChampionCounters {
    pub easy: Vec<CounterEntry>,
    pub hard: Vec<CounterEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CounterEntry {
    pub champion_id: ChampionId,
    pub win_rate: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CounterQuery {
    pub(crate) champion_id: ChampionId,
    pub(crate) lane_id: u32,
    pub(crate) tier_id: u32,
    pub(crate) version_id: u32,
}

#[derive(Clone)]
struct CounterCacheEntry {
    fetched_at: u64,
    value: ChampionCounters,
}

type CounterEntries = HashMap<CounterQuery, CounterCacheEntry>;

#[derive(Default)]
struct CounterCache {
    disk: OnceLock<DiskLocation>,
    state: Mutex<CounterCacheState>,
}

struct DiskLocation {
    path: PathBuf,
    loaded: watch::Receiver<bool>,
}

#[derive(Default)]
struct CounterCacheState {
    entries: CounterEntries,
    dirty: bool,
    writer_running: bool,
}

#[derive(Deserialize, Serialize)]
struct DiskCache {
    schema_version: u32,
    entries: Vec<DiskCacheEntry>,
}

#[derive(Deserialize, Serialize)]
struct DiskCacheEntry {
    champion_id: u32,
    lane_id: u32,
    tier_id: u32,
    version_id: u32,
    fetched_at: u64,
    easy: Vec<DiskCounter>,
    hard: Vec<DiskCounter>,
}

#[derive(Deserialize, Serialize)]
struct DiskCounter {
    champion_id: u32,
    win_rate: f64,
}

pub struct LolpsCounters {
    client: Client,
    pub(crate) requests: Semaphore,
    pub(crate) build_requests: Arc<Semaphore>,
    cache: Arc<CounterCache>,
    summaries: Arc<SyncMutex<Summaries>>,
    summary_requests: Arc<Semaphore>,
}

impl LolpsCounters {
    pub fn new(tiers: &LolpsTierSource) -> Self {
        Self {
            client: tiers.client().clone(),
            requests: Semaphore::new(MAX_CONCURRENT_REQUESTS),
            build_requests: Arc::new(Semaphore::new(MAX_CONCURRENT_REQUESTS)),
            cache: Arc::default(),
            summaries: Arc::default(),
            summary_requests: Arc::new(Semaphore::new(MAX_CONCURRENT_REQUESTS)),
        }
    }

    /// Registers the path synchronously. Spawn the returned future to load it.
    pub fn set_cache_path(&self, path: PathBuf) -> impl Future<Output = ()> + use<> {
        let (loaded, receiver) = watch::channel(false);
        let configured = self
            .cache
            .disk
            .set(DiskLocation {
                path: path.clone(),
                loaded: receiver,
            })
            .is_ok();
        let cache = Arc::clone(&self.cache);
        async move {
            if configured {
                cache.load(path).await;
                let _ = loaded.send(true);
            }
        }
    }

    pub async fn lookup(
        &self,
        champion_id: ChampionId,
        lane: Lane,
        filter: TierFilter,
        tiers: &CachedTierSource<impl TierSource>,
    ) -> Result<ChampionCounters> {
        let query = self.query(champion_id, lane, filter, tiers).await?;
        self.fetch(query).await
    }

    pub(crate) async fn query(
        &self,
        champion_id: ChampionId,
        lane: Lane,
        filter: TierFilter,
        tiers: &CachedTierSource<impl TierSource>,
    ) -> Result<CounterQuery> {
        let lane_id = rift_lane_id(lane).ok_or(TierSourceError::Unavailable)?;
        let version_id = match filter.version_id {
            Some(id) => id,
            None => {
                let _permit = self
                    .requests
                    .acquire()
                    .await
                    .map_err(|_| TierSourceError::Unavailable)?;
                tiers
                    .versions()
                    .await?
                    .first()
                    .ok_or(TierSourceError::LolpsNoActiveVersion)?
                    .id
            }
        };
        Ok(CounterQuery {
            champion_id,
            lane_id,
            tier_id: filter.tier_id,
            version_id,
        })
    }

    pub(crate) async fn summary(&self, query: CounterQuery) -> Result<Arc<str>> {
        // CounterQuery fully determines the URL, including patch, tier and lane.
        self.summary_with(query, || {
            read_response(counter_request(&self.client, query))
        })
        .await
    }

    async fn summary_with<F: Future<Output = Result<String>> + Send + 'static>(
        &self,
        query: CounterQuery,
        request: impl FnOnce() -> F,
    ) -> Result<Arc<str>> {
        let fetch = {
            let mut state = self
                .summaries
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            state
                .recent
                .retain(|_, entry| entry.fetched_at.elapsed() < SUMMARY_TTL);
            if let Some(entry) = state.recent.get(&query) {
                return Ok(entry.value.clone());
            }
            state.in_flight.retain(|_, fetch| fetch.upgrade().is_some());
            if let Some(fetch) = state.in_flight.get(&query).and_then(WeakShared::upgrade) {
                fetch
            } else {
                let request = request();
                let summaries = Arc::clone(&self.summaries);
                let requests = Arc::clone(&self.summary_requests);
                let fetch = async move {
                    let _permit = requests
                        .acquire()
                        .await
                        .map_err(|_| TierSourceError::Unavailable)?;
                    let result = request.await.map(Arc::<str>::from);
                    let mut state = summaries.lock().unwrap_or_else(PoisonError::into_inner);
                    state.in_flight.remove(&query);
                    if let Ok(body) = &result {
                        insert_bounded(
                            &mut state.recent,
                            query,
                            CacheEntry {
                                fetched_at: Instant::now(),
                                value: body.clone(),
                            },
                            SUMMARY_CAPACITY,
                        );
                    }
                    result
                }
                .boxed()
                .shared();
                if let Some(weak) = fetch.downgrade() {
                    state.in_flight.insert(query, weak);
                }
                fetch
            }
        };
        fetch.await
    }

    pub(crate) fn discard_summary(&self, query: CounterQuery, body: &Arc<str>) {
        let mut state = self
            .summaries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if state
            .recent
            .get(&query)
            .is_some_and(|entry| Arc::ptr_eq(&entry.value, body))
        {
            state.recent.remove(&query);
        }
    }

    pub(crate) fn spellitem_request(&self, query: CounterQuery) -> RequestBuilder {
        self.champion_stats_request(query, "spellitem")
    }

    pub(crate) fn runestatperk_request(&self, query: CounterQuery) -> RequestBuilder {
        self.champion_stats_request(query, "runestatperk")
    }

    pub(crate) fn versus_request(&self, query: CounterQuery) -> RequestBuilder {
        self.champion_stats_request(query, "versus")
    }

    fn champion_stats_request(&self, query: CounterQuery, table: &str) -> RequestBuilder {
        let champion_id = query.champion_id.0;
        self.client
            .get(format!(
                "https://lol.ps/api/champ/{champion_id}/{table}.json"
            ))
            .query(&[
                ("region", 0),
                ("version", query.version_id),
                ("tier", query.tier_id),
                ("lane", query.lane_id),
                ("champion", champion_id),
            ])
    }

    pub(crate) fn patch_history_request(&self, champion_id: ChampionId) -> RequestBuilder {
        let champion_id = champion_id.0;
        self.client.get(format!(
            "https://lol.ps/api/champ/{champion_id}/patch-history.json"
        ))
    }

    pub(crate) fn duo_request(&self, query: CounterQuery, duo_id: u32) -> RequestBuilder {
        self.client
            .get("https://lol.ps/api/lab/duo-list.json")
            .query(&[
                ("region", 0),
                ("version", query.version_id),
                ("tier", query.tier_id),
                ("duo", duo_id),
                ("championId", query.champion_id.0),
            ])
            .query(&[("criterion", "pickrate"), ("order", "desc")])
    }

    async fn cached(&self, query: CounterQuery) -> Option<ChampionCounters> {
        let state = self.cache.state.lock().await;
        let now = unix_seconds()?;
        state
            .entries
            .get(&query)
            .filter(|entry| is_fresh(entry.fetched_at, now))
            .map(|entry| entry.value.clone())
    }

    async fn fetch(&self, query: CounterQuery) -> Result<ChampionCounters> {
        self.cache.wait_for_load().await;
        if let Some(cached) = self.cached(query).await {
            return Ok(cached);
        }
        let _permit = self
            .requests
            .acquire()
            .await
            .map_err(|_| TierSourceError::Unavailable)?;
        if let Some(cached) = self.cached(query).await {
            return Ok(cached);
        }

        let body = self.summary(query).await?;
        let Some(counters) = parse_counters(&body, query) else {
            self.discard_summary(query, &body);
            return Err(TierSourceError::InvalidLolpsResponse);
        };
        if let Some(fetched_at) = unix_seconds() {
            self.cache
                .insert(
                    query,
                    CounterCacheEntry {
                        fetched_at,
                        value: counters.clone(),
                    },
                )
                .await;
        }
        Ok(counters)
    }
}

pub(crate) fn rift_lane_id(lane: Lane) -> Option<u32> {
    match lane {
        Lane::Top => Some(0),
        Lane::Jungle => Some(1),
        Lane::Mid => Some(2),
        Lane::Bottom => Some(3),
        Lane::Support => Some(4),
        Lane::Aram => None,
    }
}

fn counter_request(client: &Client, query: CounterQuery) -> RequestBuilder {
    let url = format!("https://lol.ps/champ/{}/__data.json", query.champion_id.0);
    client
        .get(url)
        .query(&[
            ("region", 0),
            ("version", query.version_id),
            ("tier", query.tier_id),
            ("lane", query.lane_id),
        ])
        .query(&[("x-sveltekit-invalidated", "0001")])
}

impl CounterCache {
    async fn wait_for_load(&self) {
        if let Some(disk) = self.disk.get() {
            let _ = disk.loaded.clone().wait_for(|loaded| *loaded).await;
        }
    }

    async fn load(&self, path: PathBuf) {
        let Ok(Some(entries)) =
            tokio::task::spawn_blocking(move || read_cache(&path, unix_seconds()?)).await
        else {
            return;
        };
        let mut state = self.state.lock().await;
        for (query, entry) in entries {
            if state
                .entries
                .get(&query)
                .is_some_and(|existing| existing.fetched_at >= entry.fetched_at)
            {
                continue;
            }
            insert_entry(&mut state.entries, query, entry);
        }
    }

    async fn insert(self: &Arc<Self>, query: CounterQuery, entry: CounterCacheEntry) {
        let mut state = self.state.lock().await;
        insert_entry(&mut state.entries, query, entry);
        if let Some(disk) = self.disk.get() {
            state.dirty = true;
            if !state.writer_running {
                state.writer_running = true;
                tokio::spawn(Arc::clone(self).write_pending(disk.path.clone()));
            }
        }
    }

    async fn write_pending(self: Arc<Self>, path: PathBuf) {
        self.wait_for_load().await;
        let mut failures = 0;
        loop {
            tokio::time::sleep(CACHE_WRITE_DELAY).await;
            let entries = {
                let mut state = self.state.lock().await;
                state.dirty = false;
                state.entries.clone()
            };
            let path = path.clone();
            let written = matches!(
                tokio::task::spawn_blocking(move || write_cache(&path, &entries)).await,
                Ok(Ok(()))
            );
            failures = if written { 0 } else { failures + 1 };

            let mut state = self.state.lock().await;
            // A transient failure (e.g. the file held open) is retried a few times.
            state.dirty |= !written && failures < 3;
            if !state.dirty {
                state.writer_running = false;
                return;
            }
        }
    }
}

fn insert_entry(entries: &mut CounterEntries, query: CounterQuery, entry: CounterCacheEntry) {
    if let Some(existing) = entries.get_mut(&query) {
        *existing = entry;
        return;
    }
    if entries.len() >= CACHE_CAPACITY
        && let Some((&oldest, oldest_entry)) =
            entries.iter().min_by_key(|(_, entry)| entry.fetched_at)
    {
        if entry.fetched_at < oldest_entry.fetched_at {
            return;
        }
        entries.remove(&oldest);
    }
    entries.insert(query, entry);
}

fn unix_seconds() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn is_fresh(fetched_at: u64, now: u64) -> bool {
    now.checked_sub(fetched_at)
        .is_some_and(|age| age < CACHE_TTL.as_secs())
}

fn read_cache(path: &Path, now: u64) -> Option<CounterEntries> {
    let file = fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_CACHE_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_CACHE_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_CACHE_FILE_BYTES {
        return None;
    }
    let mut disk: DiskCache = serde_json::from_slice(&bytes).ok()?;
    if disk.schema_version != CACHE_SCHEMA_VERSION {
        return None;
    }

    // Sorting first bounds the map without evicting a newer entry to admit an older one.
    disk.entries
        .sort_unstable_by_key(|entry| std::cmp::Reverse(entry.fetched_at));
    let mut entries = HashMap::new();
    for entry in disk.entries {
        if !is_fresh(entry.fetched_at, now) || entry.lane_id >= 5 {
            continue;
        }
        let (Some(easy), Some(hard)) = (decode_counters(entry.easy), decode_counters(entry.hard))
        else {
            continue;
        };
        let query = CounterQuery {
            champion_id: ChampionId(entry.champion_id),
            lane_id: entry.lane_id,
            tier_id: entry.tier_id,
            version_id: entry.version_id,
        };
        entries.entry(query).or_insert(CounterCacheEntry {
            fetched_at: entry.fetched_at,
            value: ChampionCounters { easy, hard },
        });
        if entries.len() == CACHE_CAPACITY {
            break;
        }
    }
    Some(entries)
}

fn decode_counters(counters: Vec<DiskCounter>) -> Option<Vec<CounterEntry>> {
    if counters.len() > MAX_COUNTERS_PER_LIST {
        return None;
    }
    counters
        .into_iter()
        .map(|entry| {
            (0.0..=1.0)
                .contains(&entry.win_rate)
                .then_some(CounterEntry {
                    champion_id: ChampionId(entry.champion_id),
                    win_rate: entry.win_rate,
                })
        })
        .collect()
}

fn encode_counters(counters: &[CounterEntry]) -> Vec<DiskCounter> {
    counters
        .iter()
        .map(|entry| DiskCounter {
            champion_id: entry.champion_id.0,
            win_rate: entry.win_rate,
        })
        .collect()
}

fn write_cache(path: &Path, entries: &CounterEntries) -> io::Result<()> {
    let disk = DiskCache {
        schema_version: CACHE_SCHEMA_VERSION,
        entries: entries
            .iter()
            .map(|(query, entry)| DiskCacheEntry {
                champion_id: query.champion_id.0,
                lane_id: query.lane_id,
                tier_id: query.tier_id,
                version_id: query.version_id,
                fetched_at: entry.fetched_at,
                easy: encode_counters(&entry.value.easy),
                hard: encode_counters(&entry.value.hard),
            })
            .collect(),
    };
    let bytes = serde_json::to_vec(&disk).map_err(io::Error::other)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = fs::write(&temp, bytes).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub(crate) fn resolve<'a>(values: &'a [Value], reference: &Value) -> Option<&'a Value> {
    // Negative devalue references are sentinels, so they cannot index the table.
    values.get(usize::try_from(reference.as_u64()?).ok()?)
}

pub(crate) fn summary_values(response: &Value) -> Option<&[Value]> {
    if response.get("type")?.as_str()? != "data" {
        return None;
    }
    Some(response.get("nodes")?.get(3)?.get("data")?.as_array()?)
}

impl CounterQuery {
    pub(crate) fn matches_summary(self, values: &[Value], summary: &Value) -> bool {
        resolved_field(values, summary, "championId").and_then(Value::as_u64)
            == Some(u64::from(self.champion_id.0))
            && self.matches_filter(values, summary)
    }

    pub(crate) fn matches_filter(self, values: &[Value], row: &Value) -> bool {
        [
            ("laneId", self.lane_id),
            ("tierId", self.tier_id),
            ("versionId", self.version_id),
        ]
        .into_iter()
        .all(|(field, expected)| {
            resolved_field(values, row, field).and_then(Value::as_u64) == Some(u64::from(expected))
        })
    }
}

pub(crate) fn resolved_field<'a>(
    values: &'a [Value],
    row: &Value,
    field: &str,
) -> Option<&'a Value> {
    resolve(values, row.get(field)?)
}

fn parse_counters(body: &str, query: CounterQuery) -> Option<ChampionCounters> {
    let response: Value = serde_json::from_str(body).ok()?;
    let values = summary_values(&response)?;
    let summaries = resolved_field(values, values.first()?, "champSummary")?.as_array()?;
    if summaries.is_empty() {
        return Some(ChampionCounters::default());
    }
    let summary = summaries
        .iter()
        .filter_map(|reference| resolve(values, reference))
        .find(|summary| {
            summary
                .get("buildTypeId")
                .and_then(|reference| resolve(values, reference))
                .and_then(Value::as_u64)
                == Some(0)
        })
        .or_else(|| resolve(values, summaries.first()?))?;

    if !query.matches_summary(values, summary) {
        return None;
    }

    Some(ChampionCounters {
        easy: parse_entries(
            values,
            summary,
            "counterEasyChampionIdList",
            "counterEasyWinrateList",
        )?,
        hard: parse_entries(
            values,
            summary,
            "counterChampionIdList",
            "counterWinrateList",
        )?,
    })
}

fn parse_entries(
    values: &[Value],
    summary: &Value,
    id_field: &str,
    rate_field: &str,
) -> Option<Vec<CounterEntry>> {
    let ids = resolve(values, summary.get(id_field)?)?.as_array()?;
    let rates = resolve(values, summary.get(rate_field)?)?.as_array()?;
    if ids.len() != rates.len() {
        return None;
    }
    ids.iter()
        .zip(rates)
        .take(MAX_COUNTERS_PER_LIST)
        .map(|(id, rate)| {
            let champion_id = ChampionId(u32::try_from(resolve(values, id)?.as_u64()?).ok()?);
            let percentage = resolve(values, rate)?.as_f64()?;
            (0.0..=100.0).contains(&percentage).then_some(CounterEntry {
                champion_id,
                win_rate: percentage / 100.0,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::json;

    use super::*;

    const QUERY: CounterQuery = CounterQuery {
        champion_id: ChampionId(266),
        lane_id: 0,
        tier_id: 2,
        version_id: 160,
    };

    const NOW: u64 = 100_000;

    struct TempCache(PathBuf);

    impl TempCache {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            loop {
                let path = std::env::temp_dir().join(format!(
                    "porol-counters-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed),
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("could not create test directory: {error}"),
                }
            }
        }

        fn path(&self) -> PathBuf {
            self.0.join("counters.json")
        }
    }

    impl Drop for TempCache {
        fn drop(&mut self) {
            let _ = fs::remove_file(self.path());
            let _ = fs::remove_dir(&self.0);
        }
    }

    fn cache_entry(fetched_at: u64) -> CounterCacheEntry {
        CounterCacheEntry {
            fetched_at,
            value: ChampionCounters {
                easy: vec![CounterEntry {
                    champion_id: ChampionId(44),
                    win_rate: 0.625,
                }],
                hard: vec![CounterEntry {
                    champion_id: ChampionId(111),
                    win_rate: 0.375,
                }],
            },
        }
    }

    #[test]
    fn builds_a_partial_response_request() {
        let request = counter_request(&Client::new(), QUERY).build().unwrap();
        assert_eq!(request.url().path(), "/champ/266/__data.json");
        let params: HashMap<_, _> = request.url().query_pairs().collect();
        for (key, value) in [
            ("region", "0"),
            ("version", "160"),
            ("tier", "2"),
            ("lane", "0"),
            ("x-sveltekit-invalidated", "0001"),
        ] {
            assert_eq!(params[key], value);
        }
    }

    #[test]
    fn disk_round_trip_replaces_the_previous_file_and_preserves_ttl() {
        let temp = TempCache::new();
        let path = temp.path();
        let fetched_at = NOW - CACHE_TTL.as_secs() + 1;
        let entry = cache_entry(fetched_at);
        write_cache(&path, &CounterEntries::new()).unwrap();
        write_cache(&path, &HashMap::from([(QUERY, entry.clone())])).unwrap();

        let loaded = read_cache(&path, NOW).unwrap();
        assert_eq!(loaded[&QUERY].value, entry.value);
        assert_eq!(loaded[&QUERY].fetched_at, fetched_at);
        assert!(is_fresh(loaded[&QUERY].fetched_at, NOW));
        assert!(!is_fresh(loaded[&QUERY].fetched_at, NOW + 1));
        assert!(read_cache(&path, NOW + 1).unwrap().is_empty());
    }

    #[test]
    fn disk_load_filters_expired_future_and_out_of_range_entries() {
        let temp = TempCache::new();
        let path = temp.path();
        let mut invalid = cache_entry(NOW);
        invalid.value.easy[0].win_rate = 1.1;
        write_cache(
            &path,
            &HashMap::from([
                (QUERY, cache_entry(NOW)),
                (
                    CounterQuery {
                        tier_id: 3,
                        ..QUERY
                    },
                    cache_entry(NOW - CACHE_TTL.as_secs()),
                ),
                (
                    CounterQuery {
                        tier_id: 4,
                        ..QUERY
                    },
                    cache_entry(NOW + 1),
                ),
                (
                    CounterQuery {
                        tier_id: 5,
                        ..QUERY
                    },
                    invalid,
                ),
            ]),
        )
        .unwrap();

        let loaded = read_cache(&path, NOW).unwrap();
        assert_eq!(loaded.len(), 1);
        assert!(loaded.contains_key(&QUERY));
    }

    #[test]
    fn disk_load_ignores_missing_corrupt_incompatible_and_oversized_files() {
        let temp = TempCache::new();
        let path = temp.path();
        assert!(read_cache(&path, NOW).is_none());

        fs::write(&path, b"{").unwrap();
        assert!(read_cache(&path, NOW).is_none());

        let cache = DiskCache {
            schema_version: CACHE_SCHEMA_VERSION + 1,
            entries: vec![],
        };
        fs::write(&path, serde_json::to_vec(&cache).unwrap()).unwrap();
        assert!(read_cache(&path, NOW).is_none());

        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_CACHE_FILE_BYTES + 1)
            .unwrap();
        assert!(read_cache(&path, NOW).is_none());
    }

    #[test]
    fn disk_load_keeps_at_most_the_newest_2048_entries() {
        let temp = TempCache::new();
        let path = temp.path();
        let entries = (0..=CACHE_CAPACITY as u32)
            .map(|id| {
                let query = CounterQuery {
                    champion_id: ChampionId(id),
                    ..QUERY
                };
                (query, cache_entry(NOW - u64::from(id)))
            })
            .collect();
        write_cache(&path, &entries).unwrap();
        let loaded = read_cache(&path, NOW).unwrap();
        assert_eq!(loaded.len(), CACHE_CAPACITY);
        assert!(!loaded.contains_key(&CounterQuery {
            champion_id: ChampionId(CACHE_CAPACITY as u32),
            ..QUERY
        }));
    }

    #[tokio::test]
    async fn first_fetch_waits_for_disk_without_overwriting_newer_memory() {
        let temp = TempCache::new();
        let now = unix_seconds().unwrap();
        let newer_query = CounterQuery {
            tier_id: 3,
            ..QUERY
        };
        write_cache(
            &temp.path(),
            &HashMap::from([
                (QUERY, cache_entry(now)),
                (newer_query, cache_entry(now - 1)),
            ]),
        )
        .unwrap();

        let counters = LolpsCounters {
            requests: Semaphore::new(0),
            ..LolpsCounters::new(&LolpsTierSource::new().unwrap())
        };
        let newer = CounterCacheEntry {
            fetched_at: now,
            value: ChampionCounters::default(),
        };
        counters
            .cache
            .state
            .lock()
            .await
            .entries
            .insert(newer_query, newer.clone());
        let preload = counters.set_cache_path(temp.path());
        let (first, _) = tokio::join!(
            tokio::time::timeout(Duration::from_secs(5), counters.fetch(QUERY)),
            preload,
        );

        assert_eq!(first.unwrap(), Ok(cache_entry(now).value));
        assert_eq!(counters.cached(newer_query).await, Some(newer.value));
    }

    fn fixture() -> Value {
        json!({
            "type": "data",
            "nodes": [{"type": "skip"}, {"type": "skip"}, {"type": "skip"}, {"type": "data", "data": [
                {"championId": 4, "champSummary": 1, "championArguments": -1},
                [2, 3],
                {"championId": 4, "laneId": 5, "tierId": 6, "versionId": 7,
                 "buildTypeId": 8, "counterChampionIdList": 9, "counterWinrateList": 9,
                 "counterEasyChampionIdList": 9, "counterEasyWinrateList": 9},
                {"championId": 4, "laneId": 5, "tierId": 6, "versionId": 7,
                 "buildTypeId": 5, "counterChampionIdList": 10, "counterWinrateList": 11,
                 "counterEasyChampionIdList": 12, "counterEasyWinrateList": 13},
                266, 0, 2, 160, 1, [],
                [14, 15, 16, 17], [18, 19, 20, 21],
                [17, 14, 16, 15], [22, 23, 24, 25],
                111, 22, 33, 44,
                46.24, 49, 41, 30, 52, 60, 55, 70
            ]}]
        })
    }

    #[test]
    fn selects_build_zero_and_serializes_three_counters_in_each_source_order() {
        let counters = parse_counters(&fixture().to_string(), QUERY).unwrap();
        assert_eq!(
            serde_json::to_value(counters).unwrap(),
            json!({
                "easy": [
                    {"championId": 44, "winRate": 0.52},
                    {"championId": 111, "winRate": 0.60},
                    {"championId": 33, "winRate": 0.55}
                ],
                "hard": [
                    {"championId": 111, "winRate": 46.24_f64 / 100.0},
                    {"championId": 22, "winRate": 0.49},
                    {"championId": 33, "winRate": 0.41}
                ]
            })
        );
    }

    #[test]
    fn falls_back_to_the_first_summary_without_build_zero() {
        let mut response = fixture();
        response["nodes"][3]["data"][1] = json!([3, 2]);
        response["nodes"][3]["data"][3]["buildTypeId"] = json!(-1);

        let counters = parse_counters(&response.to_string(), QUERY).unwrap();
        assert_eq!(counters.easy[0].champion_id, ChampionId(44));
        assert_eq!(counters.hard[0].champion_id, ChampionId(111));
    }

    #[test]
    fn accepts_empty_counter_lists() {
        let mut response = fixture();
        response["nodes"][3]["data"][1] = json!([2]);

        assert_eq!(
            parse_counters(&response.to_string(), QUERY),
            Some(ChampionCounters::default())
        );
        response["nodes"][3]["data"][1] = json!([]);
        assert_eq!(
            parse_counters(&response.to_string(), QUERY),
            Some(ChampionCounters::default())
        );
    }

    #[tokio::test]
    async fn shares_in_flight_summary_and_reuses_it_until_expiration() {
        let counters = LolpsCounters::new(&LolpsTierSource::new().unwrap());
        let request = || async {
            tokio::task::yield_now().await;
            Ok("summary".to_owned())
        };
        let unused = || async { panic!("an equivalent request was already started") };
        let (first, second) = tokio::join!(
            counters.summary_with(QUERY, request),
            counters.summary_with(QUERY, unused),
        );
        let first = first.unwrap();
        assert!(Arc::ptr_eq(&first, &second.unwrap()));
        let cached = counters.summary_with(QUERY, unused).await.unwrap();
        assert!(Arc::ptr_eq(&first, &cached));
        counters
            .summaries
            .lock()
            .unwrap()
            .recent
            .get_mut(&QUERY)
            .unwrap()
            .fetched_at -= SUMMARY_TTL;
        let failed = || async { Err(TierSourceError::LolpsTimeout) };
        assert_eq!(
            counters.summary_with(QUERY, failed).await,
            Err(TierSourceError::LolpsTimeout)
        );
        let fresh = counters.summary_with(QUERY, request).await.unwrap();
        assert!(!Arc::ptr_eq(&first, &fresh));
    }

    #[test]
    fn rejects_a_summary_for_a_different_query() {
        let body = fixture().to_string();
        for query in [
            CounterQuery {
                champion_id: ChampionId(1),
                ..QUERY
            },
            CounterQuery {
                lane_id: 1,
                ..QUERY
            },
            CounterQuery {
                tier_id: 3,
                ..QUERY
            },
            CounterQuery {
                version_id: 159,
                ..QUERY
            },
        ] {
            assert_eq!(parse_counters(&body, query), None);
        }
    }

    #[test]
    fn rejects_invalid_references_and_percentages() {
        let mut response = fixture();
        response["nodes"][3]["data"][11][0] = json!(-1);
        assert_eq!(parse_counters(&response.to_string(), QUERY), None);
        response["nodes"][3]["data"][11][0] = json!(1000);
        assert_eq!(parse_counters(&response.to_string(), QUERY), None);
        response["nodes"][3]["data"][11][0] = json!(18);
        response["nodes"][3]["data"][18] = json!(101);
        assert_eq!(parse_counters(&response.to_string(), QUERY), None);
    }
}
