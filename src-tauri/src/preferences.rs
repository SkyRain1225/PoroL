use std::{io, path::Path, sync::Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::{AutoAcceptSettings, autolaunch, skill_overlay::Overlay};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    auto_launch: bool,
    auto_update: bool,
    auto_accept: bool,
    auto_accept_delay: u8,
    auto_rune: bool,
    auto_item: bool,
    auto_spell: bool,
    overlay_enabled: bool,
    skill_overlay: bool,
    augment_overlay: bool,
}

#[derive(Default)]
pub struct Store(Mutex<Option<Preferences>>);

fn path(app: &AppHandle) -> tauri::Result<std::path::PathBuf> {
    Ok(app
        .path()
        .app_local_data_dir()?
        .join(if cfg!(debug_assertions) {
            "preferences-dev.json"
        } else {
            "preferences.json"
        }))
}

fn write(path: &Path, prefs: &Preferences) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut temp, prefs)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

fn apply(app: &AppHandle, previous: Option<&Preferences>, prefs: &Preferences) {
    app.state::<AutoAcceptSettings>()
        .send_replace(lcu::ready_check::AutoAccept::new(
            prefs.auto_accept,
            i64::from(prefs.auto_accept_delay),
        ));
    let overlay = app.state::<Overlay>();
    crate::skill_overlay::set_skill_overlay_enabled(
        prefs.overlay_enabled && prefs.skill_overlay,
        overlay.clone(),
    );
    crate::augment_watch::set_augment_overlay_enabled(
        prefs.overlay_enabled && prefs.augment_overlay,
        overlay,
    );
    // Publishing auto-launch also unblocks the LCU watcher.
    if previous.is_none_or(|old| old.auto_launch != prefs.auto_launch)
        && autolaunch::set_auto_launch(prefs.auto_launch, app.clone(), app.state()).is_err()
    {
        eprintln!("Could not update Windows startup preference");
    }
    if previous.is_none() && prefs.auto_update {
        crate::start_auto_update(app.clone());
    }
}

pub fn load(app: &AppHandle) -> bool {
    let Some(mut prefs) = path(app)
        .ok()
        .and_then(|file| std::fs::read(file).ok())
        .and_then(|bytes| serde_json::from_slice::<Preferences>(&bytes).ok())
    else {
        return false;
    };
    prefs.auto_accept_delay = prefs.auto_accept_delay.min(8);
    apply(app, None, &prefs);
    app.state::<Store>().0.lock().unwrap().replace(prefs);
    true
}

// Only the first launch (or an unreadable file) needs the legacy WebView storage.
#[tauri::command]
pub fn initialize_preferences(
    app: AppHandle,
    store: State<'_, Store>,
    legacy: Preferences,
) -> Preferences {
    let mut current = store.0.lock().unwrap();
    if let Some(saved) = current.as_ref() {
        return saved.clone();
    }
    let mut prefs = legacy;
    prefs.auto_accept_delay = prefs.auto_accept_delay.min(8);
    if !path(&app).is_ok_and(|file| write(&file, &prefs).is_ok()) {
        eprintln!("Could not migrate settings");
    }
    apply(&app, None, &prefs);
    current.replace(prefs.clone());
    prefs
}

#[tauri::command]
pub fn save_preferences(
    app: AppHandle,
    store: State<'_, Store>,
    mut prefs: Preferences,
) -> Result<(), String> {
    let mut current = store.0.lock().unwrap();
    prefs.auto_accept_delay = prefs.auto_accept_delay.min(8);
    if current.as_ref() == Some(&prefs) {
        return Ok(());
    }
    apply(&app, current.as_ref(), &prefs);
    current.replace(prefs.clone());
    let file = path(&app).map_err(|e| e.to_string())?;
    write(&file, &prefs).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_disabled_settings_across_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("preferences.json");
        let mut prefs: Preferences = serde_json::from_str(
            r#"{
            "autoLaunch":true,"autoUpdate":false,"autoAccept":false,"autoAcceptDelay":8,
            "autoRune":false,"autoItem":true,"autoSpell":false,"overlayEnabled":true,
            "skillOverlay":false,"augmentOverlay":true
        }"#,
        )
        .unwrap();
        write(&file, &prefs).unwrap();
        prefs.auto_launch = false;
        write(&file, &prefs).unwrap();
        assert_eq!(
            serde_json::from_slice::<Preferences>(&std::fs::read(file).unwrap()).unwrap(),
            prefs
        );
    }
}
