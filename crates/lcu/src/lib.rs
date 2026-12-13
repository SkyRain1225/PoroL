#![forbid(unsafe_code)]

mod apply_queue;
mod credentials;
pub mod item_sets;
pub mod live_client;
pub mod lobby;
mod pick;
pub mod ready_check;
pub mod runes;
pub mod spells;
pub mod ws;

pub use credentials::{
    LcuCredentials, LcuToken, parse_command_line, parse_lockfile, read_lockfile,
};
pub use pick::{
    BenchChampion, ChampSelectBench, ChampSelectPick, GameKind, GameflowSession, PickLane,
};

use async_trait::async_trait;
use domain::ChampSelectSession;
use reqwest::{
    Client, Method, Request, Url,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue},
    redirect::Policy,
};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, LcuError>;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum LcuError {
    #[error("could not read the LCU lockfile")]
    LockfileUnavailable,
    #[error("invalid LCU lockfile")]
    InvalidLockfile,
    #[error("the LCU command line contains an unterminated quote")]
    UnterminatedQuote,
    #[error("the LCU app port is missing")]
    MissingPort,
    #[error("the LCU app port is invalid")]
    InvalidPort,
    #[error("the LCU authentication token is missing or empty")]
    MissingToken,
    #[error("the LCU command line repeats a credential argument")]
    DuplicateCredential,
    #[error("could not configure the loopback LCU client")]
    ClientSetup,
    #[error("could not connect to the loopback LCU client")]
    ClientUnavailable,
    #[error("could not read the LCU session")]
    SessionUnavailable,
}

#[async_trait]
pub trait LcuApi: Send + Sync {
    async fn champ_select_session(&self) -> Result<Option<ChampSelectSession>>;
}

pub struct LcuClient {
    http: Client,
    champ_select_request: Request,
}

impl LcuClient {
    pub fn new(credentials: LcuCredentials) -> Result<Self> {
        Self::connect(credentials, false)
    }

    fn connect(credentials: LcuCredentials, single_attempt: bool) -> Result<Self> {
        // Keep this TLS client private and bind requests to the fixed loopback URL.
        let builder = Client::builder()
            .use_rustls_tls()
            .https_only(true)
            .no_proxy()
            .timeout(std::time::Duration::from_secs(3))
            .redirect(Policy::none())
            .danger_accept_invalid_certs(true);
        let builder = if single_attempt {
            builder.retry(reqwest::retry::never())
        } else {
            builder
        };
        let http = builder.build().map_err(|_| LcuError::ClientSetup)?;
        let mut champ_select_request = http
            .get(format!(
                "https://127.0.0.1:{}/lol-champ-select/v1/session",
                credentials.port()
            ))
            .basic_auth("riot", Some(credentials.token().as_str()))
            .build()
            .map_err(|_| LcuError::ClientSetup)?;
        if let Some(authorization) = champ_select_request.headers_mut().get_mut(AUTHORIZATION) {
            authorization.set_sensitive(true);
        }
        Ok(Self {
            http,
            champ_select_request,
        })
    }

