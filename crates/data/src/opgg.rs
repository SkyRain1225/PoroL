//! OP.GG mode statistics from the champion API and Mayhem web pages.
use std::{
    collections::{HashMap, VecDeque},
    hash::Hash,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use reqwest::{Client, StatusCode, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::sync::{Mutex, OnceCell};

#[path = "opgg_mayhem.rs"]
mod mayhem;
#[path = "opgg_modes.rs"]
mod modes;
pub use mayhem::{MayhemAugment, MayhemBuild, MayhemChampionRow, MayhemList};
pub use modes::{ModeBuild, ModeList, ModeQuery};

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const BASE: &str = "https://op.gg/ko/lol/modes";
// meta/champions is about 5MB uncompressed.
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ROWS: usize = 512;
const TTL: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid OP.GG page")]
    Invalid,
    #[error("OP.GG response exceeds size limit")]
    TooLarge,
    #[error("OP.GG returned HTTP {0}")]
    Status(u16),
    #[error("OP.GG client unavailable")]
    Unavailable,
    #[error("OP.GG request timed out")]
    Timeout,
    #[error("could not read OP.GG response")]
    Transport,
}
type Result<T> = std::result::Result<T, Error>;

fn transport(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport
    }
}

fn rsc(mut html: &str) -> Result<String> {
    let mut payload = String::new();
    while let Some((_, start)) = html.split_once("self.__next_f.push([1,") {
        let mut stream = serde_json::Deserializer::from_str(start).into_iter::<String>();
        let chunk = stream
            .next()
            .ok_or(Error::Invalid)?
            .map_err(|_| Error::Invalid)?;
        html = start[stream.byte_offset()..]
            .strip_prefix("])")
            .ok_or(Error::Invalid)?;
        payload.push_str(&chunk);
    }
    if payload.is_empty() {
        return Err(Error::Invalid);
    }
    Ok(payload)
}

// Decode just the marked JSON value. The following RSC records are unrelated.
fn marked<T: DeserializeOwned>(payload: &str, marker: &str, prefix: &str) -> Result<T> {
    let index = payload.find(marker).ok_or(Error::Invalid)? + prefix.len();
    serde_json::Deserializer::from_str(&payload[index..])
        .into_iter()
        .next()
        .ok_or(Error::Invalid)?
        .map_err(|_| Error::Invalid)
}

