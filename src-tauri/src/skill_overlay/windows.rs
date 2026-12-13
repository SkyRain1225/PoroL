#![allow(unsafe_code)] // Win32 window queries and non-activating placement only.

use std::{ffi::c_void, time::Duration};

use lcu::live_client::LiveClient;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::{
    sync::{oneshot, watch},
    time::{MissedTickBehavior, interval, sleep},
};

use super::{ButtonRect, Game, Overlay, Skill, button_rect, window_rect};

pub fn start(app: &AppHandle) -> tauri::Result<()> {
    let window =
        WebviewWindowBuilder::new(app, "skill-overlay", WebviewUrl::App("index.html".into()))
            .visible(false)
            .focused(false)
            .focusable(false)
            .transparent(true)
            .decorations(false)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .inner_size(1.0, 1.0)
            .build()?;
    window.set_ignore_cursor_events(true)?;

    let overlay = app.state::<Overlay>();
    tauri::async_runtime::spawn(run(
        window,
        overlay.game.subscribe(),
        overlay.enabled.subscribe(),
    ));
    Ok(())
}

async fn run(
    window: WebviewWindow,
    mut games: watch::Receiver<Option<std::sync::Arc<Game>>>,
    enabled: watch::Receiver<bool>,
) {
    let Ok(live) = LiveClient::new() else { return };
    loop {
        let game = match games.wait_for(Option::is_some).await {
            Ok(game) => game.as_ref().unwrap().clone(),
            Err(_) => return,
        };
        let run_game = async {
            let plan = game
                .plan
                .subscribe()
                .wait_for(Option::is_some)
                .await
                .ok()
                .and_then(|plan| plan.clone());
            if let Some(plan) = plan {
                // 조회가 실패해도 이 게임이 끝날 때까지 다시 시도한다.
                let mut logged = false;
                let scale = loop {
                    match game.client.hud_scale().await {
                        Ok(scale) => break scale,
                        Err(error) => {
                            if !logged {
                                eprintln!("[skill-overlay] HUD scale read failed: {error}");
                                logged = true;
                            }
                            sleep(Duration::from_secs(5)).await;
                        }
                    }
                };
                let (update, skill) = watch::channel(None);
                tokio::join!(
                    poll_skills(&live, &game, &plan, enabled.clone(), update),
                    draw(
                        &window,
                        scale,
                        game.in_progress.subscribe(),
                        enabled.clone(),
                        skill
                    ),
                );
            }
            std::future::pending::<()>().await;
        };
        // Leaving the game also cancels any outstanding loopback request.
        tokio::select! {
            biased;
            changed = games.changed() => {
                place(&window, None).await;
                if changed.is_err() { return; }
            }
            _ = run_game => {}
        }
    }
}

async fn poll_skills(
    live: &LiveClient,
    game: &Game,
    plan: &super::Plan,
    mut enabled: watch::Receiver<bool>,
    update: watch::Sender<Option<Skill>>,
) {
    let mut playing = game.in_progress.subscribe();
    let mut poll = interval(Duration::from_millis(500));
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // Stays true once seen, so the event list is not fetched again this game.
    let mut started = false;
    loop {
        tokio::select! {
            _ = enabled.changed() => { update.send_replace(None); }
            _ = playing.changed() => { update.send_replace(None); }
            _ = poll.tick() => {
                if !*enabled.borrow_and_update() || !*playing.borrow_and_update() {
                    continue;
                }
                let player = tokio::select! {
                    biased;
                    _ = enabled.changed() => None,
                    _ = playing.changed() => None,
                    result = async {
                        if !started {
                            started = live.game_started().await.unwrap_or(false);
                        }
                        if started {
                            live.active_player_skills().await.ok()
                        } else {
                            None
                        }
                    } => result,
                };
                update.send_replace(player.and_then(|player| plan.next_skill(player.level, player.ranks())));
            }
        }
    }
}

async fn draw(
    window: &WebviewWindow,
    scale: f64,
    playing: watch::Receiver<bool>,
    enabled: watch::Receiver<bool>,
    skill: watch::Receiver<Option<Skill>>,
) {
    let mut frames = interval(Duration::from_millis(100));
    frames.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut shown = false;
    loop {
        frames.tick().await;
        let target = if *enabled.borrow() && *playing.borrow() {
            (*skill.borrow()).map(|skill| (scale, skill))
        } else {
            None
        };
        if target.is_some() || shown {
            shown = place(window, target).await;
        }
    }
}

/// Returns whether the overlay is showing.
async fn place(window: &WebviewWindow, target: Option<(f64, Skill)>) -> bool {
    let ui_window = window.clone();
    let (send, receive) = oneshot::channel();
    window
        .run_on_main_thread(move || {
            if send.is_closed() {
                return;
            }
            let shown = ui_window.hwnd().is_ok_and(|hwnd| {
                let hwnd = hwnd.0;
                // Re-assert topmost every frame: the game can cover the overlay
                // without moving or hiding it, which only Alt+Tab used to fix.
                if let Some((scale, skill)) = target
                    && let Some(rect) = foreground_button(scale, skill)
                    && is_click_through(hwnd)
                    && show_at(hwnd, rect)
                {
                    return true;
                }
                // SAFETY: the HWND is from our Tauri window on its owning UI thread.
                unsafe { ShowWindow(hwnd, SW_HIDE) };
                false
            });
            let _ = send.send(shown);
        })
        .is_ok()
        && receive.await.unwrap_or(false)
}

fn foreground_button(scale: f64, skill: Skill) -> Option<ButtonRect> {
    let game = augment_overlay::windows::GameWindow::foreground()?;
    let (width, height) = (game.width as i32, game.height as i32);
    let mut rect = button_rect(width, height, scale, skill);
    if rect.size <= 0
        || rect.x < 0
        || rect.y < 0
        || rect.x + rect.size > width
        || rect.y + rect.size > height
    {
        return None;
    }
    rect.x += game.x;
    rect.y += game.y;
    Some(rect)
}

type Hwnd = *mut c_void;
const GWL_EXSTYLE: i32 = -20;
const WS_EX_TRANSPARENT: i32 = 0x20;
const WS_EX_LAYERED: i32 = 0x80000;
const WS_EX_NOACTIVATE: i32 = 0x08000000;
const HWND_TOPMOST: Hwnd = -1isize as Hwnd;
const SW_HIDE: i32 = 0;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_SHOWWINDOW: u32 = 0x0040;

fn is_click_through(hwnd: Hwnd) -> bool {
    // SAFETY: this only reads the extended styles of our own window.
    let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) };
    let required = WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE;
    style & required == required
}

fn show_at(hwnd: Hwnd, button: ButtonRect) -> bool {
    let rect = window_rect(button);
    // SAFETY: this only moves, sizes, and shows our own window, without activation.
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        ) != 0
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowLongW(hwnd: Hwnd, index: i32) -> i32;
    fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn ShowWindow(hwnd: Hwnd, command: i32) -> i32;
}
