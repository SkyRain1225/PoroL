use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use lcu::ready_check::{AutoAccept, Decision};
use lcu::ws::Subscription;
use lcu::{ChampSelectBench, ChampSelectPick, LcuClient, LcuCredentials, PickLane, read_lockfile};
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
    let ready = app.state::<crate::autolaunch::MainWindow>().ready.clone();
    tauri::async_runtime::spawn(watch(handle, settings, ready.subscribe()));
    // Later signals mean the webview reloaded and needs the current state again.
    app.listen("lcu-listeners-ready", move |_| {
        ready.send_replace(true);
    });
}

// Sent on every phase change, after any champ-select-end event from the same poll.
fn report_phase(app: &AppHandle, last: &mut Option<String>, phase: Option<&str>) {
    if last.as_deref() != phase {
        let in_game = matches!(phase, Some("GameStart" | "InProgress" | "Reconnect"));
        let _ = app.emit("lcu-in-game", in_game);
        *last = phase.map(str::to_owned);
    }
}

#[derive(Default)]
struct Selection {
    active: bool,
    last: Option<ChampSelectPick>,
    last_lane: Option<PickLane>,
    bench: Option<ChampSelectBench>,
    locked: Option<bool>,
    unsupported: Option<(i32, String, i32)>,
    // Pick already published before a reload; it must not auto-apply again.
    replay: Option<ChampSelectPick>,
}

#[derive(Clone, serde::Serialize)]
struct PickEvent {
    #[serde(flatten)]
    pick: ChampSelectPick,
    revision: u32,
    replay: bool,
}

impl Selection {
    fn resend(&mut self) {
        *self = Self {
            replay: self.last.or(self.replay),
            ..Self::default()
        };
    }

    fn update_bench(&mut self, app: &AppHandle, bench: Option<ChampSelectBench>) {
        if self.bench != bench && app.emit("lcu-bench", &bench).is_ok() {
            self.bench = bench;
        }
    }

    fn end(&mut self, app: &AppHandle) {
        if self.active {
            let _ = app.emit("lcu-champ-select-end", ());
        }
        if self.locked == Some(true) {
            let _ = app.emit("lcu-champ-select-locked", false);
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
        let mode = game.kind();
        if mode.is_none() {
            self.update_bench(app, None);
            overlay.invalidate_pick();
            let (queue, mode, map) = game.queue_info();
            let info = (queue, mode.to_owned(), map);
            if self.unsupported.as_ref() != Some(&info) {
                eprintln!("Unsupported LCU queue {queue}, gameMode {mode}, map {map}");
                self.unsupported = Some(info);
            }
        } else {
            self.unsupported = None;
        }
        let (pick, bench, lane, locked, flash) = client.pick_and_bench(mode).await?;
        if self.locked != Some(locked) && app.emit("lcu-champ-select-locked", locked).is_ok() {
            self.locked = Some(locked);
        }
        if mode.is_none() {
            return Ok(());
        }
        self.update_bench(app, bench);
        // 자동 스펠이 바꾸기 전의 배치를 읽도록 픽보다 먼저 보낸다.
        if let Some(flash) = flash {
            let _ = app.emit("lcu-flash-key", flash);
        }
        if let Some(pick) = pick {
            let revision = overlay.observe_pick(pick);
            if self.last != Some(pick) {
                let replay = self.replay == Some(pick);
                if app
                    .emit(
                        "lcu-champ-select",
                        PickEvent {
                            pick,
                            revision,
                            replay,
                        },
                    )
                    .is_ok()
                {
                    self.last = Some(pick);
                    self.replay = None;
                }
            }
        } else {
            overlay.invalidate_pick();
            // Once a pick is published, later lane swaps travel with the pick.
            if let Some(lane) = lane
                && self.last.is_none()
                && self.last_lane != Some(lane)
                && app.emit("lcu-champ-select-lane", lane).is_ok()
            {
                self.last_lane = Some(lane);
            }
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

async fn watch(
    app: AppHandle,
    mut settings: watch::Receiver<AutoAccept>,
    mut reloaded: watch::Receiver<bool>,
) {
    let install = app.state::<LolInstall>();
    let game_phase = app.state::<GamePhase>();
    let overlay = app.state::<Overlay>();
    let mut last_lockfile = None;
    let mut connection: Option<Connection> = None;
    let mut selection = Selection::default();
    let mut reported_phase = None;
    let mut reported_error: Option<String> = None;
    let mut preference = app.state::<crate::autolaunch::Preference>().subscribe();
    if preference.wait_for(Option::is_some).await.is_err() {
        return;
    }
    // Keep this across socket failures and transiently missing lockfiles.
    let mut last_session = None;
    loop {
        let started = Instant::now();
        let ui_ready = {
            let ready = reloaded.borrow_and_update();
            if ready.has_changed() {
                selection.resend();
                reported_phase = None;
            }
            *ready
        };
        let lockfile = install.folder().join("lockfile");
        if last_lockfile.as_ref() != Some(&lockfile) {
            overlay.reset();
            selection.end(&app);
            connection = None;
        }
        let mut delay = Duration::from_millis(1500);
        let credentials = read_lockfile(&lockfile);
        crate::autolaunch::check_idle(&app, matches!(credentials, Ok(None)));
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
                        let new_session = last_session.as_ref() != Some(&c.credentials);
                        let missing = !ui_ready && app.get_webview_window("main").is_none();
                        if new_session || missing {
                            last_session = Some(c.credentials.clone());
                            crate::autolaunch::schedule_open(
                                &app,
                                new_session && *preference.borrow() == Some(true),
                            );
                        }
                        // A pick must not count as delivered before the UI can listen.
                        if ui_ready {
                            match selection.poll(&app, &c.client, &phase, &overlay).await {
                                Ok(()) => reported_error = None,
                                Err(error) => {
                                    // 화면에는 안 보이는 실패라 이유가 바뀔 때만 로그에 남긴다.
                                    let error = error.to_string();
                                    if reported_error.as_ref() != Some(&error) {
                                        eprintln!("[champ-select] poll failed in {phase}: {error}");
                                        reported_error = Some(error);
                                    }
                                    overlay.invalidate_pick();
                                    selection.update_bench(&app, None);
                                }
                            }
                            report_phase(&app, &mut reported_phase, Some(&phase));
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
                report_phase(&app, &mut reported_phase, None);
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
                _ = reloaded.changed() => {
                    selection.resend();
                    reported_phase = None;
                },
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
