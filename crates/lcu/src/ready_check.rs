use std::time::Duration;

use reqwest::Method;
use serde::Deserialize;

use crate::{LcuClient, Result, decode};

#[derive(Clone, Copy, Default)]
pub struct AutoAccept {
    pub enabled: bool,
    delay_secs: u8,
}

impl AutoAccept {
    pub fn new(enabled: bool, delay_secs: i64) -> Self {
        Self {
            enabled,
            delay_secs: delay_secs.clamp(0, 8) as u8,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadyCheck {
    state: String,
    player_response: String,
    timer: Option<f64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Accept,
    Wait(Duration),
    Ignore,
}

impl ReadyCheck {
    pub fn decision(&self, settings: AutoAccept, observed: Duration) -> Decision {
        if !settings.enabled || self.state != "InProgress" || self.player_response != "None" {
            return Decision::Ignore;
        }
        let elapsed = self
            .timer
            .unwrap_or_else(|| observed.as_secs_f64())
            .max(0.0);
        let remaining = f64::from(settings.delay_secs) - elapsed;
        if remaining <= 0.0 {
            Decision::Accept
        } else {
            Decision::Wait(Duration::from_secs_f64(remaining.min(0.25)))
        }
    }
}

impl LcuClient {
    pub async fn ready_check(&self) -> Result<ReadyCheck> {
        decode(self.get("/lol-matchmaking/v1/ready-check").await?).await
    }

    pub async fn accept_ready_check(&self) -> Result<()> {
        self.write(Method::POST, "/lol-matchmaking/v1/ready-check/accept", None)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending() -> ReadyCheck {
        serde_json::from_str(r#"{"state":"InProgress","playerResponse":"None"}"#).unwrap()
    }

    #[test]
    fn only_unanswered_active_checks_can_be_accepted() {
        let mut check = pending();
        let on = AutoAccept::new(true, 0);
        assert_eq!(
            check.decision(AutoAccept::default(), Duration::ZERO),
            Decision::Ignore
        );
        assert_eq!(check.decision(on, Duration::ZERO), Decision::Accept);
        for response in ["Accepted", "Declined", "Unknown"] {
            check.player_response = response.into();
            assert_eq!(check.decision(on, Duration::ZERO), Decision::Ignore);
        }
        check.player_response = "None".into();
        check.state = "Invalid".into();
        assert_eq!(check.decision(on, Duration::ZERO), Decision::Ignore);
    }

    #[test]
    fn fractional_timer_takes_precedence_over_local_elapsed_time() {
        let mut check = pending();
        let on = AutoAccept::new(true, 2);
        check.timer = Some(1.875);
        assert_eq!(
            check.decision(on, Duration::from_secs(10)),
            Decision::Wait(Duration::from_millis(125))
        );
        check.timer = Some(2.0);
        assert_eq!(check.decision(on, Duration::ZERO), Decision::Accept);
    }

    #[test]
    fn missing_timer_uses_local_clock_and_clamped_delay() {
        let check = pending();
        let on = AutoAccept::new(true, 20);
        assert_eq!(
            check.decision(on, Duration::from_secs(7)),
            Decision::Wait(Duration::from_millis(250))
        );
        assert_eq!(check.decision(on, Duration::from_secs(8)), Decision::Accept);
        assert_eq!(
            check.decision(AutoAccept::new(true, -1), Duration::ZERO),
            Decision::Accept
        );
    }
}
