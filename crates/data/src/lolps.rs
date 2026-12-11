use std::time::Duration;

use async_trait::async_trait;
use domain::{ChampionId, Lane};
use reqwest::{Client, RequestBuilder, Url, redirect::Policy};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::sync::OnceCell;

use crate::{PatchVersion, Result, TierEntry, TierFilter, TierSource, TierSourceError};

const BASE_URL: &str = "https://backendprod.lol.ps";
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const DETAIL_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(3);
const DETAIL_MAX_ATTEMPTS: usize = 3;

pub struct LolpsTierSource {
    client: Client,
    base_url: Url,
    versions: OnceCell<Vec<PatchVersion>>,
}

impl LolpsTierSource {
    pub fn new() -> Result<Self> {
        Self::with_base_url(BASE_URL)
    }

    pub fn with_base_url(base_url: &str) -> Result<Self> {
        let base_url = Url::parse(base_url).map_err(|_| TierSourceError::InvalidLolpsBaseUrl)?;
        if !matches!(base_url.scheme(), "http" | "https")
            || base_url.host_str().is_none()
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
        {
            return Err(TierSourceError::InvalidLolpsBaseUrl);
        }
        let client = Client::builder()
            .use_rustls_tls()
            .timeout(Duration::from_secs(10))
            .user_agent("lol-helper/0.1")
            .no_proxy()
            .redirect(Policy::none())
            .build()
            .map_err(|_| TierSourceError::LolpsClientSetup)?;
        Ok(Self {
            client,
            base_url,
            versions: OnceCell::new(),
        })
    }

    pub(crate) fn client(&self) -> &Client {
        &self.client
    }

    fn get(&self, path: &str) -> RequestBuilder {
        let mut url = self.base_url.clone();
        url.set_path(path);
        self.client.get(url)
    }

    fn tier_request(&self, lane: Lane, tier_id: u32, version: u32) -> RequestBuilder {
        let (path, lane_parameter, lane_id, tier_id) = match lane {
            Lane::Top => ("/statistics/version/tierlist/", "lane_id", 0, tier_id),
            Lane::Jungle => ("/statistics/version/tierlist/", "lane_id", 1, tier_id),
            Lane::Mid => ("/statistics/version/tierlist/", "lane_id", 2, tier_id),
            Lane::Bottom => ("/statistics/version/tierlist/", "lane_id", 3, tier_id),
            Lane::Support => ("/statistics/version/tierlist/", "lane_id", 4, tier_id),
            Lane::Aram => ("/aram-statistics/version/tierlist/", "role_id", 100, 0),
        };
        self.get(path).query(&[
            ("region_id", 0),
            (lane_parameter, lane_id),
            ("tier_id", tier_id),
            ("version_id", version),
        ])
    }

    pub async fn versions(&self) -> Result<Vec<PatchVersion>> {
        self.cached_versions().await.cloned()
    }

    async fn cached_versions(&self) -> Result<&Vec<PatchVersion>> {
        self.versions
            .get_or_try_init(|| self.fetch_versions())
            .await
    }
}

#[async_trait]
impl TierSource for LolpsTierSource {
    async fn tier_list(&self, lane: Lane, filter: TierFilter) -> Result<Vec<TierEntry>> {
        let version = match filter.version_id {
            Some(id) => id,
            None => self
                .cached_versions()
                .await?
                .first()
                .map(|version| version.id)
                .ok_or(TierSourceError::LolpsNoActiveVersion)?,
        };
        let body = read_response(self.tier_request(lane, filter.tier_id, version)).await?;
        parse_tier_list(&body)
    }

    async fn fetch_versions(&self) -> Result<Vec<PatchVersion>> {
        let body = read_response(self.get("/info/version/active")).await?;
        parse_versions(&body)
    }
}

pub(crate) async fn read_detail_response(request: impl Fn() -> RequestBuilder) -> Result<String> {
    retry_detail(|| read_response(request().timeout(DETAIL_ATTEMPT_TIMEOUT))).await
}

pub(crate) async fn retry_detail<T, F: Future<Output = Result<T>>>(
    fetch: impl Fn() -> F,
) -> Result<T> {
    let mut attempt = 1;
    loop {
        match fetch().await {
            Err(error) if attempt < DETAIL_MAX_ATTEMPTS && should_retry(&error) => attempt += 1,
            result => return result,
        }
    }
}

pub(crate) async fn detail_attempt<T>(fetch: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(DETAIL_ATTEMPT_TIMEOUT, fetch)
        .await
        .map_err(|_| TierSourceError::LolpsTimeout)?
}

fn should_retry(error: &TierSourceError) -> bool {
    matches!(
        error,
        TierSourceError::LolpsTimeout
            | TierSourceError::LolpsTransport
            | TierSourceError::LolpsHttpStatus(500..=599)
    )
}

