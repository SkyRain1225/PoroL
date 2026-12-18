use std::time::{Duration, Instant};
use tauri::{
    AppHandle, Emitter, Manager, State, WebviewWindowBuilder,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_autostart::ManagerExt;
use tokio::sync::watch;

pub const BACKGROUND: &str = "--background";
// None until native settings are loaded or the legacy settings have been imported.
pub type Preference = watch::Sender<Option<bool>>;

#[derive(Default)]
pub struct MainWindow {
    pub ready: watch::Sender<bool>,
    idle: std::sync::Mutex<Idle>,
}

#[derive(Default)]
struct Idle {
    since: Option<Instant>,
    migrating: bool,
}

impl Idle {
    fn expired(&mut self, disconnected: bool, now: Instant) -> bool {
        if !disconnected {
            *self = Self::default();
            return false;
        }
        self.migrating
            || now.duration_since(*self.since.get_or_insert(now)) >= Duration::from_secs(180)
    }
}

#[cfg(windows)]
pub fn instance_lock_file(name: &str) -> std::io::Result<std::fs::File> {
    let local = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| std::io::Error::other("LOCALAPPDATA is unavailable"))?;
    let dir = std::path::PathBuf::from(local).join("com.porol.app");
    std::fs::create_dir_all(&dir)?;
    std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(name))
}

#[cfg(windows)]
fn enable_startup(app: &AppHandle) -> Result<(), tauri_plugin_autostart::Error> {
    use std::{ffi::OsString, os::windows::process::CommandExt, process::Command};

    // auto-launch 0.5 writes the executable unquoted. Supply the complete REG_SZ.
    let mut command = OsString::from("\"");
    command.push(std::env::current_exe()?);
    command.push(format!("\" {BACKGROUND}"));
    let system_root = std::env::var_os("SystemRoot")
        .ok_or_else(|| std::io::Error::other("SystemRoot is unavailable"))?;
    let reg = std::path::PathBuf::from(system_root).join("System32/reg.exe");
    let set = |key: &str, kind: &str, value: &std::ffi::OsStr| -> std::io::Result<()> {
        let output = Command::new(&reg)
            .args(["add", key, "/v", &app.package_info().name, "/t", kind, "/d"])
            .arg(value)
            .arg("/f")
            .creation_flags(0x08000000)
            .output()?;
        if output.status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(
                String::from_utf8_lossy(&output.stderr).into_owned(),
            ))
        }
    };
    set(
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
        "REG_SZ",
        &command,
    )?;
    if !app.autolaunch().is_enabled()? {
        // Preserve the plugin's re-enable behavior after a Task Manager override.
        set(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
            "REG_BINARY",
            "020000000000000000000000".as_ref(),
        )?;
    }
    Ok(())
}

pub fn set_auto_launch(
    enabled: bool,
    app: AppHandle,
    preference: State<'_, Preference>,
) -> Result<(), tauri_plugin_autostart::Error> {
    preference.send_replace(Some(enabled));
    if !cfg!(debug_assertions) {
        let startup = app.autolaunch();
        if enabled {
            // Refresh the executable path, including when PoroL has moved.
            #[cfg(windows)]
            enable_startup(&app)?;
            #[cfg(not(windows))]
            startup.enable()?;
        } else if let Err(error) = startup.disable() {
            // A disabled Windows startup item can still have a Run entry.
            // Always attempt removal, but an already absent entry is fine.
            if startup.is_enabled()? {
                return Err(error);
            }
        }
    }
    Ok(())
}

pub fn ensure(app: &AppHandle, show: bool) -> tauri::Result<()> {
    let state = app.state::<MainWindow>();
    let window = if let Some(window) = app.get_webview_window("main") {
        window
    } else {
        let config = &app.config().app.windows[0];
        state.ready.send_replace(false);
        WebviewWindowBuilder::from_config(app, config)?.build()?
    };
    if show {
        *state.idle.lock().unwrap() = Idle::default();
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = window.emit("main-visible", true);
    }
    Ok(())
}

pub fn open(app: &AppHandle) {
    schedule_open(app, true);
}

pub fn schedule_open(app: &AppHandle, show: bool) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(e) = ensure(&handle, show) {
            eprintln!("Could not open main window: {e}");
        }
    });
}

pub fn migrate_hidden(app: &AppHandle) -> tauri::Result<()> {
    app.state::<MainWindow>().idle.lock().unwrap().migrating = true;
    ensure(app, false)
}

// Called after each lockfile check. Only a confirmed absence counts as idle.
pub fn check_idle(app: &AppHandle, disconnected: bool) {
    let state = app.state::<MainWindow>();
    if !disconnected {
        *state.idle.lock().unwrap() = Idle::default();
        return;
    }
    if app.get_webview_window("main").is_none() {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(window) = handle.get_webview_window("main") else {
            return;
        };
        let state = handle.state::<MainWindow>();
        if !state
            .idle
            .lock()
            .unwrap()
            .expired(matches!(window.is_visible(), Ok(false)), Instant::now())
        {
            return;
        }
        let guard = handle.state::<crate::InstallGuard>();
        let Ok(_permit) = guard.0.try_acquire() else {
            return;
        };
        if window.destroy().is_ok() {
            *state.idle.lock().unwrap() = Idle::default();
            state.ready.send_replace(false);
        }
    });
}

pub fn close(window: &tauri::Window) {
    if *window.state::<Preference>().borrow() == Some(true) {
        let _ = window.hide();
        let _ = window.emit("main-visible", false);
    } else {
        window.app_handle().exit(0);
    }
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "open", "열기", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "종료", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let mut tray = TrayIconBuilder::new()
        .tooltip("PoroL")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => open(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                open(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_three_continuous_minutes_hidden_and_disconnected() {
        let mut idle = Idle::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert!(!idle.expired(true, start));
        assert!(!idle.expired(true, at(179)));
        assert!(!idle.expired(false, at(180)));
        assert!(!idle.expired(true, at(181)));
        assert!(!idle.expired(true, at(360)));
        assert!(idle.expired(true, at(361)));
    }

    #[test]
    fn hidden_migration_releases_immediately_unless_client_connected() {
        let mut idle = Idle {
            migrating: true,
            ..Idle::default()
        };
        assert!(idle.expired(true, Instant::now()));
        assert!(!idle.expired(false, Instant::now()));
        assert!(!idle.expired(true, Instant::now()));
    }
}
