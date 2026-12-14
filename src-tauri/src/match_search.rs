use std::{
    collections::HashMap,
    hash::Hash,
    time::{Duration, Instant},
};

use data::{
    fow_lp::{FowLp, FowLpGame},
    lolps_suggest::{LolpsSuggest, Suggestion, normalize_suggestion_query},
    opgg_games::{
        self, MostPlayed, OpggBuild, OpggGames, OpggPage, SeasonTier, SummonerSearch, normalize_riot_id,
    },
};
use serde::Serialize;
use tauri::State;
use tokio::sync::{Mutex, OnceCell, RwLock};

const SUMMONER_TTL: Duration = Duration::from_secs(600);
const SUGGESTION_TTL: Duration = Duration::from_secs(60);

type CacheEntries<K, V> = HashMap<K, (Instant, V)>;

struct Cache<K, V> {
    entries: Mutex<CacheEntries<K, V>>,
    ttl: Duration,
    capacity: usize,
}

impl<K: Clone + Eq + Hash, V: Clone> Cache<K, V> {
    fn new(ttl: Duration, capacity: usize) -> Self {
        Self {
            entries: Mutex::default(),
            ttl,
            capacity,
        }
    }

    async fn get(&self, key: &K) -> Option<V> {
        self.entries
            .lock()
            .await
            .get(key)
            .filter(|(fetched_at, _)| fetched_at.elapsed() < self.ttl)
            .map(|(_, value)| value.clone())
    }

    async fn insert(&self, key: K, value: V) -> V {
        let mut entries = self.entries.lock().await;
        if entries.len() >= self.capacity
            && !entries.contains_key(&key)
            && let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(key, _)| key.clone())
        {
            entries.remove(&oldest);
        }
        entries.insert(key, (Instant::now(), value.clone()));
        value
    }
}

type MostChampionsCache = Cache<(String, String, String), Vec<MostPlayed>>;

pub(crate) struct MatchSearchState {
    games: OnceCell<OpggGames>,
    fow: OnceCell<Option<FowLp>>,
    summoners: Cache<(String, String), SummonerSearch>,
    seasons: Cache<(String, String), Vec<SeasonTier>>,
    most_champions: RwLock<MostChampionsCache>,
    lolps: OnceCell<LolpsSuggest>,
    suggestions: Cache<String, Vec<Suggestion>>,
}

impl Default for MatchSearchState {
    fn default() -> Self {
        Self {
            games: OnceCell::new(),
            fow: OnceCell::new(),
            summoners: Cache::new(SUMMONER_TTL, 64),
            seasons: Cache::new(SUMMONER_TTL, 64),
            most_champions: RwLock::new(Cache::new(SUMMONER_TTL, 64)),
            lolps: OnceCell::new(),
            suggestions: Cache::new(SUGGESTION_TTL, 128),
        }
    }
}

