#![allow(unsafe_code)] // Win32 window queries and non-activating placement only.

use std::{ffi::c_void, time::Duration};

use lcu::live_client::LiveClient;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::{
    sync::{oneshot, watch},
    time::{MissedTickBehavior, interval},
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
            if let Ok(scale) = game.client.hud_scale().await {
                let (update, skill) = watch::channel(None);
                tokio::join!(
                    poll_skills(&live, &game, enabled.clone(), update),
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
                place(&window, None, None).await;
                if changed.is_err() { return; }
            }
            _ = run_game => {}
        }
    }
}

async fn poll_skills(
    live: &LiveClient,
    game: &Game,
    mut enabled: watch::Receiver<bool>,
    update: watch::Sender<Option<Skill>>,
) {
    let mut playing = game.in_progress.subscribe();
    let mut poll = interval(Duration::from_secs(1));
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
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
                    result = live.active_player_skills() => result.ok(),
                };
                update.send_replace(player.and_then(|player| game.plan.next_skill(player.level, player.ranks())));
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
    let mut previous = None;
    loop {
        frames.tick().await;
        let target = if *enabled.borrow() && *playing.borrow() {
            (*skill.borrow()).map(|skill| (scale, skill))
        } else {
            None
        };
        if target.is_some() || previous.is_some() {
            previous = place(window, target, previous).await;
        }
    }
}

async fn place(
    window: &WebviewWindow,
    target: Option<(f64, Skill)>,
    previous: Option<ButtonRect>,
) -> Option<ButtonRect> {
    let ui_window = window.clone();
    let (send, receive) = oneshot::channel();
    window
        .run_on_main_thread(move || {
            if send.is_closed() {
                return;
            }
            let rect = ui_window.hwnd().ok().and_then(|hwnd| {
                let hwnd = hwnd.0;
                if let Some((scale, skill)) = target
                    && let Some(rect) = foreground_button(scale, skill)
                    && is_click_through(hwnd)
                    && ((previous == Some(rect) && is_placed(hwnd, rect)) || show_at(hwnd, rect))
                {
                    return Some(rect);
                }
                // SAFETY: the HWND is from our Tauri window on its owning UI thread.
                unsafe { ShowWindow(hwnd, SW_HIDE) };
                None
            });
            let _ = send.send(rect);
        })
        .ok()?;
    receive.await.ok().flatten()
}

fn foreground_button(scale: f64, skill: Skill) -> Option<ButtonRect> {
    let mut title = [0; 64];
    let mut client = Rect::default();
    let mut origin = Point::default();
    // SAFETY: user32 writes only to these initialized buffers for the HWND it supplies.
    unsafe {
        let game = GetForegroundWindow();
        let length = GetWindowTextW(game, title.as_mut_ptr(), title.len() as i32) as usize;
        if !title
            .get(..length)?
            .iter()
            .copied()
            .eq("League of Legends (TM) Client".encode_utf16())
            || GetClientRect(game, &mut client) == 0
            || ClientToScreen(game, &mut origin) == 0
            || GetForegroundWindow() != game
        {
            return None;
        }
    }

    // Tauri's Windows UI thread is per-monitor DPI aware. ClientToScreen gives
    // the physical desktop origin, including negative coordinates on other monitors.
    let width = client.right - client.left;
    let height = client.bottom - client.top;
    let mut rect = button_rect(width, height, scale, skill);
    if rect.size <= 0
        || rect.x < 0
        || rect.y < 0
        || rect.x + rect.size > width
        || rect.y + rect.size > height
    {
        return None;
    }
    rect.x += origin.x;
    rect.y += origin.y;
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

fn is_placed(hwnd: Hwnd, button: ButtonRect) -> bool {
    let expected = window_rect(button);
    let mut rect = Rect::default();
    // SAFETY: this only reads the visibility and rectangle of our own window.
    let visible = unsafe { IsWindowVisible(hwnd) != 0 && GetWindowRect(hwnd, &mut rect) != 0 };
    visible
        && rect.left == expected.x
        && rect.top == expected.y
        && rect.right - rect.left == expected.width
        && rect.bottom - rect.top == expected.height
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

#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Default)]
struct Point {
    x: i32,
    y: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetForegroundWindow() -> Hwnd;
    fn GetWindowTextW(hwnd: Hwnd, text: *mut u16, count: i32) -> i32;
    fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn IsWindowVisible(hwnd: Hwnd) -> i32;
    fn ClientToScreen(hwnd: Hwnd, point: *mut Point) -> i32;
    fn GetWindowLongW(hwnd: Hwnd, index: i32) -> i32;
    fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn ShowWindow(hwnd: Hwnd, command: i32) -> i32;
}
