use std::time::Duration;

use reqwest::{Client, redirect::Policy};
use serde::Deserialize;

use crate::{LcuError, Result, decode};

/// This client accepts the game server's certificate only for this fixed loopback endpoint.
pub struct LiveClient(Client);

impl LiveClient {
    pub fn new() -> Result<Self> {
        Client::builder()
            .use_rustls_tls()
            .https_only(true)
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(1))
            .danger_accept_invalid_certs(true)
            .build()
            .map(Self)
            .map_err(|_| LcuError::ClientSetup)
    }

    pub async fn active_player_skills(&self) -> Result<ActivePlayerSkills> {
        let response = self
            .0
            .get("https://127.0.0.1:2999/liveclientdata/activeplayer")
            .send()
            .await
            .map_err(|_| LcuError::SessionUnavailable)?;
        decode(response).await
    }

    /// False while the loading screen is still up: the client reports the game
    /// as in progress before the game itself has started.
    pub async fn game_started(&self) -> Result<bool> {
        let response = self
            .0
            .get("https://127.0.0.1:2999/liveclientdata/eventdata")
            .send()
            .await
            .map_err(|_| LcuError::SessionUnavailable)?;
        decode::<EventData>(response)
            .await
            .map(|data| data.has_game_start())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EventData {
    events: Vec<Event>,
}

impl EventData {
    fn has_game_start(&self) -> bool {
        self.events
            .iter()
            .any(|event| event.event_name == "GameStart")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Event {
    event_name: String,
}

#[derive(Deserialize)]
pub struct ActivePlayerSkills {
    pub level: u8,
    abilities: Abilities,
}

impl ActivePlayerSkills {
    pub fn ranks(&self) -> [u8; 4] {
        let Abilities { q, w, e, r } = &self.abilities;
        [q, w, e, r].map(|ability| ability.ability_level)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
struct Abilities {
    q: Ability,
    w: Ability,
    e: Ability,
    r: Ability,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ability {
    ability_level: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_starts_only_after_the_start_event() {
        let started = |json| {
            serde_json::from_str::<EventData>(json)
                .unwrap()
                .has_game_start()
        };
        assert!(!started(r#"{"Events":[]}"#));
        assert!(started(
            r#"{"Events":[{"EventID":0,"EventName":"GameStart","EventTime":0.02}]}"#
        ));
    }

    #[test]
    fn reads_only_level_and_ability_ranks() {
        let player: ActivePlayerSkills = serde_json::from_str(
            r#"{
          "summonerName":"fixture", "level":3, "abilities":{
            "Q":{"abilityLevel":1}, "W":{"abilityLevel":0},
            "E":{"abilityLevel":1}, "R":{"abilityLevel":0}, "Passive":{}
          }
        }"#,
        )
        .unwrap();
        assert_eq!(player.level, 3);
        assert_eq!(player.ranks(), [1, 0, 1, 0]);
    }
}