    pub fn champ_select_endpoint(&self) -> &Url {
        self.champ_select_request.url()
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<reqwest::Response> {
        let mut request = self
            .champ_select_request
            .try_clone()
            .ok_or(LcuError::ClientSetup)?;
        request.url_mut().set_path(path);
        *request.method_mut() = method;
        if let Some(json) = body {
            request
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            *request.body_mut() = Some(json.to_string().into());
        }
        self.http
            .execute(request)
            .await
            .map_err(|error| {
                if error.is_connect() {
                    LcuError::ClientUnavailable
                } else {
                    LcuError::SessionUnavailable
                }
            })
    }

    async fn get(&self, path: &str) -> Result<reqwest::Response> {
        self.request(Method::GET, path, None).await
    }

    async fn write(
        &self,
        method: Method,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<()> {
        let response = self.request(method, path, body).await?;
        if !response.status().is_success() {
            return Err(LcuError::SessionUnavailable);
        }
        Ok(())
    }

    pub async fn post(&self, path: &str, body: &serde_json::Value) -> Result<()> {
        self.write(Method::POST, path, Some(body)).await
    }

    pub async fn delete(&self, path: &str, body: Option<&serde_json::Value>) -> Result<()> {
        self.write(Method::DELETE, path, body).await
    }

    pub async fn current_riot_id(&self) -> Result<(String, String)> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RiotId {
            game_name: String,
            tag_line: String,
        }
        let id: RiotId = decode(self.get("/lol-summoner/v1/current-summoner").await?).await?;
        Ok((id.game_name, id.tag_line))
    }

    pub async fn phase(&self) -> Result<String> {
        decode(self.get("/lol-gameflow/v1/gameflow-phase").await?).await
    }

    pub async fn gameflow(&self) -> Result<GameflowSession> {
        decode(self.get("/lol-gameflow/v1/session").await?).await
    }

    /// 게임 중 내 챔피언(과 협곡 라인). 대상 모드가 아니면 `None`.
    pub async fn in_game_pick(&self) -> Result<Option<ChampSelectPick>> {
        let session: serde_json::Value =
            decode(self.get("/lol-gameflow/v1/session").await?).await?;
        let mode: GameflowSession =
            serde::Deserialize::deserialize(&session).map_err(|_| LcuError::SessionUnavailable)?;
        let Some(mode) = mode.kind() else {
            return Ok(None);
        };
        #[derive(serde::Deserialize)]
        struct Identity {
            puuid: String,
        }
        let local: Identity = decode(self.get("/lol-summoner/v1/current-summoner").await?).await?;
        let champion_id =
            in_game_champion(&session, &local.puuid).ok_or(LcuError::SessionUnavailable)?;
        Ok(Some(ChampSelectPick {
            mode,
            champion_id,
            lane: (mode == GameKind::Rift)
                .then(|| in_game_lane(&session, &local.puuid))
                .flatten(),
        }))
    }

    /// Recover the local champion when PoroL starts after champion selection.
    pub async fn in_game_mayhem_champion(&self) -> Result<Option<u32>> {
        let session: serde_json::Value =
            decode(self.get("/lol-gameflow/v1/session").await?).await?;
        let mode: GameflowSession =
            serde::Deserialize::deserialize(&session).map_err(|_| LcuError::SessionUnavailable)?;
        if mode.kind() != Some(GameKind::Mayhem) {
            return Ok(None);
        }
        #[derive(serde::Deserialize)]
        struct Identity {
            puuid: String,
        }
        let local: Identity = decode(self.get("/lol-summoner/v1/current-summoner").await?).await?;
        in_game_champion(&session, &local.puuid)
            .map(Some)
            .ok_or(LcuError::SessionUnavailable)
    }

    pub async fn hud_scale(&self) -> Result<f64> {
        #[derive(serde::Deserialize)]
        struct Settings {
            #[serde(rename = "HUD")]
            hud: Hud,
        }
        #[derive(serde::Deserialize)]
        struct Hud {
            #[serde(rename = "GlobalScale")]
            global_scale: f64,
        }
        let settings: Settings = decode(self.get("/lol-game-settings/v1/game-settings").await?).await?;
        let scale = settings.hud.global_scale;
        if !(0.0..=1.0).contains(&scale) {
            return Err(LcuError::SessionUnavailable);
        }
        Ok(scale)
    }

    pub async fn pick(&self, mode: GameKind) -> Result<Option<ChampSelectPick>> {
        Ok(self
            .selection_session()
            .await?
            .and_then(|session| session.pick(mode)))
    }

    pub async fn pick_and_bench(
        &self,
        mode: Option<GameKind>,
    ) -> Result<(
        Option<ChampSelectPick>,
        Option<ChampSelectBench>,
        Option<PickLane>,
        bool,
        Option<&'static str>,
    )> {
        Ok(match self.selection_session().await? {
            Some(session) => {
                let locked = session.pick_locked();
                let flash = session.flash_key();
                match mode {
                    Some(mode) => {
                        let lane = session.assigned_lane(mode);
                        (session.pick(mode), session.bench(mode), lane, locked, flash)
                    }
                    None => (None, None, None, locked, None),
                }
            }
            None => (None, None, None, false, None),
        })
    }

    pub async fn swap_bench(credentials: LcuCredentials, champion_id: i32) -> Result<()> {
        let client = Self::connect(credentials, true)?;
        let mode = client
            .gameflow()
            .await?
            .kind()
            .ok_or(LcuError::SessionUnavailable)?;
        let bench = client
            .selection_session()
            .await?
            .and_then(|session| session.bench(mode))
            .ok_or(LcuError::SessionUnavailable)?;
        if champion_id <= 0
            || !bench
                .champions
                .iter()
                .any(|champion| champion.champion_id == champion_id)
        {
            return Err(LcuError::SessionUnavailable);
        }
        let path = format!("/lol-champ-select/v1/session/bench/swap/{champion_id}");
        client.write(Method::POST, &path, None).await
    }

    async fn selection_session(&self) -> Result<Option<pick::ChampSelect>> {
        let response = self.get("/lol-champ-select/v1/session").await?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|_| LcuError::SessionUnavailable)?;
        pick::parse_session(status, &bytes)
    }
}