pub(crate) async fn read_response(request: RequestBuilder) -> Result<String> {
    let mut response = request.send().await.map_err(transport_error)?;
    if !response.status().is_success() {
        return Err(TierSourceError::LolpsHttpStatus(response.status().as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_RESPONSE_BYTES as u64)
    {
        return Err(TierSourceError::LolpsResponseTooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
            return Err(TierSourceError::LolpsResponseTooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    String::from_utf8(body).map_err(|_| TierSourceError::InvalidLolpsResponse)
}

fn transport_error(error: reqwest::Error) -> TierSourceError {
    if error.is_timeout() {
        TierSourceError::LolpsTimeout
    } else {
        TierSourceError::LolpsTransport
    }
}

#[derive(Deserialize)]
struct ApiResponse {
    status: String,
    data: Option<Value>,
}

fn parse_data<T: DeserializeOwned>(body: &str) -> Result<T> {
    let response: ApiResponse =
        serde_json::from_str(body).map_err(|_| TierSourceError::InvalidLolpsResponse)?;
    if response.status != "success" {
        return Err(TierSourceError::LolpsRequestFailed);
    }
    let data = response.data.ok_or(TierSourceError::InvalidLolpsResponse)?;
    serde_json::from_value(data).map_err(|_| TierSourceError::InvalidLolpsResponse)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActiveVersion {
    version_id: u32,
    description: String,
}

fn parse_versions(body: &str) -> Result<Vec<PatchVersion>> {
    let versions: Vec<ActiveVersion> = parse_data(body)?;
    if versions.is_empty() {
        return Err(TierSourceError::LolpsNoActiveVersion);
    }
    Ok(versions
        .into_iter()
        .map(|version| PatchVersion {
            id: version.version_id,
            label: version.description,
        })
        .collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TierRow {
    champion_id: u32,
    pick_rate: String,
    ban_rate: String,
    win_rate: String,
    op_tier: u8,
    ranking: u32,
    /// Previous patch rank minus current rank (positive means the champion moved up).
    #[serde(default)]
    ranking_variation: Option<i32>,
    #[serde(default)]
    is_honey: bool,
    #[serde(default)]
    is_op: bool,
    champion_info: Option<ChampionInfo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChampionInfo {
    name_kr: Option<String>,
}

/// Parses a lol.ps tier list, converting percentage strings into fractional rates.
pub fn parse_tier_list(body: &str) -> Result<Vec<TierEntry>> {
    let rows: Vec<TierRow> = parse_data(body)?;
    rows.into_iter()
        .map(|row| {
            Ok(TierEntry {
                champion_id: ChampionId(row.champion_id),
                name_kr: row.champion_info.and_then(|info| info.name_kr),
                win_rate: parse_rate(&row.win_rate, "winRate")?,
                pick_rate: parse_rate(&row.pick_rate, "pickRate")?,
                ban_rate: parse_rate(&row.ban_rate, "banRate")?,
                tier: row.op_tier.to_string(),
                rank: row.ranking,
                rank_change: row.ranking_variation,
                is_honey: row.is_honey,
                is_op: row.is_op,
            })
        })
        .collect()
}

fn parse_rate(value: &str, field: &'static str) -> Result<f64> {
    let percentage = value
        .parse::<f64>()
        .map_err(|_| TierSourceError::InvalidLolpsPercentage(field))?;
    if !(0.0..=100.0).contains(&percentage) {
        return Err(TierSourceError::InvalidLolpsPercentage(field));
    }
    Ok(percentage / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_only_transport_timeouts_and_server_errors() {
        use TierSourceError::*;

        for error in [
            LolpsTimeout,
            LolpsTransport,
            LolpsHttpStatus(500),
            LolpsHttpStatus(524),
            LolpsHttpStatus(599),
        ] {
            assert!(should_retry(&error), "{error:?}");
        }
        for error in [
            LolpsHttpStatus(302),
            LolpsHttpStatus(404),
            LolpsHttpStatus(429),
            LolpsHttpStatus(499),
            LolpsHttpStatus(600),
            InvalidLolpsResponse,
            LolpsResponseTooLarge,
        ] {
            assert!(!should_retry(&error), "{error:?}");
        }
    }

    #[test]
    fn parses_all_patch_versions_in_response_order() {
        let body = r#"{"status":"success","data":[
            {"versionId":160,"description":"26.23","patchDate":"2026-11-18","isActive":true},
            {"versionId":159,"description":"26.22","patchDate":"2026-11-04","isActive":true},
            {"versionId":158,"description":"26.21","patchDate":"2026-10-21","isActive":true}
        ]}"#;
        let versions = parse_versions(body).unwrap();
        let patches: Vec<_> = versions
            .iter()
            .map(|patch| (patch.id, patch.label.as_str()))
            .collect();
        assert_eq!(patches, [(160, "26.23"), (159, "26.22"), (158, "26.21")]);
    }

    #[test]
    fn rejects_empty_or_unsuccessful_patch_responses() {
        assert_eq!(
            parse_versions(r#"{"status":"success","data":[]}"#),
            Err(TierSourceError::LolpsNoActiveVersion)
        );
        assert_eq!(
            parse_versions(r#"{"status":"error"}"#),
            Err(TierSourceError::LolpsRequestFailed)
        );
    }

    #[test]
    fn builds_get_requests_with_the_selected_lane_and_version() {
        let source = LolpsTierSource::with_base_url("http://localhost:8080").unwrap();
        for (lane, lane_id) in [
            (Lane::Top, 0),
            (Lane::Jungle, 1),
            (Lane::Mid, 2),
            (Lane::Bottom, 3),
            (Lane::Support, 4),
        ] {
            let request = source
                .tier_request(lane, TierFilter::default().tier_id, 160)
                .build()
                .unwrap();
            assert_eq!(request.method(), reqwest::Method::GET);
            assert_eq!(request.url().path(), "/statistics/version/tierlist/");
            assert_eq!(
                request.url().query().unwrap(),
                format!("region_id=0&lane_id={lane_id}&tier_id=2&version_id=160")
            );
        }
        let diamond = source.tier_request(Lane::Mid, 13, 159).build().unwrap();
        assert_eq!(
            diamond.url().query(),
            Some("region_id=0&lane_id=2&tier_id=13&version_id=159")
        );
        let aram = source.tier_request(Lane::Aram, 13, 159).build().unwrap();
        assert_eq!(aram.method(), reqwest::Method::GET);
        assert_eq!(
            aram.url().as_str(),
            "http://localhost:8080/aram-statistics/version/tierlist/?region_id=0&role_id=100&tier_id=0&version_id=159"
        );
    }
}
