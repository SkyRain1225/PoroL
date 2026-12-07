use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use lcu::ready_check::{AutoAccept, Decision};
use lcu::ws::Subscription;
use lcu::{ChampSelectBench, ChampSelectPick, LcuClient, LcuCredentials, read_lockfile};
use tauri::{AppHandle, Emitter, Listener, Manager};
use tokio::{
    sync::{Notify, watch},
    time::{sleep, timeout},
};

use crate::{lol_install::LolInstall, skill_overlay::Overlay};

enum Phase {
    Disconnected,
    Connected(String),
    Unavailable,
}

fn automatic_update_allowed(phase: &Phase) -> bool {
    match phase {
        Phase::Disconnected => true,
        Phase::Unavailable => false,
        Phase::Connected(phase) => !matches!(
            phase.as_str(),
            "Matchmaking" | "ReadyCheck" | "ChampSelect" | "GameStart" | "InProgress" | "Reconnect"
        ),
    }
}

#[derive(Default)]
pub struct GamePhase {
    observed: watch::Sender<Option<(Instant, Phase)>>,
    refresh: Notify,
}

impl GamePhase {
    fn record(&self, started: Instant, phase: Phase) {
        self.observed.send_replace(Some((started, phase)));
    }

    pub async fn allows_automatic_update(&self) -> bool {
        let requested = Instant::now();
        let mut observed = self.observed.subscribe();
        self.refresh.notify_one();
        // Require a poll started after this request, including on the first app launch.
        matches!(
            timeout(Duration::from_secs(12), observed.wait_for(|sample| {
                sample.as_ref().is_some_and(|(started, _)| *started > requested)
            })).await,
            Ok(Ok(sample)) if sample.as_ref().is_some_and(|(_, phase)| automatic_update_allowed(phase))
        )
    }
}

pub fn start(app: AppHandle) {
    // Tauri events are not buffered while the frontend is mounting.
    let handle = app.clone();
    let settings = app.state::<crate::AutoAcceptSettings>().subscribe();
    app.once("lcu-listeners-ready", move |_| {
        tauri::async_runtime::spawn(watch(handle, settings));
    });
}

#[derive(Default)]
struct Selection {
    active: bool,
    last: Option<ChampSelectPick>,
    bench: Option<ChampSelectBench>,
    unsupported: Option<(i32, String, i32)>,
}

#[derive(Clone, serde::Serialize)]
struct PickEvent {
    #[serde(flatten)]
    pick: ChampSelectPick,
    revision: u32,
}

impl Selection {
    fn update_bench(&mut self, app: &AppHandle, bench: Option<ChampSelectBench>) {
        if self.bench != bench && app.emit("lcu-bench", &bench).is_ok() {
            self.bench = bench;
        }
    }

    fn end(&mut self, app: &AppHandle) {
        if self.active {
            let _ = app.emit("lcu-champ-select-end", ());
        }
        *self = Self::default();
    }

    async fn poll(
        &mut self,
        app: &AppHandle,
        client: &LcuClient,
        phase: &str,
        overlay: &Overlay,
    ) -> lcu::Result<()> {
        if phase != "ChampSelect" {
            self.end(app);
            return Ok(());
        }
        if !self.active {
            let _ = app.emit("lcu-champ-select-start", ());
        }
        self.active = true;
        let game = client.gameflow().await?;
        let Some(mode) = game.kind() else {
            self.update_bench(app, None);
            overlay.invalidate_pick();
            let (queue, mode, map) = game.queue_info();
            let info = (queue, mode.to_owned(), map);
            if self.unsupported.as_ref() != Some(&info) {
                eprintln!("Unsupported LCU queue {queue}, gameMode {mode}, map {map}");
                self.unsupported = Some(info);
            }
            return Ok(());
        };
        self.unsupported = None;
        let (pick, bench) = client.pick_and_bench(mode).await?;
        self.update_bench(app, bench);
        if let Some(pick) = pick {
            let revision = overlay.observe_pick(pick);
            if self.last != Some(pick) {
                if app
                    .emit("lcu-champ-select", PickEvent { pick, revision })
                    .is_ok()
                {
                    self.last = Some(pick);
                }
            }
        } else {
            overlay.invalidate_pick();
        }
        Ok(())
    }
}

struct Connection {
    ready_since: Option<Instant>,
    credentials: LcuCredentials,
    client: Arc<LcuClient>,
    connected: watch::Receiver<bool>,
    worker: tokio::task::JoinHandle<()>,
}

impl Connection {
    fn new(credentials: LcuCredentials) -> lcu::Result<Self> {
        let client = Arc::new(LcuClient::new(credentials.clone())?);
        let (updates, connected) = watch::channel(false);
        let worker = tokio::spawn(subscribe(credentials.clone(), updates));
        Ok(Self {
            ready_since: None,
            credentials,
            client,
            connected,
            worker,
        })
    }