fn description(raw: &str) -> Result<String> {
    if raw.len() > 8192 {
        return Err(Error::Invalid);
    }
    let mut text = String::new();
    let mut rest = raw;
    while let Some((before, after)) = rest.split_once('<') {
        text.push_str(before);
        let Some((tag, tail)) = after.split_once('>') else {
            text.push('<');
            rest = after;
            break;
        };
        let name = tag.split(['/', ' ', '\t', '\n', '\r']).next().unwrap_or("");
        if name.eq_ignore_ascii_case("br") {
            text.push('\n');
        }
        rest = tail;
    }
    text.push_str(rest);
    Ok(text.trim().to_owned())
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaAugment {
    augment_id: u32,
    name: String,
    rarity: u8,
    icon: Option<String>,
    play: u32,
    pick_rate: f64,
    win_rate: f64,
    /// 평균 순위(total_place / play). 응답에 없으면 None.
    avg_place: Option<f64>,
    description: String,
}

type Pending<T> = OnceCell<Result<Arc<T>>>;

struct Entries<K, T> {
    ready: VecDeque<(K, Instant, Arc<T>)>,
    pending: HashMap<K, Weak<Pending<T>>>,
}

struct Cache<K, T> {
    entries: Mutex<Entries<K, T>>,
    capacity: usize,
    ttl: Duration,
}

impl<K: Clone + Eq + Hash, T> Cache<K, T> {
    fn new(capacity: usize) -> Self {
        Self::with_ttl(capacity, TTL)
    }

    fn with_ttl(capacity: usize, ttl: Duration) -> Self {
        Self {
            ttl,
            entries: Mutex::new(Entries {
                ready: VecDeque::new(),
                pending: HashMap::new(),
            }),
            capacity,
        }
    }

    async fn clear(&self) {
        let mut entries = self.entries.lock().await;
        entries.ready.clear();
        entries.pending.clear();
    }

    async fn discard(&self, value: &Arc<T>) {
        self.entries
            .lock()
            .await
            .ready
            .retain(|(_, _, cached)| !Arc::ptr_eq(cached, value));
    }

    async fn get(&self, key: K, fetch: impl Future<Output = Result<T>>) -> Result<Arc<T>> {
        let pending = {
            let mut entries = self.entries.lock().await;
            entries
                .ready
                .retain(|(_, time, _)| time.elapsed() < self.ttl);
            if let Some((_, _, value)) = entries.ready.iter().find(|(k, _, _)| *k == key) {
                return Ok(value.clone());
            }
            entries.pending.retain(|_, weak| weak.strong_count() > 0);
            if let Some(cell) = entries.pending.get(&key).and_then(Weak::upgrade) {
                cell
            } else {
                let cell = Arc::new(OnceCell::new());
                entries.pending.insert(key.clone(), Arc::downgrade(&cell));
                cell
            }
        };
        let result = pending
            .get_or_init(|| async { fetch.await.map(Arc::new) })
            .await;
        let mut entries = self.entries.lock().await;
        if entries
            .pending
            .get(&key)
            .is_some_and(|weak| weak.as_ptr() == Arc::as_ptr(&pending))
        {
            entries.pending.remove(&key);
            if let Ok(value) = result {
                if entries.ready.len() == self.capacity {
                    entries.ready.pop_front();
                }
                entries
                    .ready
                    .push_back((key, Instant::now(), value.clone()));
            }
        }
        result.clone()
    }
}

pub struct Opgg {
    client: Option<Client>,
    api: modes::api::ApiCache,
    mayhem_champions: Cache<Option<String>, MayhemList<MayhemChampionRow>>,
    mayhem_augments: Cache<Option<String>, MayhemList<MayhemAugment>>,
    mayhem_builds: mayhem::DetailCache<MayhemBuild>,
    mayhem_champion_augments: mayhem::DetailCache<Vec<MayhemAugment>>,
}

impl Default for Opgg {
    fn default() -> Self {
        Self {
            api: Default::default(),
            client: Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(Policy::none())
                .user_agent(USER_AGENT)
                .build()
                .ok(),
            mayhem_champions: Cache::new(4),
            mayhem_augments: Cache::new(4),
            mayhem_builds: Cache::new(16),
            mayhem_champion_augments: Cache::new(16),
        }
    }
}

impl Opgg {
    /// 앱을 다시 켠 것처럼 아수라장 통계 캐시(404 '없음' 포함)를 비운다.
    pub async fn clear_cache(&self) {
        self.mayhem_champions.clear().await;
        self.mayhem_augments.clear().await;
        self.mayhem_builds.clear().await;
        self.mayhem_champion_augments.clear().await;
    }

    async fn payload(&self, url: String) -> Result<String> {
        let body = self.response_body(url).await?;
        rsc(std::str::from_utf8(&body).map_err(|_| Error::Invalid)?)
    }

    async fn response_body(&self, url: String) -> Result<Vec<u8>> {
        let mut response = self
            .client
            .as_ref()
            .ok_or(Error::Unavailable)?
            .get(url)
            .send()
            .await
            .map_err(transport)?;
        if response.status() != StatusCode::OK {
            return Err(Error::Status(response.status().as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|len| len > MAX_BYTES as u64)
        {
            return Err(Error::TooLarge);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport)? {
            if chunk.len() > MAX_BYTES - body.len() {
                return Err(Error::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cache_shares_pending_requests_and_retries_errors() {
        let cache = Cache::new(1);
        let (first, joined) = tokio::join!(
            biased;
            cache.get(1, async {
                tokio::task::yield_now().await;
                Ok(10)
            }),
            cache.get(1, async { panic!("duplicate fetch") })
        );
        assert!(Arc::ptr_eq(&first.unwrap(), &joined.unwrap()));
        assert!(cache.get(2, async { Err(Error::Invalid) }).await.is_err());
        assert_eq!(*cache.get(2, async { Ok(20) }).await.unwrap(), 20);
        assert_eq!(*cache.get(1, async { Ok(30) }).await.unwrap(), 30);
    }

    #[test]
    fn requires_markers_and_sanitizes_descriptions() {
        assert!(rsc("<html></html>").is_err());
        assert_eq!(
            description("<font color='red'>A</font><BR/><magicDamage>B</magicDamage><br />C")
                .unwrap(),
            "A\nB\nC"
        );
    }
}