fn in_game_lane(session: &serde_json::Value, puuid: &str) -> Option<PickLane> {
    let player = ["teamOne", "teamTwo"]
        .iter()
        .filter_map(|team| session["gameData"][*team].as_array())
        .flatten()
        .find(|player| player["puuid"].as_str() == Some(puuid))?;
    match player["selectedPosition"]
        .as_str()?
        .to_ascii_uppercase()
        .as_str()
    {
        "TOP" => Some(PickLane::Top),
        "JUNGLE" => Some(PickLane::Jungle),
        "MIDDLE" => Some(PickLane::Mid),
        "BOTTOM" => Some(PickLane::Bottom),
        "UTILITY" => Some(PickLane::Support),
        _ => None,
    }
}

fn in_game_champion(session: &serde_json::Value, puuid: &str) -> Option<u32> {
    if puuid.is_empty() {
        return None;
    }
    let players = session["gameData"]["playerChampionSelections"].as_array()?;
    let local = players
        .iter()
        .find(|player| player["puuid"].as_str() == Some(puuid))?;
    u32::try_from(local["championId"].as_u64()?)
        .ok()
        .filter(|&id| id != 0)
}

async fn decode<T: serde::de::DeserializeOwned>(response: reqwest::Response) -> Result<T> {
    if !response.status().is_success() {
        return Err(LcuError::SessionUnavailable);
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| LcuError::SessionUnavailable)?;
    serde_json::from_slice(&bytes).map_err(|_| LcuError::SessionUnavailable)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_current_players_in_game_lane() {
        let session = serde_json::json!({"gameData": {
            "teamOne": [{"puuid":"other","selectedPosition":"TOP"}],
            "teamTwo": [
                {"puuid":"local","selectedPosition":"UTILITY"},
                {"puuid":"blind","selectedPosition":""}
            ]
        }});
        assert_eq!(
            super::in_game_lane(&session, "local"),
            Some(super::PickLane::Support)
        );
        for id in ["blind", "unknown"] {
            assert_eq!(super::in_game_lane(&session, id), None);
        }
    }

    #[test]
    fn recovers_only_the_current_players_in_game_champion() {
        let session = serde_json::json!({"gameData": {"playerChampionSelections":[
            {"puuid":"other","championId":103},{"puuid":"local","championId":43},{"puuid":"waiting","championId":0}
        ]}});
        assert_eq!(super::in_game_champion(&session, "local"), Some(43));
        for id in ["unknown", "waiting", ""] {
            assert_eq!(super::in_game_champion(&session, id), None);
        }
    }

    use super::*;
    use domain::{ChampSelectPhase, ChampionId, Lane};

    struct FakeLcu(Option<ChampSelectSession>);

    #[async_trait]
    impl LcuApi for FakeLcu {
        async fn champ_select_session(&self) -> Result<Option<ChampSelectSession>> {
            Ok(self.0.clone())
        }
    }

    #[tokio::test]
    async fn fake_api_can_report_a_session_or_its_absence() {
        let session = ChampSelectSession {
            phase: ChampSelectPhase::LockedIn,
            my_champion: Some(ChampionId(22)),
            my_lane: Some(Lane::Bottom),
        };
        let api: &dyn LcuApi = &FakeLcu(Some(session.clone()));
        assert_eq!(api.champ_select_session().await.unwrap(), Some(session));
        assert_eq!(FakeLcu(None).champ_select_session().await.unwrap(), None);
    }

    #[test]
    fn client_prepares_only_the_https_loopback_endpoint() {
        let credentials =
            parse_command_line("--app-port=2999 --remoting-auth-token=fixture-only").unwrap();
        let client = LcuClient::new(credentials).unwrap();
        let endpoint = client.champ_select_endpoint();
        assert_eq!(
            endpoint.as_str(),
            "https://127.0.0.1:2999/lol-champ-select/v1/session"
        );
        assert!(client.champ_select_request.headers()[AUTHORIZATION].is_sensitive());
    }
}