    async fn poll_ready_check(
        &mut self,
        phase: &str,
        settings: &watch::Receiver<AutoAccept>,
    ) -> lcu::Result<Option<Duration>> {
        if phase != "ReadyCheck" {
            self.ready_since = None;
            return Ok(None);
        }
        let since = *self.ready_since.get_or_insert_with(Instant::now);
        if !settings.borrow().enabled {
            return Ok(None);
        }
        let check = self.client.ready_check().await?;
        let decision = check.decision(*settings.borrow(), since.elapsed());
        match decision {
            Decision::Wait(delay) => Ok(Some(delay)),
            Decision::Accept => {
                self.client.accept_ready_check().await?;
                Ok(None)
            }
            Decision::Ignore => Ok(None),
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

async fn subscribe(credentials: LcuCredentials, updates: watch::Sender<bool>) {
    loop {
        if let Ok(Ok(mut socket)) =
            timeout(Duration::from_secs(5), Subscription::connect(&credentials)).await
        {
            // Each send wakes the watcher, even if the connected flag is already true.
            updates.send_replace(true);
            while socket.next_change().await.is_ok() {
                updates.send_replace(true);
            }
            updates.send_replace(false);
        }
        sleep(Duration::from_secs(3)).await;
    }
}

async fn watch(app: AppHandle, mut settings: watch::Receiver<AutoAccept>) {
    let install = app.state::<LolInstall>();
    let game_phase = app.state::<GamePhase>();
    let overlay = app.state::<Overlay>();
    let mut last_lockfile = None;
    let mut connection: Option<Connection> = None;
    let mut selection = Selection::default();
    let mut preference = app.state::<crate::autolaunch::Preference>().subscribe();
    if preference.wait_for(Option::is_some).await.is_err() {
        return;
    }
    // Keep this across socket failures and transiently missing lockfiles.
    let mut last_session = None;
    loop {
        let started = Instant::now();
        let lockfile = install.folder().join("lockfile");
        if last_lockfile.as_ref() != Some(&lockfile) {
            overlay.reset();
            selection.end(&app);
            connection = None;
        }
        let mut delay = Duration::from_millis(1500);
        let credentials = read_lockfile(&lockfile);
        last_lockfile = Some(lockfile);
        match credentials {
            Ok(Some(credentials)) => {
                if connection.as_ref().map(|c| &c.credentials) != Some(&credentials) {
                    overlay.reset();
                    selection.end(&app);
                    connection = Connection::new(credentials).ok();
                }
                if let Some(c) = &mut connection {
                    // Events received during this poll stay pending for the next pass.
                    let connected = *c.connected.borrow_and_update();
                    settings.borrow_and_update();
                    let phase = c.client.phase().await;
                    game_phase.record(
                        started,
                        match &phase {
                            Ok(phase) => Phase::Connected(phase.clone()),
                            Err(_) => Phase::Unavailable,
                        },
                    );
                    if let Ok(phase) = phase {
                        overlay.update_phase(&phase, &c.client);
                        if last_session.as_ref() != Some(&c.credentials) {
                            last_session = Some(c.credentials.clone());
                            if *preference.borrow() == Some(true) {
                                crate::autolaunch::open(&app);
                            }
                        }
                        if selection
                            .poll(&app, &c.client, &phase, &overlay)
                            .await
                            .is_err()
                        {
                            overlay.invalidate_pick();
                            selection.update_bench(&app, None);
                        }
                        if let Ok(Some(remaining)) = c.poll_ready_check(&phase, &settings).await {
                            delay = remaining;
                        }
                    } else {
                        overlay.pause_game();
                        selection.update_bench(&app, None);
                    }
                    if selection.active && !connected {
                        delay = Duration::from_millis(250);
                    }
                } else {
                    game_phase.record(started, Phase::Unavailable);
                }
            }
            Ok(None) => {
                overlay.reset();
                selection.end(&app);
                connection = None;
                game_phase.record(started, Phase::Disconnected);
                delay = Duration::from_secs(5);
            }
            Err(_) => {
                overlay.pause_game();
                selection.update_bench(&app, None);
                game_phase.record(started, Phase::Unavailable);
            }
        }
        if let Some(c) = &mut connection {
            tokio::select! {
                _ = sleep(delay) => {},
                _ = game_phase.refresh.notified() => {},
                _ = settings.changed() => {},
                result = c.connected.changed() => {
                    if result.is_err() {
                        overlay.reset();
                        connection = None;
                    }
                }
            }
        } else {
            tokio::select! {
                _ = sleep(delay) => {},
                _ = game_phase.refresh.notified() => {},
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn automatic_update_waits_for_a_fresh_poll() {
        let phase = GamePhase::default();
        for previous in [None, Some(Phase::Disconnected)] {
            phase
                .observed
                .send_replace(previous.map(|phase| (Instant::now(), phase)));
            let (allowed, ()) = tokio::join!(phase.allows_automatic_update(), async {
                phase.refresh.notified().await;
                phase.record(Instant::now(), Phase::Connected("InProgress".into()));
            });
            assert!(!allowed);
        }
    }

    #[test]
    fn automatic_update_waits_during_active_game_phases() {
        for phase in [
            "Matchmaking",
            "ReadyCheck",
            "ChampSelect",
            "GameStart",
            "InProgress",
            "Reconnect",
        ] {
            assert!(
                !automatic_update_allowed(&Phase::Connected(phase.into())),
                "{phase}"
            );
        }
    }

    #[test]
    fn automatic_update_allows_idle_phases_and_disconnection() {
        for phase in ["None", "Lobby", "EndOfGame"] {
            assert!(
                automatic_update_allowed(&Phase::Connected(phase.into())),
                "{phase}"
            );
        }
        assert!(automatic_update_allowed(&Phase::Disconnected));
        assert!(!automatic_update_allowed(&Phase::Unavailable));
    }
}
