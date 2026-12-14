use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use reqwest::{Client, RequestBuilder, StatusCode, Url, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::{CacheEntry, insert_bounded};

const BASE: &str = "https://lol-api-summoner.op.gg/api";
const BASE_V3: &str = "https://lol-api-summoner.op.gg/api/v3";
const RENEW_ACTION_PREMIUM: &str = "405a04669583947dc03eb8c7f367adf28c8f714e86";
const RENEW_ACTION: &str = "400c02bdfd8c90756a329b312a7455e73880ad43ec";
const BUILD_ACTION: &str = "7fa34d6e85fc74282e01ceccb10406ef2cc7efebc4";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MAX_BYTES: usize = 8 * 1024 * 1024;
const RANKED_SEASON_2026: &str = "33";
const TTL: Duration = Duration::from_secs(600);
const BUILD_CACHE_CAPACITY: usize = 64;
const MAX_BUILD_REFERENCE_STEPS: usize = 32;
const BUILD_IMAGE_PREFIX: &str = "https://opgg-static.akamaized.net/";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid match search input")]
    InvalidInput,
    #[error("summoner was not found")]
    NotFound,
    #[error("invalid OP.GG response")]
    Parse,
    #[error("OP.GG response exceeds size limit")]
    TooLarge,
    #[error("OP.GG returned HTTP {0}")]
    Status(StatusCode),
    #[error("OP.GG transport error")]
    Network(#[from] reqwest::Error),
}

type Result<T> = std::result::Result<T, Error>;

pub fn normalize_riot_id(name: &str, tag: &str) -> Result<(String, String)> {
    let (name, tag) = (name.trim(), tag.trim());
    let valid = |value: &str, max: usize| {
        (1..=max).contains(&value.chars().count())
            && !value
                .chars()
                .any(|character| character.is_control() || character == '#')
    };
    if !valid(name, 64) || !valid(tag, 16) {
        return Err(Error::InvalidInput);
    }
    Ok((name.to_owned(), tag.to_uppercase()))
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummonerSearch {
    pub profile: SummonerProfile,
    pub past_seasons: Vec<SeasonTier>,
    pub most_played: Vec<MostPlayed>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LpPoint {
    pub created_at: String,
    pub tier: String,
    pub division: Option<u8>,
    pub lp: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlexRank {
    pub tier: Option<String>,
    pub rank: Option<String>,
    pub league_points: Option<u32>,
    pub wins: u32,
    pub losses: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummonerProfile {
    pub game_name: String,
    pub tag_line: String,
    pub puuid: String,
    pub profile_icon_id: u32,
    pub summoner_level: u32,
    pub tier: Option<String>,
    pub rank: Option<String>,
    pub league_points: Option<u32>,
    pub wins: Option<u32>,
    pub losses: Option<u32>,
    /// op.gg's last refresh time (RFC 3339), if reported.
    pub updated_at: Option<String>,
}

/// Solo-queue ranks for a finished season, e.g. `S14-2`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonTier {
    pub season: String,
    pub tier: String,
    pub rank: String,
    pub lp: Option<u32>,
    pub high_rank: Option<SeasonRank>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeasonRank {
    pub tier: String,
    pub rank: String,
    pub lp: Option<u32>,
}

fn season_label(number: u32, split: Option<u32>) -> String {
    match split {
        Some(split) => format!("S{number}-{split}"),
        None => format!("S{number}"),
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MostPlayed {
    #[serde(rename(deserialize = "id"))]
    pub champion_id: u32,
    #[serde(rename(deserialize = "play"))]
    pub counts: u32,
    #[serde(rename(deserialize = "win"))]
    pub wins: u32,
    #[serde(rename(deserialize = "lose"))]
    pub losses: u32,
    #[serde(rename(deserialize = "kill"))]
    pub kills: u32,
    #[serde(rename(deserialize = "death"))]
    pub deaths: u32,
    #[serde(rename(deserialize = "assist"))]
    pub assists: u32,
    #[serde(default)]
    pub cs: u32,
    #[serde(default, alias = "game_length_second")]
    pub game_length_second: u32,
}

#[derive(Clone)]
struct Identity {
    id: String,
    base: &'static str,
    profile: SummonerProfile,
}

impl Identity {
    fn from_lookup(body: &Value, key: &(String, String)) -> Result<Self> {
        let rows = body["data"].as_array().ok_or(Error::Parse)?;
        let row = rows
            .iter()
            .find(|row| {
                row["game_name"]
                    .as_str()
                    .is_some_and(|name| name.to_lowercase() == key.0)
                    && row["tagline"]
                        .as_str()
                        .is_some_and(|tag| tag.to_lowercase() == key.1)
            })
            .ok_or(Error::NotFound)?;
        let puuid = row["puuid"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(Error::Parse)?;
        // 신규 계정은 summoner_id가 null이다. 그때는 v3 경로에 puuid를 쓴다.
        let (id, base) = match &row["summoner_id"] {
            Value::String(id) if !id.is_empty() => (id.clone(), BASE),
            Value::Number(id) if id.is_u64() => (id.to_string(), BASE),
            _ => (puuid.to_owned(), BASE_V3),
        };
        let solo = &row["solo_tier_info"];
        let tier = solo["tier"]
            .as_str()
            .map(str::trim)
            .filter(|tier| !tier.is_empty() && !tier.eq_ignore_ascii_case("UNRANKED"))
            .map(str::to_ascii_uppercase);
        let rank = tier
            .as_deref()
            .and_then(|tier| division(tier, &solo["division"]))
            .map(str::to_owned);
        let league_points = tier
            .as_ref()
            .and_then(|_| u32::try_from(solo["lp"].as_u64()?).ok());
        let profile_icon_id = icon_id(row["profile_image_url"].as_str());
        Ok(Self {
            base,
            id,
            profile: SummonerProfile {
                game_name: row["game_name"].as_str().ok_or(Error::Parse)?.to_owned(),
                tag_line: row["tagline"].as_str().ok_or(Error::Parse)?.to_owned(),
                puuid: puuid.to_owned(),
                profile_icon_id,
                summoner_level: row["level"]
                    .as_u64()
                    .and_then(|n| n.try_into().ok())
                    .unwrap_or_default(),
                tier,
                rank,
                league_points,
                wins: None,
                losses: None,
                updated_at: row["updated_at"].as_str().map(str::to_owned),
            },
        })
    }
}

struct CachedIdentity {
    key: (String, String),
    fetched: Instant,
    identity: Identity,
}

type BuildCache = HashMap<(String, String), CacheEntry<OpggBuild>>;

pub struct OpggGames {
    client: Client,
    identities: Mutex<VecDeque<CachedIdentity>>,
    builds: Mutex<BuildCache>,
}

impl OpggGames {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(Policy::none())
            .user_agent(USER_AGENT)
            .build()?;
        Ok(Self {
            client,
            identities: Mutex::default(),
            builds: Mutex::default(),
        })
    }

    async fn body(&self, request: RequestBuilder) -> Result<Vec<u8>> {
        let mut response = request.send().await?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Err(Error::NotFound),
            status => return Err(Error::Status(status)),
        }
        if response
            .content_length()
            .is_some_and(|size| size > MAX_BYTES as u64)
        {
            return Err(Error::TooLarge);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if chunk.len() > MAX_BYTES - body.len() {
                return Err(Error::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    async fn json(&self, request: RequestBuilder) -> Result<Value> {
        serde_json::from_slice(&self.body(request).await?).map_err(|_| Error::Parse)
    }

    pub async fn past_seasons(&self, name: &str, tag: &str) -> Result<Vec<SeasonTier>> {
        let (name, tag) = normalize_riot_id(name, tag)?;
        let url = summoner_page_url(&name, &tag)?;
        Ok(parse_past_seasons(&self.body(self.client.get(url)).await?))
    }

    pub async fn lp_history(&self, name: &str, tag: &str, kind: &str) -> Result<Vec<LpPoint>> {
        if !matches!(kind, "DAY" | "WEEK" | "MONTH") {
            return Err(Error::InvalidInput);
        }
        let identity = self.resolve(name, tag, false).await?;
        let mut url = Url::parse(identity.base).map_err(|_| Error::Parse)?;
        url.path_segments_mut().map_err(|_| Error::Parse)?.extend([
            "kr",
            "summoners",
            &identity.id,
            "lp-histories",
        ]);
        let request = self
            .client
            .get(url)
            .query(&[("lp_history_type", kind), ("hl", "ko_KR")]);
        let body = self.json(request).await?;
        let items = body.get("data").and_then(Value::as_array).ok_or(Error::Parse)?;
        Ok(items
            .iter()
            .filter_map(|item| {
                let info = item.get("tier_info")?;
                Some(LpPoint {
                    created_at: item.get("created_at")?.as_str()?.to_owned(),
                    tier: info.get("tier")?.as_str()?.to_owned(),
                    division: info.get("division").and_then(Value::as_u64).map(|d| d as u8),
                    lp: info.get("lp").and_then(Value::as_u64).unwrap_or(0) as u32,
                })
            })
            .collect())
    }

    pub async fn flex_rank(&self, name: &str, tag: &str) -> Result<Option<FlexRank>> {
        let identity = self.resolve(name, tag, false).await?;
        let mut url = Url::parse(identity.base).map_err(|_| Error::Parse)?;
        url.path_segments_mut().map_err(|_| Error::Parse)?.extend([
            "kr",
            "summoners",
            &identity.id,
            "summary",
        ]);
        let body = self.json(self.client.get(url).query(&[("hl", "ko_KR")])).await?;
        let stats = body["data"]["summoner"]["league_stats"]
            .as_array()
            .ok_or(Error::Parse)?;
        let Some(flex) = stats.iter().find(|s| s["game_type"] == "FLEXRANKED") else {
            return Ok(None);
        };
        let info = &flex["tier_info"];
        let tier = info["tier"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("UNRANKED"))
            .map(str::to_ascii_uppercase);
        let rank = tier
            .as_deref()
            .and_then(|t| division(t, &info["division"]))
            .map(str::to_owned);
        let count = |key: &str| flex[key].as_u64().unwrap_or(0) as u32;
        let (wins, losses) = (count("win"), count("lose"));
        if tier.is_none() && wins + losses == 0 {
            return Ok(None);
        }
        Ok(Some(FlexRank {
            league_points: tier.as_ref().and_then(|_| info["lp"].as_u64()).map(|n| n as u32),
            tier,
            rank,
            wins,
            losses,
        }))
    }

    async fn resolve(&self, name: &str, tag: &str, refresh: bool) -> Result<Identity> {
        let (name, tag) = normalize_riot_id(name, tag)?;
        let key = (name.to_lowercase(), tag.to_lowercase());
        if !refresh {
            let entries = self.identities.lock().await;
            if let Some(entry) = entries
                .iter()
                .find(|e| e.key == key && e.fetched.elapsed() < TTL)
            {
                return Ok(entry.identity.clone());
            }
        }
        let request = self.client.get(format!("{BASE}/v3/kr/summoners")).query(&[
            ("riot_id", format!("{name}#{tag}").as_str()),
            ("hl", "ko_KR"),
        ]);
        let body = self.json(request).await?;
        let identity = Identity::from_lookup(&body, &key)?;
        let mut entries = self.identities.lock().await;
        entries.retain(|e| e.key != key && e.fetched.elapsed() < TTL);
        if entries.len() >= 100 {
            entries.pop_front();
        }
        entries.push_back(CachedIdentity {
            key,
            fetched: Instant::now(),
            identity: identity.clone(),
        });
        Ok(identity)
    }

    pub(crate) async fn profile(&self, name: &str, tag: &str) -> Result<SummonerProfile> {
        Ok(self.resolve(name, tag, false).await?.profile)
    }

    pub async fn summoner(&self, name: &str, tag: &str, refresh: bool) -> Result<SummonerSearch> {
        let identity = self.resolve(name, tag, refresh).await?;
        let body = self.most_champions_body(&identity, "SOLORANKED").await;
        let mut profile = identity.profile;
        let most_played = match body {
            Ok(body) => parse_most(body, Some(&mut profile))?,
            Err(Error::NotFound) => Vec::new(),
            Err(error) => return Err(error),
        };
        Ok(SummonerSearch {
            profile,
            past_seasons: Vec::new(),
            most_played,
        })
    }

    pub async fn most_champions(
        &self,
        name: &str,
        tag: &str,
        game_type: &str,
    ) -> Result<Vec<MostPlayed>> {
        // RANKED는 솔로+자유 랭크 합산(op.gg 값 그대로).
        if !matches!(game_type, "RANKED" | "SOLORANKED" | "FLEXRANKED") {
            return Err(Error::InvalidInput);
        }
        let body = match self.resolve(name, tag, false).await {
            Ok(identity) => self.most_champions_body(&identity, game_type).await,
            Err(error) => Err(error),
        };
        match body {
            Ok(body) => parse_most(body, None),
            Err(Error::NotFound) => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    async fn most_champions_body(&self, identity: &Identity, game_type: &str) -> Result<Value> {
        let mut url = Url::parse(identity.base).map_err(|_| Error::Parse)?;
        url.path_segments_mut().map_err(|_| Error::Parse)?.extend([
            "kr",
            "summoners",
            &identity.id,
            "most-champions",
            "rank",
        ]);
        self.json(self.client.get(url).query(&[
            ("game_type", game_type),
            ("season_id", RANKED_SEASON_2026),
            ("hl", "ko_KR"),
        ]))
        .await
    }

    /// op.gg 전적 갱신(Next.js 서버 액션). 액션 ID는 op.gg 배포로 바뀔 수 있어 실패해도 호출부는 조회만 다시 한다.
    /// 갱신 요청을 보낸 뒤 `updated_at`이 바뀔 때까지 잠시 기다린다. 요청이 실패하면 Err.
    pub async fn renew(&self, name: &str, tag: &str) -> Result<()> {
        let (name, tag) = normalize_riot_id(name, tag)?;
        let before = self.resolve(&name, &tag, false).await?.profile;
        let url = summoner_page_url(&name, &tag)?;
        let plain = json!([{ "region": "kr", "puuid": before.puuid }]).to_string();
        let premium =
            json!([{ "region": "kr", "puuid": before.puuid, "isPremiumPrimary": false }])
                .to_string();
        // 405a: 갱신 시작, 400c: 진행 상태 조회(브라우저가 1초 간격으로 부르다 끝나면 화면을 새로고침한다).
        self.body(self.server_action(&url, RENEW_ACTION_PREMIUM, premium))
            .await?;
        let mut done = false;
        for _ in 0..20 {
            let Ok(bytes) = self
                .body(self.server_action(&url, RENEW_ACTION, plain.clone()))
                .await
            else {
                break;
            };
            let text = String::from_utf8_lossy(&bytes);
            if text.contains("\"status\"") && !text.contains("\"RENEWING\"") {
                done = true;
                break;
            }
            let delay = text
                .split("\"delay\":")
                .nth(1)
                .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(1000)
                .clamp(500, 3000);
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        if !done {
            // 상태 응답을 못 읽으면 updated_at이 바뀔 때까지 잠시 확인한다.
            for _ in 0..3 {
                let now = self.resolve(&name, &tag, true).await?.profile;
                if now.updated_at != before.updated_at {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(1200)).await;
            }
        }
        Ok(())
    }

    fn server_action(&self, url: &Url, id: &'static str, payload: String) -> RequestBuilder {
        self.client
            .post(url.clone())
            .header("Accept", "text/x-component")
            .header("Content-Type", "text/plain;charset=UTF-8")
            .header("Next-Action", id)
            .header("Origin", "https://op.gg")
            .header("Referer", url.as_str())
            .body(payload)
    }

    pub async fn build(
        &self,
        name: &str,
        tag: &str,
        game_id: &str,
        version: &str,
        created_at: &str,
        puuid: &str,
    ) -> Result<Option<OpggBuild>> {
        let (name, tag) = normalize_riot_id(name, tag)?;
        for (value, max) in [
            (game_id, 128),
            (version, 32),
            (created_at, 128),
            (puuid, 128),
        ] {
            if value.len() > max || value.trim().is_empty() || value.chars().any(char::is_control) {
                return Err(Error::InvalidInput);
            }
        }

        let key = (game_id.to_owned(), puuid.to_owned());
        if let Some(entry) = self.builds.lock().await.get(&key)
            && entry.fetched_at.elapsed() < TTL
        {
            return Ok(Some(entry.value.clone()));
        }

        let url = summoner_page_url(&name, &tag)?;
        let payload = json!([{
            "region": "kr",
            "game_id": game_id,
            "version": version,
            "puuid": puuid,
            "created_at": created_at,
            "locale": "ko_KR"
        }])
        .to_string();
        let response = self
            .body(self.server_action(&url, BUILD_ACTION, payload))
            .await?;
        let build = parse_build(&response)?;
        if let Some(build) = &build {
            insert_bounded(
                &mut *self.builds.lock().await,
                key,
                CacheEntry {
                    fetched_at: Instant::now(),
                    value: build.clone(),
                },
                BUILD_CACHE_CAPACITY,
            );
        }
        Ok(build)
    }

    pub async fn page(
        &self,
        name: &str,
        tag: &str,
        cursor: Option<&str>,
        game_type: Option<&str>,
    ) -> Result<OpggPage> {
        let game_type = game_type.unwrap_or("total");
        if !GAME_TYPES.contains(&game_type) {
            return Err(Error::InvalidInput);
        }
        if cursor.is_some_and(|s| s.is_empty() || s.len() > 128 || s.chars().any(char::is_control))
        {
            return Err(Error::InvalidInput);
        }
        let identity = self.resolve(name, tag, false).await?;
        let mut url = Url::parse(identity.base).map_err(|_| Error::Parse)?;
        url.path_segments_mut().map_err(|_| Error::Parse)?.extend([
            "kr",
            "summoners",
            &identity.id,
            "games",
        ]);
        // 큐를 고르면 OP.GG가 게임 없이 다음 커서만 주기도 해서(아레나) 몇 번은 이어서 묻는다
        let mut cursor = cursor.map(str::to_owned);
        let mut follows = 0;
        loop {
            let mut request = self.client.get(url.clone()).query(&[
                ("limit", "20"),
                ("hl", "ko_KR"),
                ("game_type", game_type),
            ]);
            if let Some(cursor) = &cursor {
                request = request.query(&[("ended_at", cursor)]);
            }
            let page = parse_page(
                self.json(request).await?,
                &identity.profile.puuid,
                cursor.as_deref(),
            )?;
            if !page.games.is_empty() || page.next_cursor.is_none() || follows == 3 {
                return Ok(page);
            }
            follows += 1;
            cursor = page.next_cursor;
        }
    }
}

/// 전적 목록에서 고를 수 있는 OP.GG `game_type` 값.
const GAME_TYPES: [&str; 6] = [
    "total",
    "SOLORANKED",
    "FLEXRANKED",
    "NORMAL",
    "ARAM",
    "ARENA",
];

fn summoner_page_url(name: &str, tag: &str) -> Result<Url> {
    let mut url = Url::parse("https://op.gg/ko/lol/summoners/kr").map_err(|_| Error::Parse)?;
    url.path_segments_mut()
        .map_err(|_| Error::Parse)?
        .push(&format!("{name}-{tag}"));
    Ok(url)
}

fn division(tier: &str, value: &Value) -> Option<&'static str> {
    if matches!(tier, "MASTER" | "GRANDMASTER" | "CHALLENGER") {
        return Some("");
    }
    match value.as_u64()? {
        1 => Some("I"),
        2 => Some("II"),
        3 => Some("III"),
        4 => Some("IV"),
        5 => Some("V"),
        _ => None,
    }
}

fn parse_most(body: Value, profile: Option<&mut SummonerProfile>) -> Result<Vec<MostPlayed>> {
    #[derive(Deserialize)]
    struct Row {
        #[serde(flatten)]
        champion: MostPlayed,
        #[serde(default)]
        minion_kill: u32,
        #[serde(default)]
        neutral_minion_kill: u32,
    }
    #[derive(Deserialize)]
    struct Stats {
        win: Option<u32>,
        lose: Option<u32>,
        champion_stats: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Response {
        data: Option<Stats>,
    }
    let data = body.get("data").ok_or(Error::Parse)?;
    if data.as_array().is_some_and(Vec::is_empty) {
        return Ok(Vec::new());
    }
    let mut body = body;
    // v3 경로는 champion_stats 대신 my_champion_stats를 주고, KDA가 basic 안에 있으며 id 0은 전체 합계다.
    if let Some(data) = body["data"].as_object_mut() {
        if !data.contains_key("champion_stats") {
            if let Some(rows) = data.remove("my_champion_stats").and_then(|v| match v {
                Value::Array(rows) => Some(rows),
                _ => None,
            }) {
                let rows = rows
                    .into_iter()
                    .filter(|row| row["id"].as_u64().is_some_and(|id| id != 0))
                    .map(|row| {
                        json!({
                            "id": row["id"], "play": row["play"], "win": row["win"], "lose": row["lose"],
                            "kill": row["basic"]["kill"], "death": row["basic"]["death"], "assist": row["basic"]["assist"],
                            "game_length_second": row["game_second"].as_u64().unwrap_or_default(),
                            "minion_kill": row["basic"]["cs"].as_u64().unwrap_or_default(),
                            "neutral_minion_kill": row["extend"]["neutral_cs"].as_u64().unwrap_or_default(),
                        })
                    })
                    .collect();
                data.insert("champion_stats".into(), Value::Array(rows));
            }
        }
    }
    let response: Response = serde_json::from_value(body).map_err(|_| Error::Parse)?;
    let Some(stats) = response.data else {
        return Ok(Vec::new());
    };
    if let Some(profile) = profile {
        profile.wins = stats.win;
        profile.losses = stats.lose;
    }
    let mut champions: Vec<_> = stats
        .champion_stats
        .into_iter()
        .filter(|row| row.champion.counts > 0)
        .map(|row| MostPlayed {
            cs: row.minion_kill.saturating_add(row.neutral_minion_kill),
            ..row.champion
        })
        .collect();
    champions.sort_by_key(|champion| (std::cmp::Reverse(champion.counts), champion.champion_id));
    Ok(champions)
}

fn parse_past_seasons(html: &[u8]) -> Vec<SeasonTier> {
    let html = String::from_utf8_lossy(html);
    // Both solo and flex tables have season rows. Their queue metadata follows the array.
    let Some((before, _)) =
        html.split_once(r#",\"queueType\":\"TOTAL\",\"gameType\":{\"game_type\":\"SOLORANKED\""#)
    else {
        return Vec::new();
    };
    let Some((_, array)) = before.rsplit_once(r#"\"data\":"#) else {
        return Vec::new();
    };
    let Ok(rows) = serde_json::from_str::<Vec<Value>>(&array.replace(r#"\""#, "\"")) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let season = row["season"].as_str()?.trim().strip_prefix('S')?;
            let (number, split) = match season.split_once(" S") {
                Some((number, split)) => (number, Some(split.parse().ok()?)),
                None => (season, None),
            };
            let number: u32 = number.parse().ok()?;
            let entries = &row["rank_entries"];
            let SeasonRank { tier, rank, lp } = season_rank(&entries["rank_info"])?;
            Some(SeasonTier {
                season: season_label(number.checked_sub(2010).unwrap_or(number), split),
                tier,
                rank,
                lp,
                high_rank: season_rank(&entries["high_rank_info"]),
            })
        })
        .collect()
}

fn season_rank(info: &Value) -> Option<SeasonRank> {
    let tier = info["value"].as_str()?.to_ascii_uppercase();
    if tier.is_empty() || tier == "UNRANKED" {
        return None;
    }
    let rank = division(&tier, &info["division"])?;
    Some(SeasonRank {
        tier,
        rank: rank.to_owned(),
        lp: info["lp"]
            .as_u64()
            .or_else(|| info["lp"].as_str().and_then(|lp| lp.trim().replace(',', "").parse().ok()))
            .and_then(|lp| u32::try_from(lp).ok()),
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpggPage {
    games: Vec<OpggGame>,
    next_cursor: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpggGame {
    game_id: String,
    created_at: i64,
    created_at_raw: String,
    version: String,
    length_seconds: u32,
    queue_id: Option<u32>,
    win: Option<bool>,
    remake: bool,
    average_tier: Option<String>,
    average_tier_division: Option<u8>,
    me: OpggPlayer,
    players: Vec<OpggPlayer>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpggPlayer {
    game_name: String,
    tag_line: String,
    puuid: String,
    profile_icon_id: u32,
    summoner_level: Option<u32>,
    champion_id: u32,
    level: Option<u32>,
    team_key: String,
    placement: Option<u8>,
    augments: Vec<u32>,
    position: Option<String>,
    items: [u32; 7],
    spells: Vec<u32>,
    rune_keystone: Option<u32>,
    rune_primary: Option<u32>,
    rune_secondary: Option<u32>,
    kills: u32,
    deaths: u32,
    assists: u32,
    cs: u32,
    cs_available: bool,
    win: Option<bool>,
    lane_score: Option<u32>,
    total_damage_dealt_to_champions: Option<u32>,
    total_damage_taken: Option<u32>,
    gold_earned: Option<u32>,
    ward_place: Option<u32>,
    ward_kill: Option<u32>,
    vision_wards_bought_in_game: Option<u32>,
    op_score: Option<f64>,
    op_score_rank: Option<u32>,
    largest_multi_kill: Option<u32>,
    is_opscore_max_in_team: Option<bool>,
    keyword: Option<String>,
    lp_change: Option<i32>,
    tier: Option<String>,
    tier_division: Option<u8>,
}

#[derive(Deserialize)]
struct Page {
    data: Vec<Game>,
    meta: Option<PageMeta>,
}

#[derive(Deserialize)]
struct PageMeta {
    last_game_created_at: Option<String>,
}

#[derive(Deserialize)]
struct Game {
    id: String,
    created_at: String,
    #[serde(default)]
    meta_version: String,
    game_length_second: u32,
    queue_id: Option<u32>,
    is_opscore_active: Option<bool>,
    is_remake: Option<bool>,
    #[serde(default)]
    average_tier_info: Option<TierInfo>,
    participants: Vec<Participant>,
}

#[derive(Deserialize)]
struct Participant {
    summoner: Option<Summoner>,
    champion_id: u32,
    team_key: String,
    position: Option<String>,
    items: Option<Vec<Option<u32>>>,
    trinket_item: Option<u32>,
    spells: Option<Vec<u32>>,
    rune: Option<Runes>,
    stats: Stats,
    tier_diff: Option<TierDiff>,
    tier_info: Option<TierInfo>,
}

// 아이콘 주소(.../profileIcon{ID}.jpg)에서 ID만 꺼낸다. 없으면 0.
fn icon_id(url: Option<&str>) -> u32 {
    url.and_then(|url| Url::parse(url).ok())
        .and_then(|url| {
            url.path()
                .rsplit('/')
                .next()?
                .strip_prefix("profileIcon")?
                .split_once('.')?
                .0
                .parse()
                .ok()
        })
        .unwrap_or_default()
}

#[derive(Default, Deserialize)]
struct Summoner {
    game_name: Option<String>,
    tagline: Option<String>,
    puuid: Option<String>,
    profile_image_url: Option<String>,
    // 소환사 레벨. 없거나 모양이 달라도 전적은 그대로 읽는다.
    #[serde(default)]
    level: serde_json::Value,
}

#[derive(Default, Deserialize)]
struct Runes {
    primary_page_id: Option<u32>,
    primary_rune_id: Option<u32>,
    secondary_page_id: Option<u32>,
}

#[derive(Deserialize)]
struct Stats {
    #[serde(default)]
    subteam_placement: Option<u8>,
    #[serde(default)]
    player_augment1: Option<u32>,
    #[serde(default)]
    player_augment2: Option<u32>,
    #[serde(default)]
    player_augment3: Option<u32>,
    #[serde(default)]
    player_augment4: Option<u32>,
    #[serde(default)]
    player_augment5: Option<u32>,
    #[serde(default)]
    player_augment6: Option<u32>,
    champion_level: Option<u32>,
    kill: u32,
    death: u32,
    assist: u32,
    minion_kill: Option<u32>,
    neutral_minion_kill: Option<u32>,
    result: Option<String>,
    lane_score: Option<u32>,
    total_damage_dealt_to_champions: Option<u32>,
    total_damage_taken: Option<u32>,
    gold_earned: Option<u32>,
    ward_place: Option<u32>,
    ward_kill: Option<u32>,
    vision_wards_bought_in_game: Option<u32>,
    op_score: Option<f64>,
    op_score_rank: Option<u32>,
    largest_multi_kill: Option<u32>,
    is_opscore_max_in_team: Option<bool>,
    keyword: Option<String>,
}

#[derive(Deserialize)]
struct TierDiff {
    lp_change: Option<i32>,
}

#[derive(Deserialize)]
struct TierInfo {
    tier: Option<String>,
    // 형식이 달라져도 전적 전체가 실패하지 않도록 값으로 받는다.
    #[serde(default)]
    division: Value,
}

impl From<Participant> for OpggPlayer {
    fn from(p: Participant) -> Self {
        let mut items = [0; 7];
        for (slot, id) in items[..6].iter_mut().zip(p.items.unwrap_or_default()) {
            *slot = id.unwrap_or_default();
        }
        items[6] = p.trinket_item.unwrap_or_default();
        let summoner = p.summoner.unwrap_or_default();
        let rune = p.rune.unwrap_or_default();
        Self {
            game_name: summoner.game_name.unwrap_or_default(),
            tag_line: summoner.tagline.unwrap_or_default(),
            puuid: summoner.puuid.unwrap_or_default(),
            profile_icon_id: icon_id(summoner.profile_image_url.as_deref()),
            summoner_level: summoner.level.as_u64().and_then(|n| u32::try_from(n).ok()),
            champion_id: p.champion_id,
            level: p.stats.champion_level,
            team_key: p.team_key,
            placement: p.stats.subteam_placement.filter(|&placement| placement != 0),
            augments: [
                p.stats.player_augment1,
                p.stats.player_augment2,
                p.stats.player_augment3,
                p.stats.player_augment4,
                p.stats.player_augment5,
                p.stats.player_augment6,
            ]
            .into_iter()
            .flatten()
            .filter(|&id| id != 0)
            .collect(),
            position: p.position,
            items,
            spells: p.spells.unwrap_or_default(),
            rune_keystone: rune.primary_rune_id,
            rune_primary: rune.primary_page_id,
            rune_secondary: rune.secondary_page_id,
            kills: p.stats.kill,
            deaths: p.stats.death,
            assists: p.stats.assist,
            cs: p
                .stats
                .minion_kill
                .unwrap_or_default()
                .saturating_add(p.stats.neutral_minion_kill.unwrap_or_default()),
            cs_available: p.stats.minion_kill.is_some() || p.stats.neutral_minion_kill.is_some(),
            win: match p.stats.result.as_deref() {
                Some("WIN") => Some(true),
                Some("LOSE") => Some(false),
                _ => None,
            },
            lane_score: p.stats.lane_score,
            total_damage_dealt_to_champions: p.stats.total_damage_dealt_to_champions,
            total_damage_taken: p.stats.total_damage_taken,
            gold_earned: p.stats.gold_earned,
            ward_place: p.stats.ward_place,
            ward_kill: p.stats.ward_kill,
            vision_wards_bought_in_game: p.stats.vision_wards_bought_in_game,
            op_score: p.stats.op_score,
            op_score_rank: p.stats.op_score_rank,
            largest_multi_kill: p.stats.largest_multi_kill,
            is_opscore_max_in_team: p.stats.is_opscore_max_in_team,
            keyword: p.stats.keyword,
            lp_change: p.tier_diff.and_then(|diff| diff.lp_change),
            tier_division: p.tier_info.as_ref().and_then(|info| info.division.as_u64()).map(|d| d as u8),
            tier: p.tier_info.and_then(|info| info.tier),
        }
    }
}

// OP.GG sends RFC 3339 local timestamps, including the numeric timezone offset.
fn timestamp_ms(value: &str) -> Option<i64> {
    let (date, time) = value.split_once('T')?;
    fn fields<const N: usize>(
        value: &str,
        separator: char,
        widths: [usize; N],
    ) -> Option<[i64; N]> {
        let mut parts = value.split(separator);
        let mut numbers = [0; N];
        for (n, width) in numbers.iter_mut().zip(widths) {
            let part = parts.next()?;
            if part.len() != width || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *n = part.parse().ok()?;
        }
        parts.next().is_none().then_some(numbers)
    }
    let [year, month, day] = fields(date, '-', [4, 2, 2])?;
    let (time, offset) = if let Some(time) = time.strip_suffix('Z') {
        (time, 0)
    } else {
        let index = time.find(['+', '-'])?;
        let (time, zone) = time.split_at(index);
        let [hours, minutes] = fields(&zone[1..], ':', [2, 2])?;
        if hours > 23 || minutes > 59 {
            return None;
        }
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        (time, sign * (hours * 3600 + minutes * 60))
    };
    let (time, fraction) = time
        .split_once('.')
        .map_or((time, None), |(t, f)| (t, Some(f)));
    let [hour, minute, second] = fields(time, ':', [2, 2, 2])?;
    let mut millis = 0;
    if let Some(f) = fraction {
        if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        for (b, scale) in f.bytes().zip([100, 10, 1]) {
            millis += i64::from(b - b'0') * scale;
        }
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let months = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if year == 0
        || !(1..=12).contains(&month)
        || !(1..=months[month as usize - 1]).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let leap_days_before = |y: i64| (y - 1) / 4 - (y - 1) / 100 + (y - 1) / 400;
    let days = 365 * (year - 1970) + leap_days_before(year) - leap_days_before(1970)
        + months[..month as usize - 1].iter().sum::<i64>()
        + day
        - 1;
    Some((days * 86400 + hour * 3600 + minute * 60 + second - offset) * 1000 + millis)
}

fn parse_page(body: Value, puuid: &str, cursor: Option<&str>) -> Result<OpggPage> {
    let page: Page = serde_json::from_value(body).map_err(|_| Error::Parse)?;
    let mut games = Vec::with_capacity(page.data.len());
    for game in page.data {
        let index = game
            .participants
            .iter()
            .position(|p| p.summoner.as_ref().and_then(|s| s.puuid.as_deref()) == Some(puuid))
            .ok_or(Error::Parse)?;
        // 다시하기 판도 참가자 결과는 UNKNOWN으로 와서 게임의 is_remake를 함께 본다
        let remake = game.is_remake == Some(true)
            || game.participants[index].stats.result.as_deref() == Some("REMAKE");
        let mut players: Vec<_> = game
            .participants
            .into_iter()
            .map(OpggPlayer::from)
            .collect();
        // OP 스코어를 내지 않는 판의 팀 1등 표시는 쓰지 않는다
        if game.is_opscore_active == Some(false) {
            for player in &mut players {
                player.is_opscore_max_in_team = None;
            }
        }
        games.push(OpggGame {
            game_id: game.id,
            created_at: timestamp_ms(&game.created_at).ok_or(Error::Parse)?,
            created_at_raw: game.created_at,
            version: game.meta_version,
            length_seconds: game.game_length_second,
            queue_id: game.queue_id,
            win: players[index].win,
            remake,
            average_tier_division: game
                .average_tier_info
                .as_ref()
                .and_then(|info| info.division.as_u64())
                .map(|d| d as u8),
            average_tier: game.average_tier_info.and_then(|info| info.tier),
            me: players[index].clone(),
            players,
        });
    }
    let next_cursor = page
        .meta
        .and_then(|meta| meta.last_game_created_at)
        .filter(|next| !next.is_empty() && Some(next.as_str()) != cursor);
    Ok(OpggPage { games, next_cursor })
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpggBuild {
    items: Vec<BuildItemGroup>,
    skill_order: Vec<String>,
    skills: Vec<BuildSkill>,
    runes: BuildRunes,
}

#[derive(Clone, Debug, Serialize)]
struct BuildItemGroup {
    minute: String,
    events: Vec<BuildItemEvent>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BuildItemEvent {
    item_id: u32,
    amount: u32,
    sold: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BuildSkill {
    key: String,
    image_url: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BuildRunes {
    primary_style_id: u32,
    sub_style_id: u32,
    main: Vec<Vec<BuildRune>>,
    sub: Vec<Vec<BuildRune>>,
    shards: Vec<Vec<BuildRune>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BuildRune {
    id: u32,
    image_url: String,
    active: bool,
}

fn parse_build(body: &[u8]) -> Result<Option<OpggBuild>> {
    let row = body
        .split(|&byte| byte == b'\n')
        .find_map(|line| line.strip_prefix(b"1:"))
        .ok_or(Error::Parse)?;
    let root: Value = serde_json::from_slice(row).map_err(|_| Error::Parse)?;
    if root.is_null() {
        return Ok(None);
    }

    let root = BuildValue {
        root: &root,
        value: &root,
    };
    let mut items = Vec::new();
    for group in root.field("itemBuilds")?.array()? {
        if let Some(group) = parse_build_item_group(group)? {
            items.push(group);
        }
    }
    let skill_builds = root.field("skillBuilds")?;
    let rune_build = root.field("runeBuild")?;
    Ok(Some(OpggBuild {
        items,
        skill_order: skill_builds
            .field("skillOrderList")?
            .array()?
            .map(BuildValue::string)
            .collect::<Result<_>>()?,
        skills: skill_builds
            .field("skills")?
            .array()?
            .map(|skill| {
                Ok(BuildSkill {
                    key: skill.field("key")?.string()?,
                    image_url: skill.field("image_url")?.image_url()?,
                })
            })
            .collect::<Result<_>>()?,
        runes: BuildRunes {
            primary_style_id: rune_build
                .field("primary_perk_style")?
                .field("id")?
                .number()?,
            sub_style_id: rune_build.field("perk_sub_style")?.field("id")?.number()?,
            main: parse_build_rune_rows(rune_build.field("main_runes")?)?,
            sub: parse_build_rune_rows(rune_build.field("sub_runes")?)?,
            shards: parse_build_rune_rows(rune_build.field("shards")?)?,
        },
    }))
}

fn parse_build_item_group(group: BuildValue<'_>) -> Result<Option<BuildItemGroup>> {
    let mut minute = None;
    let mut events = Vec::new();
    for entry in group.array()? {
        let sold = match entry.field("event")?.resolved()?.as_str() {
            Some("ITEM_PURCHASED") => false,
            Some("ITEM_SOLD") => true,
            Some(_) => continue,
            None => return Err(Error::Parse),
        };
        let entry_minute = entry
            .field("minute")?
            .resolved()?
            .as_str()
            .ok_or(Error::Parse)?;
        minute.get_or_insert(entry_minute);
        events.push(BuildItemEvent {
            item_id: entry.field("item")?.field("id")?.number()?,
            amount: entry.field("amount")?.number()?,
            sold,
        });
    }
    Ok(minute.map(|minute| BuildItemGroup {
        minute: minute.to_owned(),
        events,
    }))
}

fn parse_build_rune_rows(value: BuildValue<'_>) -> Result<Vec<Vec<BuildRune>>> {
    value
        .array()?
        .map(|row| {
            row.array()?
                .map(|rune| {
                    Ok(BuildRune {
                        id: rune.field("id")?.number()?,
                        image_url: rune.field("image_url")?.image_url()?,
                        active: rune
                            .field("isActive")?
                            .resolved()?
                            .as_bool()
                            .ok_or(Error::Parse)?,
                    })
                })
                .collect()
        })
        .collect()
}

// Project the requested fields directly from the row, resolving references as they are read.
#[derive(Clone, Copy)]
struct BuildValue<'a> {
    root: &'a Value,
    value: &'a Value,
}

impl<'a> BuildValue<'a> {
    fn resolved(self) -> Result<&'a Value> {
        let mut remaining = MAX_BUILD_REFERENCE_STEPS;
        resolve_build_reference(self.root, self.value, &mut remaining)
    }

    fn field(self, key: &str) -> Result<Self> {
        let value = self.resolved()?.get(key).ok_or(Error::Parse)?;
        Ok(Self { value, ..self })
    }

    fn array(self) -> Result<impl Iterator<Item = Self>> {
        let values = self.resolved()?.as_array().ok_or(Error::Parse)?;
        Ok(values.iter().map(move |value| Self { value, ..self }))
    }

    fn string(self) -> Result<String> {
        self.resolved()?
            .as_str()
            .map(str::to_owned)
            .ok_or(Error::Parse)
    }

    fn number(self) -> Result<u32> {
        self.resolved()?
            .as_u64()
            .and_then(|number| u32::try_from(number).ok())
            .ok_or(Error::Parse)
    }

    fn image_url(self) -> Result<String> {
        let value = self.resolved()?;
        let url = match value {
            Value::Null => "",
            Value::String(url) => url,
            _ => return Err(Error::Parse),
        };
        Ok(if url.starts_with(BUILD_IMAGE_PREFIX) {
            url.to_owned()
        } else {
            String::new()
        })
    }
}

fn resolve_build_reference<'a>(
    root: &'a Value,
    value: &'a Value,
    remaining: &mut usize,
) -> Result<&'a Value> {
    let Some(path) = value.as_str().and_then(|s| s.strip_prefix("$1:")) else {
        return Ok(value);
    };
    *remaining = remaining.checked_sub(1).ok_or(Error::Parse)?;
    let mut target = root;
    for segment in path.split(':') {
        let node = resolve_build_reference(root, target, remaining)?;
        target = match node {
            Value::Array(values) => segment
                .parse::<usize>()
                .ok()
                .and_then(|index| values.get(index)),
            Value::Object(fields) => fields.get(segment),
            _ => None,
        }
        .ok_or(Error::Parse)?;
    }
    resolve_build_reference(root, target, remaining)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_identity() -> Identity {
        let body = serde_json::from_str(include_str!("fixtures/opgg-summoner.json")).unwrap();
        Identity::from_lookup(&body, &("sample player".into(), "kr1".into())).unwrap()
    }

    #[tokio::test]
    async fn enriches_only_the_top_eight_suggestions_from_cached_solo_profiles() {
        use crate::lolps_suggest::{LolpsSuggest, Suggestion};

        let opgg = OpggGames::new().unwrap();
        let mut suggestions = Vec::new();
        for index in 0..9 {
            let mut identity = sample_identity();
            identity.profile.game_name = format!("Player {index}");
            if index == 1 {
                identity.profile.league_points = None;
            }
            suggestions.push(Suggestion {
                game_name: identity.profile.game_name.clone(),
                tag_line: if index == 2 { "#invalid" } else { "KR1" }.into(),
                tier: "GOLD".into(),
                rank: "IV".into(),
                profile_icon_id: None,
                lp: None,
            });
            opgg.identities.lock().await.push_back(CachedIdentity {
                key: (identity.profile.game_name.to_lowercase(), "kr1".into()),
                fetched: Instant::now(),
                identity,
            });
        }

        LolpsSuggest::new()
            .unwrap()
            .enrich_suggestions(&mut suggestions, &opgg)
            .await;

        for (index, suggestion) in suggestions.iter().enumerate() {
            assert_eq!(suggestion.game_name, format!("Player {index}"));
            assert_eq!(suggestion.tier, "GOLD");
            assert_eq!(suggestion.rank, "IV");
            let expected = match index {
                1 => (Some(937), None),
                2 | 8 => (None, None),
                _ => (Some(937), Some(0)),
            };
            assert_eq!((suggestion.profile_icon_id, suggestion.lp), expected);
        }
        let json = serde_json::to_value(&suggestions[0]).unwrap();
        assert_eq!(json["profileIconId"], 937);
        assert_eq!(json["lp"], 0);
    }

    #[test]
    fn parses_profile_and_season_stats_into_the_ui_contract() {
        let mut profile = sample_identity().profile;
        let body = serde_json::from_str(include_str!("fixtures/opgg-most.json")).unwrap();
        let most = parse_most(body, Some(&mut profile)).unwrap();
        assert_eq!(
            (profile.profile_icon_id, profile.summoner_level),
            (937, 308)
        );
        assert_eq!(
            (profile.game_name.as_str(), profile.tag_line.as_str()),
            ("Sample Player", "KR1")
        );
        assert_eq!(
            (
                profile.tier.as_deref(),
                profile.rank.as_deref(),
                profile.league_points
            ),
            (Some("DIAMOND"), Some("IV"), Some(0))
        );
        assert_eq!((profile.wins, profile.losses), (Some(60), Some(56)));
        assert_eq!(
            most.iter().take(3).map(|c| c.champion_id).collect::<Vec<_>>(),
            [111, 555, 164]
        );
        assert_eq!(most.len(), 39);
        assert_eq!(
            serde_json::to_value(&most[0]).unwrap(),
            json!({
                "championId":111, "counts":15, "wins":7, "losses":8, "kills":25, "deaths":106, "assists":260,
                "cs":423, "gameLengthSecond":25103
            })
        );
    }

    #[test]
    fn parses_empty_most_champions_data() {
        assert!(parse_most(json!({"data": []}), None).unwrap().is_empty());
        assert!(matches!(
            parse_most(json!({"data": [1]}), None),
            Err(Error::Parse)
        ));
    }

    #[test]
    fn parses_v3_most_champions_with_optional_cs_and_game_length() {
        let body = json!({"data": {"my_champion_stats": [
            {"id": 0, "play": 5},
            {"id": 42, "play": 3, "win": 2, "lose": 1, "game_second": 3600,
                "basic": {"kill": 10, "death": 4, "assist": 13, "cs": 400},
                "extend": {"neutral_cs": 25}},
            {"id": 51, "play": 2, "win": 1, "lose": 1,
                "basic": {"kill": 5, "death": 2, "assist": 9}}
        ]}});
        let rows = parse_most(body, None).unwrap();
        let totals: Vec<_> = rows
            .iter()
            .map(|row| (row.champion_id, row.cs, row.game_length_second))
            .collect();
        assert_eq!(totals, [(42, 425, 3600), (51, 0, 0)]);
    }

    #[test]
    fn missing_or_empty_tiers_hide_division_and_lp() {
        let mut body: Value =
            serde_json::from_str(include_str!("fixtures/opgg-summoner.json")).unwrap();
        for tier in [Value::Null, json!(""), json!("UNRANKED")] {
            body["data"][0]["solo_tier_info"]["tier"] = tier;
            let profile = Identity::from_lookup(&body, &("sample player".into(), "kr1".into()))
                .unwrap()
                .profile;
            assert_eq!(
                (profile.tier, profile.rank, profile.league_points),
                (None, None, None)
            );
        }
    }

    #[test]
    fn parses_final_season_tiers_in_page_order() {
        let seasons = parse_past_seasons(include_bytes!("fixtures/opgg_seasons_sample.txt"));
        let rows: Vec<_> = seasons
            .iter()
            .map(|s| (s.season.as_str(), s.tier.as_str(), s.rank.as_str(), s.lp))
            .collect();
        assert_eq!(
            rows,
            [
                ("S15", "EMERALD", "III", Some(94)),
                ("S14-3", "EMERALD", "IV", Some(52)),
                ("S14-2", "EMERALD", "IV", Some(63)),
                ("S13-1", "PLATINUM", "I", Some(75)),
                ("S12", "PLATINUM", "I", Some(78)),
                ("S11", "PLATINUM", "I", Some(75)),
                ("S10", "PLATINUM", "I", Some(52)),
                ("S9", "DIAMOND", "IV", Some(0)),
                ("S8", "GOLD", "III", Some(52)),
                ("S7", "GOLD", "V", Some(0)),
                ("S6", "SILVER", "V", Some(98)),
                ("S5", "GOLD", "V", Some(0)),
            ]
        );
        let highs: Vec<_> = seasons.iter().map(|s| {
            s.high_rank.as_ref().map(|r| (r.tier.as_str(), r.rank.as_str(), r.lp))
        }).collect();
        assert_eq!(highs, [
            Some(("EMERALD", "I", Some(63))), Some(("EMERALD", "III", Some(70))),
            None, None, None, None, None, None, None, None, None, None,
        ]);
    }

    #[test]
    fn season_lp_accepts_thousands_separator() {
        let info = json!({"value": "CHALLENGER", "division": 1, "lp": "2,063"});
        assert_eq!(season_rank(&info).unwrap().lp, Some(2063));
    }

    #[test]
    fn selects_the_full_riot_id_and_keeps_its_puuid() {
        let body = json!({"data": [
            {"game_name":"Player", "tagline":"KR2", "summoner_id":"other", "puuid":"other-player"},
            {"game_name":"Player", "tagline":"KR1", "summoner_id":"target", "puuid":"target-player"}
        ]});
        let key = ("player".to_owned(), "kr1".to_owned());
        let identity = Identity::from_lookup(&body, &key).unwrap();
        assert_eq!(identity.id, "target");
        assert_eq!(identity.profile.puuid, "target-player");
        assert!(matches!(
            Identity::from_lookup(&json!({"data":[]}), &key),
            Err(Error::NotFound)
        ));
        assert!(matches!(
            Identity::from_lookup(&json!({}), &key),
            Err(Error::Parse)
        ));
    }

    #[test]
    fn parses_opgg_build_references_and_item_events() {
        let row = json!({
            "starterItems": [[{"id": 1055}]],
            "itemAlias": "$1:starterItems:0",
            "itemBuilds": [
                [
                    {"event": "ITEM_PURCHASED", "minute": "4분", "item": "$1:starterItems:0:0", "amount": 1},
                    {"event": "ITEM_SOLD", "minute": "4분", "item": "$1:itemAlias:0", "amount": 2},
                    {"event": "ITEM_UNDO"}
                ],
                [{"event": "ITEM_DESTROYED"}],
                []
            ],
            "skillBuilds": {
                "skills": [
                    {"key": "Q", "image_url": "https://opgg-static.akamaized.net/synthetic-q.png"},
                    {"key": "W", "image_url": "https://opgg-static.akamaized.net.invalid/synthetic-w.png"}
                ],
                "skillOrderList": ["$1:skillBuilds:skills:0:key", "W"]
            },
            "runeBuild": {
                "primary_perk_style": {"id": 8000},
                "perk_sub_style": {"id": 8100},
                "main_runes": [[{"id": 8005, "image_url": "$1:skillBuilds:skills:0:image_url", "isActive": true}], [], [], []],
                "sub_runes": [[], ["$1:runeBuild:main_runes:0:0"], []],
                "shards": [[], [], [{"id": 5001, "image_url": "http://opgg-static.akamaized.net/shard.png", "isActive": false}]]
            }
        });
        let flight = format!("0:{{}}\r\n1:{row}\r\n81:null\r\n");
        let build = parse_build(flight.as_bytes()).unwrap().unwrap();
        let json = serde_json::to_value(build).unwrap();
        assert_eq!(
            json,
            json!({
                "items": [{"minute": "4분", "events": [
                    {"itemId": 1055, "amount": 1, "sold": false},
                    {"itemId": 1055, "amount": 2, "sold": true}
                ]}],
                "skillOrder": ["Q", "W"],
                "skills": [
                    {"key": "Q", "imageUrl": "https://opgg-static.akamaized.net/synthetic-q.png"},
                    {"key": "W", "imageUrl": ""}
                ],
                "runes": {
                    "primaryStyleId": 8000,
                    "subStyleId": 8100,
                    "main": [[{"id": 8005, "imageUrl": "https://opgg-static.akamaized.net/synthetic-q.png", "active": true}], [], [], []],
                    "sub": [[], [{"id": 8005, "imageUrl": "https://opgg-static.akamaized.net/synthetic-q.png", "active": true}], []],
                    "shards": [[], [], [{"id": 5001, "imageUrl": "", "active": false}]]
                }
            })
        );
    }

    #[test]
    fn opgg_build_null_row_has_no_build() {
        assert!(
            parse_build(b"0:{}\n81:{\"ignored\":true}\n1:null\n")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn rejects_broken_opgg_build_rows() {
        for body in [
            "0:{}\n81:null\n",
            "1:{\n",
            "1:{}\n",
            r#"1:{"itemBuilds":"$1:missing"}"#,
            r#"1:{"itemBuilds":"$1:alias","alias":"$1:itemBuilds"}"#,
        ] {
            assert!(
                matches!(parse_build(body.as_bytes()), Err(Error::Parse)),
                "{body}"
            );
        }
    }

    #[test]
    #[ignore = "requires a local OP.GG build flight sample"]
    fn opgg_build_sample_from_file() {
        let path = std::env::var_os("OPGG_BUILD_SAMPLE").expect("set OPGG_BUILD_SAMPLE");
        let body = std::fs::read(path).expect("read OP.GG build sample");
        let build = parse_build(&body)
            .expect("parse OP.GG build sample")
            .expect("build row");
        assert!(!build.items.is_empty());
        for rows in [&build.runes.main, &build.runes.sub, &build.runes.shards] {
            assert!(rows.iter().any(|row| !row.is_empty()));
        }
    }

    fn sample_page() -> Value {
        json!({"data": [{
            "id": "m_eaDVNbCj-PJl0HG2MskNDjLMeO0tzpeHjxSn4RXwE=",
            "created_at": "2026-10-17T01:53:14+09:00",
            "game_length_second": 1011,
            "queue_id": 420,
            "participants": [
                {
                    "champion_id": 3,
                    "team_key": "RED",
                    "position": "MID",
                    "items": [3152, 3173, 2055, 4005, 1056, 1082],
                    "trinket_item": 3364,
                    "spells": [12, 4],
                    "rune": {"primary_page_id": 8200, "primary_rune_id": 8230, "secondary_page_id": 8400},
                    "summoner": {"puuid": "sample-puuid-one", "game_name": "Sample One", "tagline": "KR1"},
                    "stats": {"champion_level": 12, "kill": 7, "death": 4, "assist": 6, "minion_kill": 123, "neutral_minion_kill": 0, "result": "WIN", "op_score": 6.928, "op_score_rank": 4},
                    "tier_diff": {"lp_change": 19},
                    "tier_info": {"tier": "CHALLENGER", "division": 1}
                },
                {
                    "champion_id": 902,
                    "team_key": "RED",
                    "position": "SUPPORT",
                    "items": [2031, 3870, 3067, 3158, 6620, 4642],
                    "trinket_item": 3364,
                    "spells": [4, 7],
                    "rune": {"primary_page_id": 8200, "primary_rune_id": 8214, "secondary_page_id": 8400},
                    "summoner": {"puuid": "sample-puuid-two", "game_name": "Sample Two", "tagline": "KR1"},
                    "stats": {"champion_level": 9, "kill": 0, "death": 2, "assist": 19, "minion_kill": 16, "neutral_minion_kill": 0, "result": "WIN", "op_score": 9.212, "op_score_rank": 1},
                    "tier_diff": null,
                    "tier_info": {"tier": "CHALLENGER"}
                }
            ],
            "average_tier_info": {"tier": "GRANDMASTER", "division": 1}
        }], "meta": {"first_game_created_at": "2026-10-17T01:53:14+09:00", "last_game_created_at": "2026-10-13T23:41:57+09:00"}})
    }

    #[test]
    fn parses_opgg_sample_for_the_searched_player() {
        let body = sample_page();
        let lookup = json!({"data":[{"summoner_id": "sample-summoner-one", "puuid": "sample-puuid-one", "game_name": "Sample One", "tagline": "KR1"}]});
        let identity =
            Identity::from_lookup(&lookup, &("sample one".into(), "kr1".into())).unwrap();
        let page = parse_page(body.clone(), &identity.profile.puuid, None).unwrap();
        assert_eq!(
            page.next_cursor.as_deref(),
            Some("2026-10-13T23:41:57+09:00")
        );
        let game = &page.games[0];
        assert_eq!(game.created_at, 1792169594000);
        assert_eq!(
            (game.queue_id, game.length_seconds, game.win),
            (Some(420), 1011, Some(true))
        );
        assert_eq!(game.players.len(), 2);
        assert_eq!(
            (game.average_tier.as_deref(), game.average_tier_division),
            (Some("GRANDMASTER"), Some(1))
        );
        let me = &game.me;
        assert_eq!((me.champion_id, me.level, me.cs), (3, Some(12), 123));
        assert_eq!((me.kills, me.deaths, me.assists), (7, 4, 6));
        assert_eq!(
            (me.op_score, me.op_score_rank, me.lp_change),
            (Some(6.928), Some(4), Some(19))
        );
        assert_eq!(me.rune_keystone, Some(8230));
        assert_eq!(
            (me.rune_primary, me.rune_secondary),
            (Some(8200), Some(8400))
        );
        assert_eq!(me.items, [3152, 3173, 2055, 4005, 1056, 1082, 3364]);
        assert_eq!(me.spells, [12, 4]);
        assert_eq!(me.team_key, "RED");
        assert_eq!(me.placement, None);
        assert!(me.augments.is_empty());
        assert_eq!(me.tier.as_deref(), Some("CHALLENGER"));
        assert_eq!(me.tier_division, Some(1));
        let mut body = body;
        let second = &mut body["data"][0]["participants"][1];
        second["stats"]["result"] = json!("LOSE");
        second["items"] = json!([2031, null]);
        second["stats"]["neutral_minion_kill"] = json!(5);
        let other = parse_page(body, &game.players[1].puuid, page.next_cursor.as_deref()).unwrap();
        assert!(other.next_cursor.is_none());
        let game = &other.games[0];
        assert_eq!(game.win, Some(false));
        assert_eq!(
            (game.me.champion_id, game.me.cs, game.me.lp_change),
            (902, 21, None)
        );
        assert_eq!(game.me.items, [2031, 0, 0, 0, 0, 0, 3364]);
    }

    #[test]
    fn parses_arena_placement_and_augment_slots() {
        let body = json!({"data": [{
            "id": "synthetic-arena",
            "created_at": "2026-01-01T00:00:00Z",
            "game_length_second": 720,
            "participants": [
                {
                    "summoner": {"puuid": "synthetic-player"},
                    "champion_id": 1,
                    "team_key": "PORO",
                    "stats": {
                        "kill": 1, "death": 2, "assist": 3,
                        "subteam_placement": 6,
                        "player_augment1": 316, "player_augment2": 0, "player_augment3": 205,
                        "player_augment4": null, "player_augment5": 301, "player_augment6": 1325
                    }
                },
                {
                    "champion_id": 2, "team_key": "RAPTOR",
                    "stats": {"kill": 1, "death": 2, "assist": 3, "subteam_placement": 0}
                },
                {
                    "champion_id": 3, "team_key": "KRUG",
                    "stats": {"kill": 1, "death": 2, "assist": 3}
                }
            ]
        }]});
        let old_page = parse_page(body.clone(), "synthetic-player", None).unwrap();
        assert_eq!(old_page.games[0].version, "");

        let mut body = body;
        body["data"][0]["meta_version"] = json!("16.20");
        body["data"][0]["version"] = json!("16.20.824.8524");
        let page = parse_page(body, "synthetic-player", None).unwrap();
        let game = serde_json::to_value(&page.games[0]).unwrap();
        assert_eq!(game["version"], "16.20");
        assert_eq!(game["createdAtRaw"], "2026-01-01T00:00:00Z");
        assert_eq!(game["me"]["placement"], 6);
        assert_eq!(game["me"]["augments"], json!([316, 205, 301, 1325]));
        assert_eq!(game["players"][0]["placement"], 6);
        for player in &game["players"].as_array().unwrap()[1..] {
            assert_eq!(player["placement"], Value::Null);
            assert_eq!(player["augments"], json!([]));
        }
    }

    #[test]
    fn parses_optional_match_details_into_the_ui_contract() {
        let mut body = sample_page();
        let participants = body["data"][0]["participants"].as_array_mut().unwrap();
        let puuid = participants[0]["summoner"]["puuid"]
            .as_str()
            .unwrap()
            .to_owned();
        let details = [
            ("lane_score", "laneScore", 45),
            (
                "total_damage_dealt_to_champions",
                "totalDamageDealtToChampions",
                25_000,
            ),
            ("total_damage_taken", "totalDamageTaken", 18_500),
            ("gold_earned", "goldEarned", 12_345),
            ("ward_place", "wardPlace", 0),
            ("ward_kill", "wardKill", 3),
            ("vision_wards_bought_in_game", "visionWardsBoughtInGame", 2),
        ];
        for (index, (source, _, value)) in details.iter().enumerate() {
            participants[0]["stats"][*source] = json!(value);
            if index % 2 == 0 {
                participants[1]["stats"][*source] = Value::Null;
            }
        }
        participants[1]["stats"]["result"] = json!("LOSE");
        participants[1]["stats"]["minion_kill"] = Value::Null;
        participants[1]["stats"]
            .as_object_mut()
            .unwrap()
            .remove("neutral_minion_kill");

        let page = parse_page(body, &puuid, None).unwrap();
        let game = serde_json::to_value(&page.games[0]).unwrap();
        for (_, field, value) in details {
            assert_eq!(game["me"][field], json!(value));
            assert_eq!(game["players"][0][field], json!(value));
            assert_eq!(game["players"][1].get(field), Some(&Value::Null));
        }
        assert_eq!(game["me"]["win"], true);
        assert_eq!(game["players"][1]["win"], false);
        assert_eq!(game["me"]["csAvailable"], true);
        assert_eq!(game["players"][1]["csAvailable"], false);
        assert_eq!(game["players"][1]["cs"], 0);
    }

    #[test]
    fn passes_badge_values_and_drops_team_best_without_op_score() {
        let mut body = sample_page();
        let participants = &mut body["data"][0]["participants"];
        let puuid = participants[0]["summoner"]["puuid"]
            .as_str()
            .unwrap()
            .to_owned();
        participants[0]["stats"]["largest_multi_kill"] = json!(3);
        participants[0]["stats"]["is_opscore_max_in_team"] = json!(true);
        participants[0]["stats"]["keyword"] = json!("UNSTOPPABLE");
        for (active, expected) in [(true, json!(true)), (false, Value::Null)] {
            body["data"][0]["is_opscore_active"] = json!(active);
            let page = parse_page(body.clone(), &puuid, None).unwrap();
            let me = serde_json::to_value(&page.games[0]).unwrap()["me"].clone();
            assert_eq!(me["largestMultiKill"], 3);
            assert_eq!(me["keyword"], "UNSTOPPABLE");
            assert_eq!(me["isOpscoreMaxInTeam"], expected);
        }
    }

    #[test]
    fn preserves_neutral_game_results() {
        for (result, remake) in [(json!("REMAKE"), true), (json!("UNKNOWN"), false), (Value::Null, false)] {
            let mut body = sample_page();
            let participant = &mut body["data"][0]["participants"][0];
            participant["stats"]["result"] = result;
            let puuid = participant["summoner"]["puuid"].as_str().unwrap().to_owned();
            let page = parse_page(body, &puuid, None).unwrap();
            assert_eq!((page.games[0].win, page.games[0].remake), (None, remake));
        }
        let mut body = sample_page();
        body["data"][0]["is_remake"] = json!(true);
        let participant = &mut body["data"][0]["participants"][0];
        participant["stats"]["result"] = json!("UNKNOWN");
        let puuid = participant["summoner"]["puuid"].as_str().unwrap().to_owned();
        let page = parse_page(body, &puuid, None).unwrap();
        assert_eq!((page.games[0].win, page.games[0].remake), (None, true));
    }

    #[test]
    fn handles_empty_page_and_missing_target() {
        // 게임이 없어도 새 커서는 남기고, 요청한 커서가 그대로 오면 끝으로 본다
        let empty = json!({"data":[],"meta":{"last_game_created_at":"old"}});
        let next = |cursor| {
            parse_page(empty.clone(), "id", cursor)
                .unwrap()
                .next_cursor
        };
        assert_eq!(next(None).as_deref(), Some("old"));
        assert!(next(Some("old")).is_none());
        assert!(matches!(
            parse_page(sample_page(), "missing", None),
            Err(Error::Parse)
        ));
    }

    #[test]
    fn converts_timezone_and_fraction_across_leap_day() {
        assert_eq!(
            timestamp_ms("2000-03-01T01:00:00.0123+02:00"),
            timestamp_ms("2000-02-29T18:00:00.012-05:00")
        );
        assert_eq!(timestamp_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(timestamp_ms("2100-02-29T00:00:00Z"), None);
    }
}