#[tauri::command]
pub(crate) async fn search_summoner_suggest(
    state: State<'_, MatchSearchState>,
    query: String,
) -> Result<Vec<Suggestion>, String> {
    let query = normalize_suggestion_query(&query).map_err(|error| error.to_string())?;
    if let Some(suggestions) = state.suggestions.get(&query).await {
        return Ok(suggestions);
    }
    let client = state
        .lolps
        .get_or_try_init(|| async { LolpsSuggest::new() })
        .await
        .map_err(|error| error.to_string())?;
    let mut suggestions = client
        .suggest(&query)
        .await
        .map_err(|error| error.to_string())?;
    if !suggestions.is_empty()
        && let Ok(opgg) = state
            .games
            .get_or_try_init(|| async { OpggGames::new() })
            .await
    {
        client.enrich_suggestions(&mut suggestions, opgg).await;
    }
    Ok(state.suggestions.insert(query, suggestions).await)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum MatchSearchError {
    InvalidInput,
    NotFound,
    Network,
    Parse,
}

#[tauri::command]
pub(crate) async fn search_summoner(
    state: State<'_, MatchSearchState>,
    name: String,
    tag: String,
    refresh: Option<bool>,
) -> Result<SummonerSearch, MatchSearchError> {
    let (name, tag) = normalize_riot_id(&name, &tag)?;
    let key = (name.to_lowercase(), tag.clone());
    if refresh != Some(true) {
        if let Some(summoner) = state.summoners.get(&key).await {
            return Ok(summoner);
        }
    }
    let client = state
        .games
        .get_or_try_init(|| async { OpggGames::new() })
        .await?;
    if refresh == Some(true) {
        // 실패(액션 ID 변경 등)해도 조회만 다시 한다.
        let _ = client.renew(&name, &tag).await;
    }
    let (summoner, seasons) =
        tokio::join!(client.summoner(&name, &tag, refresh == Some(true)), async {
            if let Some(seasons) = state.seasons.get(&key).await {
                return Some(seasons);
            }
            let seasons = client.past_seasons(&name, &tag).await.ok()?;
            Some(state.seasons.insert(key.clone(), seasons).await)
        });
    if refresh == Some(true) {
        let mut most_champions = state.most_champions.write().await;
        most_champions
            .entries
            .get_mut()
            .retain(|(name, tag, _), _| name != &key.0 || tag != &key.1);
    }
    let mut summoner = summoner?;
    summoner.past_seasons = seasons.unwrap_or_default();
    Ok(state.summoners.insert(key, summoner).await)
}

#[tauri::command]
pub(crate) async fn search_most_champions(
    state: State<'_, MatchSearchState>,
    name: String,
    tag: String,
    game_type: String,
) -> Result<Vec<MostPlayed>, MatchSearchError> {
    let (name, tag) = normalize_riot_id(&name, &tag)?;
    let key = (name.to_lowercase(), tag.clone(), game_type.clone());
    // Invalidation waits for in-flight fetches so they cannot cache pre-refresh results afterward.
    let cache = state.most_champions.read().await;
    if let Some(champions) = cache.get(&key).await {
        return Ok(champions);
    }
    let client = state
        .games
        .get_or_try_init(|| async { OpggGames::new() })
        .await?;
    let champions = client.most_champions(&name, &tag, &game_type).await?;
    Ok(cache.insert(key, champions).await)
}

impl From<opgg_games::Error> for MatchSearchError {
    fn from(error: opgg_games::Error) -> Self {
        use opgg_games::Error;
        match error {
            Error::InvalidInput => Self::InvalidInput,
            Error::NotFound => Self::NotFound,
            Error::Parse | Error::TooLarge => Self::Parse,
            Error::Network(_) | Error::Status(_) => Self::Network,
        }
    }
}

#[tauri::command]
pub(crate) async fn search_opgg_games(
    state: State<'_, MatchSearchState>,
    name: String,
    tag: String,
    cursor: Option<String>,
    game_type: Option<String>,
) -> Result<OpggPage, MatchSearchError> {
    let client = state
        .games
        .get_or_try_init(|| async { OpggGames::new() })
        .await?;
    Ok(client
        .page(&name, &tag, cursor.as_deref(), game_type.as_deref())
        .await?)
}

#[tauri::command]
pub(crate) async fn search_opgg_build(
    state: State<'_, MatchSearchState>,
    name: String,
    tag: String,
    game_id: String,
    version: String,
    created_at: String,
    puuid: String,
) -> Result<Option<OpggBuild>, MatchSearchError> {
    let client = state
        .games
        .get_or_try_init(|| async { OpggGames::new() })
        .await?;
    Ok(client
        .build(&name, &tag, &game_id, &version, &created_at, &puuid)
        .await?)
}

#[tauri::command]
pub(crate) async fn search_fow_lp(
    state: State<'_, MatchSearchState>,
    name: String,
    tag: String,
) -> Result<Vec<FowLpGame>, MatchSearchError> {
    let Ok((name, tag)) = normalize_riot_id(&name, &tag) else {
        return Ok(Vec::new());
    };
    Ok(match state.fow.get_or_init(|| async { FowLp::new().ok() }).await {
        Some(client) => client.games(&name, &tag).await,
        None => Vec::new(),
    })
}

#[tauri::command]
pub(crate) async fn search_lp_history(
    state: State<'_, MatchSearchState>,
    name: String,
    tag: String,
    kind: String,
) -> Result<Vec<opgg_games::LpPoint>, MatchSearchError> {
    let client = state
        .games
        .get_or_try_init(|| async { OpggGames::new() })
        .await?;
    Ok(client.lp_history(&name, &tag, &kind).await?)
}

#[tauri::command]
pub(crate) async fn search_flex_rank(
    state: State<'_, MatchSearchState>,
    name: String,
    tag: String,
) -> Result<Option<opgg_games::FlexRank>, MatchSearchError> {
    let client = state
        .games
        .get_or_try_init(|| async { OpggGames::new() })
        .await?;
    Ok(client.flex_rank(&name, &tag).await?)
}
