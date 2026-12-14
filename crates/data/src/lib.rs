#![forbid(unsafe_code)]

pub mod blitz_arena;
pub mod counters;
pub mod fow_lp;
pub mod lolps;
pub mod lolps_build;
pub mod lolps_ingame;
pub mod lolps_mayhem;
pub mod lolps_suggest;
pub mod lolps_synergy;
pub mod opgg;
pub mod opgg_games;
pub mod patch_history;
pub mod patch_notes;

use std::{
    collections::HashMap,
    hash::Hash,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use domain::{ChampionId, Lane};
use thiserror::Error;
use tokio::sync::Mutex;

pub type Result<T> = std::result::Result<T, TierSourceError>;

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum TierSourceError {
    #[error("tier data is unavailable")]
    Unavailable,
    #[error("invalid lol.ps base URL")]
    InvalidLolpsBaseUrl,
    #[error("could not configure the lol.ps HTTP client")]
    LolpsClientSetup,
    #[error("the lol.ps request timed out")]
    LolpsTimeout,
    #[error("could not read the lol.ps response")]
    LolpsTransport,
    #[error("lol.ps returned HTTP status {0}")]
    LolpsHttpStatus(u16),
    #[error("the lol.ps response exceeds the size limit")]
    LolpsResponseTooLarge,
    #[error("invalid lol.ps response")]
    InvalidLolpsResponse,
    #[error("lol.ps reported a failed request")]
    LolpsRequestFailed,
    #[error("lol.ps returned no active version")]
    LolpsNoActiveVersion,
    #[error("invalid lol.ps percentage in {0}")]
    InvalidLolpsPercentage(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TierEntry {
    pub champion_id: ChampionId,
    pub name_kr: Option<String>,
    pub win_rate: f64,
    pub pick_rate: f64,
    pub ban_rate: f64,
    pub tier: String,
    pub rank: u32,
    pub rank_change: Option<i32>,
    pub is_honey: bool,
    pub is_op: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TierFilter {
    pub tier_id: u32,
    pub version_id: Option<u32>,
}

impl Default for TierFilter {
    fn default() -> Self {
        Self {
            tier_id: 2,
            version_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchVersion {
    pub id: u32,
    pub label: String,
}

#[async_trait]
pub trait TierSource: Send + Sync {
    async fn tier_list(&self, lane: Lane, filter: TierFilter) -> Result<Vec<TierEntry>>;

    /// Fetches patches in newest-first order. Sources without patch lists return an empty list.
    async fn fetch_versions(&self) -> Result<Vec<PatchVersion>> {
        Ok(Vec::new())
    }
}

pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

struct CacheEntry<T> {
    fetched_at: Instant,
    value: T,
}

fn insert_bounded<K: Clone + Eq + Hash, T>(
    entries: &mut HashMap<K, CacheEntry<T>>,
    key: K,
    entry: CacheEntry<T>,
    capacity: usize,
) {
    if entries.len() >= capacity
        && !entries.contains_key(&key)
        && let Some(oldest) = entries
            .iter()
            .min_by_key(|(_, entry)| entry.fetched_at)
            .map(|(key, _)| key.clone())
    {
        entries.remove(&oldest);
    }
    entries.insert(key, entry);
}

const TIER_LIST_CAPACITY: usize = 32;
type TierListCache = HashMap<(Lane, TierFilter), CacheEntry<Vec<TierEntry>>>;

pub struct CachedTierSource<S, C = SystemClock> {
    source: S,
    clock: C,
    ttl: Duration,
    entries: Mutex<TierListCache>,
    versions: Mutex<Option<CacheEntry<Vec<PatchVersion>>>>,
}

impl<S: TierSource> CachedTierSource<S> {
    pub fn new(source: S, ttl: Duration) -> Self {
        Self::with_clock(source, ttl, SystemClock)
    }
}

impl<S: TierSource, C: Clock> CachedTierSource<S, C> {
    pub fn with_clock(source: S, ttl: Duration, clock: C) -> Self {
        Self {
            source,
            clock,
            ttl,
            entries: Mutex::new(HashMap::new()),
            versions: Mutex::new(None),
        }
    }

    pub async fn versions(&self) -> Result<Vec<PatchVersion>> {
        if self.ttl.is_zero() {
            return self.fetch_versions().await;
        }

        if let Some(cached) = self.versions.lock().await.as_ref()
            && self.clock.now().duration_since(cached.fetched_at) < self.ttl
        {
            return Ok(cached.value.clone());
        }

        let versions = self.fetch_versions().await?;
        let mut cache = self.versions.lock().await;
        if let Some(cached) = cache.as_ref()
            && self.clock.now().duration_since(cached.fetched_at) < self.ttl
        {
            return Ok(cached.value.clone());
        }
        *cache = Some(CacheEntry {
            fetched_at: self.clock.now(),
            value: versions.clone(),
        });
        Ok(versions)
    }

    async fn fetch_tier_list(&self, lane: Lane, mut filter: TierFilter) -> Result<Vec<TierEntry>> {
        if filter.version_id.is_none() {
            filter.version_id = self.versions().await?.first().map(|patch| patch.id);
        }
        self.source.tier_list(lane, filter).await
    }
}

#[async_trait]
impl<S: TierSource, C: Clock> TierSource for CachedTierSource<S, C> {
    async fn tier_list(&self, lane: Lane, filter: TierFilter) -> Result<Vec<TierEntry>> {
        if self.ttl.is_zero() {
            return self.fetch_tier_list(lane, filter).await;
        }

        let key = (lane, filter);
        if let Some(cached) = self.entries.lock().await.get(&key)
            && self.clock.now().duration_since(cached.fetched_at) < self.ttl
        {
            return Ok(cached.value.clone());
        }

        let entries = self.fetch_tier_list(lane, filter).await?;
        let mut cache = self.entries.lock().await;
        if let Some(cached) = cache.get(&key)
            && self.clock.now().duration_since(cached.fetched_at) < self.ttl
        {
            return Ok(cached.value.clone());
        }
        insert_bounded(
            &mut cache,
            key,
            CacheEntry {
                fetched_at: self.clock.now(),
                value: entries.clone(),
            },
            TIER_LIST_CAPACITY,
        );
        Ok(entries)
    }

    async fn fetch_versions(&self) -> Result<Vec<PatchVersion>> {
        self.source.fetch_versions().await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering},
    };

    use super::*;

    #[derive(Default)]
    struct FakeSource {
        calls: AtomicU32,
        version_calls: AtomicU32,
        fail_first: bool,
    }

    #[async_trait]
    impl TierSource for FakeSource {
        async fn tier_list(&self, _lane: Lane, filter: TierFilter) -> Result<Vec<TierEntry>> {
            let calls = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
            if self.fail_first && calls == 1 {
                return Err(TierSourceError::Unavailable);
            }
            Ok(vec![TierEntry {
                champion_id: ChampionId(calls),
                name_kr: None,
                win_rate: 0.52,
                pick_rate: 0.08,
                ban_rate: 0.01,
                tier: filter
                    .version_id
                    .map_or_else(|| "A".into(), |id| id.to_string()),
                rank: 1,
                rank_change: None,
                is_honey: false,
                is_op: false,
            }])
        }

        async fn fetch_versions(&self) -> Result<Vec<PatchVersion>> {
            let id = self.version_calls.fetch_add(1, Ordering::Relaxed) + 1;
            Ok(vec![PatchVersion {
                id,
                label: id.to_string(),
            }])
        }
    }

    struct FakeClock {
        start: Instant,
        seconds: Arc<AtomicU64>,
    }

    impl Clock for FakeClock {
        fn now(&self) -> Instant {
            self.start + Duration::from_secs(self.seconds.load(Ordering::Relaxed))
        }
    }

    #[tokio::test]
    async fn caches_by_lane_until_the_ttl_boundary() {
        let seconds = Arc::new(AtomicU64::new(0));
        let source = CachedTierSource::with_clock(
            FakeSource::default(),
            Duration::from_secs(10),
            FakeClock {
                start: Instant::now(),
                seconds: seconds.clone(),
            },
        );

        let filter = TierFilter::default();
        let top = source.tier_list(Lane::Top, filter).await.unwrap();
        seconds.store(1, Ordering::Relaxed);
        let mid = source.tier_list(Lane::Mid, filter).await.unwrap();
        assert_ne!(top, mid);
        seconds.store(9, Ordering::Relaxed);
        assert_eq!(source.tier_list(Lane::Top, filter).await.unwrap(), top);
        seconds.store(10, Ordering::Relaxed);
        assert_ne!(source.tier_list(Lane::Top, filter).await.unwrap(), top);
        assert_eq!(source.tier_list(Lane::Mid, filter).await.unwrap(), mid);
        assert_eq!(source.source.calls.load(Ordering::Relaxed), 3);
    }

    #[tokio::test]
    async fn caches_tier_lists_by_tier_and_patch() {
        let source = CachedTierSource::new(FakeSource::default(), Duration::from_secs(60));
        let base = TierFilter::default();
        let filters = [
            base,
            TierFilter {
                tier_id: 13,
                ..base
            },
            TierFilter {
                version_id: Some(159),
                ..base
            },
        ];

        for filter in filters {
            let rows = source.tier_list(Lane::Top, filter).await.unwrap();
            assert_eq!(source.tier_list(Lane::Top, filter).await.unwrap(), rows);
        }
        assert_eq!(source.source.calls.load(Ordering::Relaxed), 3);
    }

    #[tokio::test]
    async fn refreshes_patch_versions_at_the_ttl_boundary() {
        let seconds = Arc::new(AtomicU64::new(0));
        let source = CachedTierSource::with_clock(
            FakeSource::default(),
            Duration::from_secs(10),
            FakeClock {
                start: Instant::now(),
                seconds: seconds.clone(),
            },
        );

        let filter = TierFilter::default();
        let first = source.versions().await.unwrap();
        let rows = source.tier_list(Lane::Top, filter).await.unwrap();
        assert_eq!(rows[0].tier, first[0].id.to_string());
        seconds.store(9, Ordering::Relaxed);
        assert_eq!(source.versions().await.unwrap(), first);
        seconds.store(10, Ordering::Relaxed);
        let rows = source.tier_list(Lane::Top, filter).await.unwrap();
        let refreshed = source.versions().await.unwrap();
        assert_ne!(refreshed, first);
        assert_eq!(rows[0].tier, refreshed[0].id.to_string());
        assert_eq!(source.source.version_calls.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn source_errors_are_retried_and_success_is_cached() {
        let source = CachedTierSource::new(
            FakeSource {
                fail_first: true,
                ..FakeSource::default()
            },
            Duration::from_secs(60),
        );

        let filter = TierFilter::default();
        assert_eq!(
            source.tier_list(Lane::Aram, filter).await,
            Err(TierSourceError::Unavailable)
        );
        let entries = source.tier_list(Lane::Aram, filter).await.unwrap();
        assert_eq!(source.tier_list(Lane::Aram, filter).await.unwrap(), entries);
        assert_eq!(source.source.calls.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn tier_list_capacity_evicts_the_oldest_fetch_even_after_a_hit() {
        let seconds = Arc::new(AtomicU64::new(0));
        let source = CachedTierSource::with_clock(
            FakeSource::default(),
            Duration::from_secs(60),
            FakeClock {
                start: Instant::now(),
                seconds: seconds.clone(),
            },
        );
        let filter = |version_id| TierFilter {
            version_id: Some(version_id),
            ..TierFilter::default()
        };

        for id in 0..TIER_LIST_CAPACITY as u32 {
            seconds.store(u64::from(id), Ordering::Relaxed);
            source.tier_list(Lane::Top, filter(id)).await.unwrap();
        }
        let first = source.tier_list(Lane::Top, filter(0)).await.unwrap();
        assert_eq!(source.source.calls.load(Ordering::Relaxed), 32);

        seconds.store(32, Ordering::Relaxed);
        source.tier_list(Lane::Top, filter(32)).await.unwrap();
        {
            let entries = source.entries.lock().await;
            assert_eq!(entries.len(), 32);
            assert!(!entries.contains_key(&(Lane::Top, filter(0))));
        }
        assert_ne!(source.tier_list(Lane::Top, filter(0)).await.unwrap(), first);
    }

    #[test]
    fn bounded_cache_replaces_a_key_without_evicting_another() {
        let now = Instant::now();
        let mut entries = HashMap::new();
        for (key, value) in [(1, "first"), (2, "second"), (2, "updated")] {
            insert_bounded(
                &mut entries,
                key,
                CacheEntry {
                    fetched_at: now,
                    value,
                },
                2,
            );
        }
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[&1].value, "first");
        assert_eq!(entries[&2].value, "updated");
    }

    #[tokio::test]
    async fn zero_ttl_fetches_on_every_call() {
        let source = CachedTierSource::new(FakeSource::default(), Duration::ZERO);
        let filter = TierFilter::default();
        let first = source.tier_list(Lane::Support, filter).await.unwrap();
        assert_ne!(
            source.tier_list(Lane::Support, filter).await.unwrap(),
            first
        );
    }
}
