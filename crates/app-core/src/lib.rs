#![forbid(unsafe_code)]

use std::time::Duration;

use domain::{ChampSelectPhase, ChampSelectSession, ChampionId};
use lcu::LcuApi;
use thiserror::Error;
use tokio::{
    sync::mpsc,
    time::{MissedTickBehavior, interval},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChampSelectEvent {
    Entered(ChampSelectSession),
    ChampionLocked(ChampionId),
    Exited,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum WatcherError {
    #[error("the champ select poll interval must be nonzero")]
    ZeroPollInterval,
    #[error("could not poll champ select")]
    Poll(#[from] lcu::LcuError),
}

pub struct ChampSelectWatcher<A> {
    api: A,
    poll_interval: Duration,
}

impl<A: LcuApi> ChampSelectWatcher<A> {
    pub fn new(api: A, poll_interval: Duration) -> Result<Self, WatcherError> {
        if poll_interval.is_zero() {
            return Err(WatcherError::ZeroPollInterval);
        }
        Ok(Self { api, poll_interval })
    }

    /// Polls immediately and then at the configured interval until the receiver closes
    /// or the first polling error occurs.
    pub async fn run(&self, events: mpsc::Sender<ChampSelectEvent>) -> Result<(), WatcherError> {
        let mut ticks = interval(self.poll_interval);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut previous = None;

        loop {
            tokio::select! {
                biased;
                () = events.closed() => return Ok(()),
                _ = ticks.tick() => {}
            }
            let current = tokio::select! {
                biased;
                () = events.closed() => return Ok(()),
                result = self.api.champ_select_session() => result?,
            };
            for event in transitions(previous.as_ref(), current.as_ref())
                .into_iter()
                .flatten()
            {
                if events.send(event).await.is_err() {
                    return Ok(());
                }
            }
            previous = current;
        }
    }
}

fn transitions(
    previous: Option<&ChampSelectSession>,
    current: Option<&ChampSelectSession>,
) -> [Option<ChampSelectEvent>; 2] {
    let session_event = match (previous, current) {
        (None, Some(session)) => Some(ChampSelectEvent::Entered(session.clone())),
        (Some(_), None) => Some(ChampSelectEvent::Exited),
        _ => None,
    };
    let current_champion = current.and_then(locked_champion);
    let previous_champion = previous.and_then(locked_champion);
    let lock_event = current_champion
        .filter(|champion| Some(*champion) != previous_champion)
        .map(ChampSelectEvent::ChampionLocked);

    [session_event, lock_event]
}

fn locked_champion(session: &ChampSelectSession) -> Option<ChampionId> {
    match session.phase {
        ChampSelectPhase::Picking => None,
        ChampSelectPhase::LockedIn => session.my_champion,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use async_trait::async_trait;
    use domain::Lane;
    use lcu::LcuError;
    use tokio::{sync::Mutex, time::timeout};

    use super::*;

    #[derive(Default)]
    struct FakeLcu(Mutex<VecDeque<Option<ChampSelectSession>>>);

    #[async_trait]
    impl LcuApi for FakeLcu {
        async fn champ_select_session(&self) -> lcu::Result<Option<ChampSelectSession>> {
            self.0
                .lock()
                .await
                .pop_front()
                .ok_or(LcuError::SessionUnavailable)
        }
    }

    #[tokio::test]
    async fn emits_entry_lock_and_exit_only_on_changes() {
        let picking = ChampSelectSession {
            phase: ChampSelectPhase::Picking,
            my_champion: None,
            my_lane: Some(Lane::Mid),
        };
        let hovering = ChampSelectSession {
            my_champion: Some(ChampionId(103)),
            ..picking.clone()
        };
        let locked = ChampSelectSession {
            phase: ChampSelectPhase::LockedIn,
            ..hovering.clone()
        };
        let api = FakeLcu(Mutex::new(VecDeque::from([
            None,
            Some(picking.clone()),
            Some(hovering),
            Some(locked.clone()),
            Some(locked.clone()),
            None,
            None,
            Some(locked.clone()),
        ])));
        let watcher = ChampSelectWatcher::new(api, Duration::from_millis(1)).unwrap();
        let (sender, mut receiver) = mpsc::channel(8);

        assert_eq!(
            timeout(Duration::from_secs(5), watcher.run(sender))
                .await
                .unwrap(),
            Err(WatcherError::Poll(LcuError::SessionUnavailable))
        );

        let mut events = Vec::new();
        while let Some(event) = receiver.recv().await {
            events.push(event);
        }
        assert_eq!(
            events,
            [
                ChampSelectEvent::Entered(picking),
                ChampSelectEvent::ChampionLocked(ChampionId(103)),
                ChampSelectEvent::Exited,
                ChampSelectEvent::Entered(locked),
                ChampSelectEvent::ChampionLocked(ChampionId(103)),
            ]
        );
    }

    #[tokio::test]
    async fn receiver_closure_stops_polling() {
        let watcher = ChampSelectWatcher::new(FakeLcu::default(), Duration::from_secs(1)).unwrap();
        let (sender, receiver) = mpsc::channel(1);
        drop(receiver);
        assert_eq!(watcher.run(sender).await, Ok(()));
    }

    #[test]
    fn rejects_zero_poll_interval() {
        assert!(matches!(
            ChampSelectWatcher::new(FakeLcu::default(), Duration::ZERO),
            Err(WatcherError::ZeroPollInterval)
        ));
    }
}
