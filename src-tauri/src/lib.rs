#![deny(unsafe_code)]

mod augment_watch;
mod autolaunch;
mod game_data;
mod lcu_watch;
mod lol_install;
mod match_search;
mod portrait;
mod preferences;
mod skill_overlay;

use std::{sync::Mutex, time::Duration};

use data::{
    CachedTierSource, PatchVersion, TierFilter, TierSource,
    blitz_arena::{ArenaAugment, BlitzArena},
    counters::{ChampionCounters, LolpsCounters},
    lolps::LolpsTierSource,
    patch_history::PatchChange,
    lolps_build::{self, RiftBuild},
    lolps_synergy::{self, SynergyGroup},
    opgg::{self, Opgg},
    patch_notes::{self, PatchNotes},
};
use domain::{ChampionId, ItemSet, Lane};
use lcu::item_sets::{ItemSetApplier, ItemSetError};
use lcu::runes::{ApplyError, RuneApplier, RuneApplyContext, RunePage};
use lcu::spells::{FlashKey, SpellApplier, SpellError};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use lol_install::LolInstall;

#[derive(serde::Deserialize)]
struct RiotId {
    name: String,
    tag: String,
}

#[tauri::command]
async fn ingame_snapshot(
    tiers: State<'_, TierState>,
    install: State<'_, LolInstall>,
    riot_id: Option<RiotId>,
) -> Result<Option<serde_json::Value>, String> {
    let (name, tag) = match riot_id {
        Some(id) => (id.name, id.tag),
        None => {
            let unavailable = |_| "현재 소환사를 확인할 수 없습니다.".to_owned();
            let credentials = lcu::read_lockfile(&install.folder().join("lockfile"))
                .map_err(unavailable)?
                .ok_or("리그 오브 레전드 클라이언트를 찾을 수 없습니다.")?;
            lcu::LcuClient::new(credentials).map_err(unavailable)?
                .current_riot_id().await.map_err(unavailable)?
        }
    };
    let (name, tag) = data::opgg_games::normalize_riot_id(&name, &tag).map_err(|e| e.to_string())?;
    tiers.source()?.ingame_snapshot(&name, &tag).await.map_err(|e| e.to_string())
}

type AutoAcceptSettings = tokio::sync::watch::Sender<lcu::ready_check::AutoAccept>;
type LobbyState = tokio::sync::Mutex<lcu::lobby::LobbyReader>;

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
enum TeamLobby {
    Offline,
    NoLobby,
    Ready {
        participants: Vec<lcu::lobby::Participant>,
    },
}

#[tauri::command]
async fn team_lobby(
    install: State<'_, LolInstall>,
    lobby: State<'_, LobbyState>,
) -> Result<TeamLobby, &'static str> {
    let mut reader = lobby.lock().await;
    let unavailable = |_| "사용자 설정 방을 확인하지 못했습니다.";
    let Some(credentials) =
        lcu::read_lockfile(&install.folder().join("lockfile")).map_err(unavailable)?
    else {
        return Ok(TeamLobby::Offline);
    };
    let client = lcu::LcuClient::new(credentials).map_err(unavailable)?;
    match reader.read(&client).await {
        Ok(Some(participants)) => Ok(TeamLobby::Ready { participants }),
        Ok(None) => Ok(TeamLobby::NoLobby),
        Err(lcu::LcuError::ClientUnavailable) => Ok(TeamLobby::Offline),
        Err(error) => Err(unavailable(error)),
    }
}

/// 실시간 화면의 "다시 감지"가 게임 중일 때 쓴다. 읽기만 한다.
#[tauri::command]
async fn in_game_pick(
    install: State<'_, LolInstall>,
) -> Result<Option<lcu::ChampSelectPick>, &'static str> {
    let unavailable = "게임 정보를 확인할 수 없습니다.";
    let credentials = lcu::read_lockfile(&install.folder().join("lockfile"))
        .map_err(|_| unavailable)?
        .ok_or(unavailable)?;
    lcu::LcuClient::new(credentials)
        .map_err(|_| unavailable)?
        .in_game_pick()
        .await
        .map_err(|_| unavailable)
}

#[tauri::command]
async fn bench_swap(champion_id: i32, install: State<'_, LolInstall>) -> Result<(), &'static str> {
    let credentials = lcu::read_lockfile(&install.folder().join("lockfile"))
        .map_err(|_| "챔피언 선택 정보를 확인할 수 없습니다.")?
        .ok_or("챔피언 선택 정보를 확인할 수 없습니다.")?;
    lcu::LcuClient::swap_bench(credentials, champion_id)
        .await
        .map_err(|_| "챔피언을 교체하지 못했습니다.")
}

#[tauri::command]
async fn apply_rune_page(
    seq: u64,
    champion_id: Option<ChampionId>,
    manual: Option<bool>,
    name: String,
    primary_style_id: u32,
    sub_style_id: u32,
    selected_perk_ids: Vec<u32>,
    state: State<'_, RuneApplier>,
    install: State<'_, LolInstall>,
) -> Result<Option<String>, ApplyError> {
    let context = match (champion_id, manual.unwrap_or(false)) {
        (Some(id), false) if id.0 != 0 => RuneApplyContext::ChampSelect(id.0),
        (None, true) => RuneApplyContext::Manual,
        _ => return Err(ApplyError::InvalidPage),
    };
    let page = RunePage {
        name,
        primary_style_id,
        sub_style_id,
        selected_perk_ids: selected_perk_ids
            .try_into()
            .map_err(|_| ApplyError::InvalidPage)?,
    };
    let path = install.folder().join("lockfile");
    let credentials = lcu::read_lockfile(&path)?.ok_or(ApplyError::Unavailable)?;
    state.submit(seq, credentials, page, context).await
}

#[tauri::command]
async fn apply_item_set(
    seq: u64,
    champion_id: ChampionId,
    mode: lcu::GameKind,
    item_set: ItemSet,
    state: State<'_, ItemSetApplier>,
    install: State<'_, LolInstall>,
) -> Result<(), ItemSetError> {
    let folder = install.folder();
    let map_id = async {
        let unavailable = |_| ItemSetError::Unavailable;
        let credentials = lcu::read_lockfile(&folder.join("lockfile"))
            .map_err(unavailable)?
            .ok_or(ItemSetError::Unavailable)?;
        let client = lcu::LcuClient::new(credentials).map_err(unavailable)?;
        if client.phase().await.map_err(unavailable)? != "ChampSelect" {
            return Err(ItemSetError::Unavailable);
        }
        let game = client.gameflow().await.map_err(unavailable)?;
        let (_, _, map_id) = game.queue_info();
        if game.kind() != Some(mode) || map_id <= 0 {
            return Err(ItemSetError::Unavailable);
        }
        let pick = client.pick(mode).await.map_err(unavailable)?;
        if !pick.is_some_and(|pick| pick.champion_id == champion_id.0) {
            return Err(ItemSetError::Unavailable);
        }
        Ok(map_id as u32)
    };
    state
        .submit(seq, &folder, champion_id, map_id, item_set)
        .await
}

#[tauri::command]
async fn apply_summoner_spells(
    seq: u64,
    champion_id: ChampionId,
    spell_ids: [u32; 2],
    flash_key: FlashKey,
    state: State<'_, SpellApplier>,
    install: State<'_, LolInstall>,
) -> Result<(), SpellError> {
    let path = install.folder().join("lockfile");
    let credentials = lcu::read_lockfile(&path)?.ok_or(SpellError::Unavailable)?;
    state
        .submit(seq, credentials, champion_id, spell_ids, flash_key)
        .await
}

#[tauri::command]
fn cancel_rune_apply(runes: State<'_, RuneApplier>) {
    runes.cancel();
}

#[tauri::command]
fn cancel_item_set_apply(seq: u64, items: State<'_, ItemSetApplier>) {
    items.cancel(seq);
}

#[tauri::command]
fn cancel_spell_apply(seq: u64, spells: State<'_, SpellApplier>) {
    spells.cancel(seq);
}

/// 서버 피드에서 찾은 업데이트. `update_install`이 쓰도록 보관한다.
#[derive(Default)]
struct PendingUpdate(Mutex<Option<poro_update::UpdateInfo>>);

struct InstallGuard(tokio::sync::Semaphore);

#[derive(Default)]
struct AutoInstalling(std::sync::atomic::AtomicBool);

#[tauri::command]
fn auto_installing(status: State<'_, AutoInstalling>) -> bool {
    status.0.load(std::sync::atomic::Ordering::Acquire)
}

fn start_auto_update(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if !matches!(update_check(app.state()).await, Ok(Some(_))) {
            return;
        }
        let set_status = |active| {
            app.state::<AutoInstalling>()
                .0
                .store(active, std::sync::atomic::Ordering::Release);
            let _ = app.emit("auto-installing", active);
        };
        set_status(true);
        if update_install(
            app.clone(),
            Some(true),
            app.state(),
            app.state(),
            app.state(),
        )
        .await
        .is_err()
        {
            set_status(false);
        }
    });
}

#[derive(Serialize)]
struct UpdateNotice {
    version: String,
    notes: String,
}

#[tauri::command]
fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// 새 버전이 있으면 알림 정보를, 없으면 `None`을 돌려준다. 실패 원인은 로그에만 남긴다.
#[tauri::command]
async fn update_check(pending: State<'_, PendingUpdate>) -> Result<Option<UpdateNotice>, String> {
    let found = tauri::async_runtime::spawn_blocking(|| {
        poro_update::try_check(env!("CARGO_PKG_VERSION")).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| {
        eprintln!("update check failed: {error}");
        "update-check-failed".to_string()
    })?;

    let notice = found.as_ref().map(|info| UpdateNotice {
        version: info.version.clone(),
        notes: info.notes.clone(),
    });
    *pending
        .0
        .lock()
        .map_err(|_| "update-state-poisoned".to_string())? = found;
    Ok(notice)
}

/// 확인해 둔 업데이트를 내려받아 교체 헬퍼를 띄우고 앱을 종료한다.
#[tauri::command]
async fn update_install(
    app: AppHandle,
    automatic: Option<bool>,
    pending: State<'_, PendingUpdate>,
    guard: State<'_, InstallGuard>,
    game_phase: State<'_, lcu_watch::GamePhase>,
) -> Result<(), String> {
    let permit = guard
        .0
        .try_acquire()
        .map_err(|_| "update-install-in-progress")?;
    let info = pending
        .0
        .lock()
        .map_err(|_| "update-state-poisoned".to_string())?
        .clone()
        .ok_or_else(|| "no-pending-update".to_string())?;

    let automatic = automatic.unwrap_or(false);
    if automatic && !game_phase.allows_automatic_update().await {
        return Err("update-install-deferred".into());
    }

    let install_error = |error| {
        eprintln!("update install failed: {error}");
        "update-install-failed".to_string()
    };
    let staged =
        tauri::async_runtime::spawn_blocking(move || poro_update::download_and_stage(&info))
            .await
            .map_err(|error| error.to_string())?
            .map_err(install_error)?;
    if automatic && !game_phase.allows_automatic_update().await {
        return Err("update-install-deferred".into());
    }
    tauri::async_runtime::spawn_blocking(move || staged.apply_and_restart())
        .await
        .map_err(|error| error.to_string())?
        .map_err(install_error)?;

    permit.forget(); // Keep the installer exclusive until the old process exits.
    app.exit(0);
    Ok(())
}

struct TierState(Option<LolpsSources>);

struct LolpsSources {
    tiers: CachedTierSource<LolpsTierSource>,
    counters: LolpsCounters,
}

impl TierState {
    fn source(&self) -> Result<&CachedTierSource<LolpsTierSource>, String> {
        self.0
            .as_ref()
            .map(|sources| &sources.tiers)
            .ok_or_else(|| "tier-source-unavailable".to_string())
    }
}

async fn load_tier_versions(
    source: &CachedTierSource<LolpsTierSource>,
) -> Result<Vec<PatchVersion>, String> {
    source.versions().await.map_err(|error| {
        eprintln!("tier versions fetch failed: {error}");
        "tier-versions-fetch-failed".to_string()
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VersionRow {
    id: u32,
    label: String,
}

#[tauri::command]
async fn tier_versions(state: State<'_, TierState>) -> Result<Vec<VersionRow>, String> {
    Ok(load_tier_versions(state.source()?)
        .await?
        .into_iter()
        .map(|patch| VersionRow {
            id: patch.id,
            label: patch.label,
        })
        .collect())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TierRow {
    rank: u32,
    rank_change: Option<i32>,
    champion_id: u32,
    name: String,
    win_rate: f64,
    pick_rate: f64,
    ban_rate: f64,
    tier: u32,
    is_honey: bool,
    is_op: bool,
}

#[tauri::command]
async fn tier_list(
    lane: String,
    tier: u32,
    version: Option<u32>,
    state: State<'_, TierState>,
) -> Result<Vec<TierRow>, String> {
    let lane = match lane.as_str() {
        "top" => Lane::Top,
        "jungle" => Lane::Jungle,
        "mid" => Lane::Mid,
        "bottom" => Lane::Bottom,
        "support" => Lane::Support,
        "mayhem" => return Err("unsupported-lane".to_string()),
        _ => return Err("invalid-lane".to_string()),
    };
    if !matches!(tier, 1 | 2 | 3 | 13) {
        return Err("invalid-tier".to_string());
    }

    let source = state.source()?;
    let versions = load_tier_versions(source).await?;
    let version = match version {
        Some(id) if versions.iter().any(|patch| patch.id == id) => id,
        Some(_) => return Err("invalid-version".to_string()),
        None => {
            versions
                .first()
                .ok_or_else(|| "tier-versions-fetch-failed".to_string())?
                .id
        }
    };
    let filter = TierFilter {
        tier_id: tier,
        version_id: Some(version),
    };
    let entries = source.tier_list(lane, filter).await.map_err(|error| {
        eprintln!("tier list fetch failed: {error}");
        "tier-fetch-failed".to_string()
    })?;

    Ok(entries
        .into_iter()
        .map(|entry| {
            let id = entry.champion_id.0;
            TierRow {
                rank: entry.rank,
                rank_change: entry.rank_change,
                champion_id: id,
                name: entry.name_kr.unwrap_or_else(|| format!("#{id}")),
                win_rate: entry.win_rate,
                pick_rate: entry.pick_rate,
                ban_rate: entry.ban_rate,
                tier: entry.tier.parse().unwrap_or(5),
                is_honey: entry.is_honey,
                is_op: entry.is_op,
            }
        })
        .collect())
}

#[tauri::command]
async fn champion_counters(
    champion_id: ChampionId,
    lane: String,
    tier: u32,
    version: Option<u32>,
    state: State<'_, TierState>,
) -> Result<ChampionCounters, String> {
    if lane == "mayhem" {
        return Err("unsupported-lane".to_string());
    }
    let Some(lane) = champion_lane(&lane) else {
        return Err("invalid-lane".to_string());
    };
    let Some(sources) = &state.0 else {
        return Err("lolps-unavailable".to_string());
    };
    let filter = TierFilter {
        tier_id: tier,
        version_id: version,
    };
    sources
        .counters
        .lookup(champion_id, lane, filter, &sources.tiers)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn lane_matchup(
    champion_id: ChampionId,
    opponent_id: u32,
    lane: String,
    tier: u32,
    version: Option<u32>,
    state: State<'_, TierState>,
) -> Result<Option<lolps_build::LaneMatchup>, String> {
    let Some(lane) = champion_lane(&lane) else {
        return Err("invalid-lane".to_string());
    };
    let Some(sources) = &state.0 else {
        return Err("lolps-unavailable".to_string());
    };
    let filter = TierFilter {
        tier_id: tier,
        version_id: version,
    };
    lolps_build::matchup(
        &sources.counters,
        champion_id,
        opponent_id,
        lane,
        filter,
        &sources.tiers,
    )
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
async fn champion_patch_history(
    champion_id: ChampionId,
    state: State<'_, TierState>,
) -> Result<Vec<PatchChange>, String> {
    let Some(sources) = &state.0 else {
        return Err("lolps-unavailable".to_string());
    };
    sources
        .counters
        .patch_history(champion_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn open_item_set_folder(install: State<'_, LolInstall>) -> Result<(), &'static str> {
    let folder = install
        .folder()
        .join("Config")
        .join("Global")
        .join("Recommended");
    if !folder.is_dir() {
        return Err("folder-missing");
    }
    #[cfg(target_os = "windows")]
    let folder = std::path::PathBuf::from(folder.to_string_lossy().replace('/', "\\"));
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer.exe");
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(&folder)
        .spawn()
        .map(|_| ())
        .map_err(|_| "open-failed")
}

#[derive(Serialize)]
struct ForeignItemSets {
    foreign: usize,
    backup: usize,
}

fn json_files(dir: &std::path::Path, foreign_only: bool) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        })
        .filter(|path| {
            !foreign_only
                || !path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.to_ascii_lowercase().starts_with("!porol-"))
        })
        .collect()
}

#[tauri::command]
fn foreign_item_sets(install: State<'_, LolInstall>) -> Result<ForeignItemSets, &'static str> {
    let folder = install.folder().join("Config").join("Global").join("Recommended");
    if !folder.is_dir() {
        return Err("folder-missing");
    }
    Ok(ForeignItemSets {
        foreign: json_files(&folder, true).len(),
        backup: json_files(&folder.join("_porol-backup"), false).len(),
    })
}

/// 다른 프로그램의 아이템 파일을 백업 폴더로 옮기거나(restore=false) 되돌린다. 삭제는 하지 않는다.
#[tauri::command]
fn move_foreign_item_sets(
    install: State<'_, LolInstall>,
    restore: bool,
) -> Result<usize, &'static str> {
    let folder = install.folder().join("Config").join("Global").join("Recommended");
    if !folder.is_dir() {
        return Err("folder-missing");
    }
    let backup = folder.join("_porol-backup");
    let (from, to, files) = if restore {
        (backup.clone(), folder.clone(), json_files(&backup, false))
    } else {
        (folder.clone(), backup.clone(), json_files(&folder, true))
    };
    let _ = from;
    if files.is_empty() {
        return Ok(0);
    }
    std::fs::create_dir_all(&to).map_err(|_| "move-failed")?;
    let mut moved = 0;
    for file in files {
        let Some(name) = file.file_name() else { continue };
        let target = to.join(name);
        // 되돌릴 때 같은 이름이 이미 있으면 덮어쓰지 않는다.
        if restore && target.exists() {
            continue;
        }
        if std::fs::rename(&file, &target).is_ok() {
            moved += 1;
        }
    }
    Ok(moved)
}

#[tauri::command]
async fn latest_patch_notes() -> Result<PatchNotes, String> {
    patch_notes::fetch().await.map_err(|error| error.to_string())
}

#[tauri::command]
fn open_official_patch_notes(url: String) -> Result<(), String> {
    let url = tauri::Url::parse(&url).map_err(|_| "invalid-patch-notes-url".to_owned())?;
    if url.scheme() != "https"
        || !matches!(
            url.host_str(),
            Some("www.leagueoflegends.com" | "leagueoflegends.com")
        )
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return Err("invalid-patch-notes-url".to_owned());
    }

    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");

    command
        .arg(url.as_str())
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn champion_lane(lane: &str) -> Option<Lane> {
    match lane {
        "top" => Some(Lane::Top),
        "jungle" => Some(Lane::Jungle),
        "mid" => Some(Lane::Mid),
        "bottom" => Some(Lane::Bottom),
        "support" => Some(Lane::Support),
        "aram" => Some(Lane::Aram),
        _ => None,
    }
}

#[tauri::command]
async fn rift_build(
    champion_id: ChampionId,
    lane: String,
    tier: u32,
    version: Option<u32>,
    app: AppHandle,
    state: State<'_, TierState>,
) -> Result<RiftBuild, String> {
    let sources = state.0.as_ref().ok_or("lolps-unavailable")?;
    let lane = champion_lane(&lane).ok_or("invalid-lane")?;
    lolps_build::lookup(
        &sources.counters,
        champion_id,
        lane,
        TierFilter {
            tier_id: tier,
            version_id: version,
        },
        &sources.tiers,
        app.path()
            .app_cache_dir()
            .ok()
            .map(|root| root.join("builds")),
    )
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
async fn rift_synergy(
    champion_id: ChampionId,
    lane: String,
    tier: u32,
    version: Option<u32>,
    state: State<'_, TierState>,
) -> Result<Vec<SynergyGroup>, String> {
    let sources = state.0.as_ref().ok_or("lolps-unavailable")?;
    let lane = champion_lane(&lane).ok_or("invalid-lane")?;
    lolps_synergy::lookup(
        &sources.counters,
        champion_id,
        lane,
        TierFilter {
            tier_id: tier,
            version_id: version,
        },
        &sources.tiers,
    )
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
async fn saved_rift_build(
    champion_id: ChampionId,
    lane: String,
    tier: u32,
    version: Option<u32>,
    app: AppHandle,
) -> Option<RiftBuild> {
    let lane = champion_lane(&lane)?;
    let dir = app.path().app_cache_dir().ok()?.join("builds");
    let filter = TierFilter {
        tier_id: tier,
        version_id: version,
    };
    lolps_build::saved(dir, champion_id, lane, filter).await
}

#[tauri::command]
async fn arena_champions(
    query: opgg::ModeQuery,
    source: State<'_, Opgg>,
) -> Result<opgg::ModeList, String> {
    source
        .mode_list("arena", query)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn aram_champions(
    query: opgg::ModeQuery,
    source: State<'_, Opgg>,
) -> Result<opgg::ModeList, String> {
    source
        .mode_list("aram", query)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn arena_champion(
    key: String,
    query: opgg::ModeQuery,
    source: State<'_, Opgg>,
) -> Result<opgg::ModeBuild, String> {
    source
        .mode_build("arena", &key, query)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn aram_champion(
    key: String,
    query: opgg::ModeQuery,
    source: State<'_, Opgg>,
) -> Result<opgg::ModeBuild, String> {
    source
        .mode_build("aram", &key, query)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn arena_augments(
    champion_id: ChampionId,
    source: State<'_, BlitzArena>,
) -> Result<Vec<ArenaAugment>, String> {
    source
        .champion_augments(champion_id.0)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn mayhem_champions(
    patch: Option<String>,
    source: State<'_, Opgg>,
) -> Result<opgg::MayhemList<opgg::MayhemChampionRow>, String> {
    source
        .mayhem_champions(patch)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn mayhem_augments(
    patch: Option<String>,
    source: State<'_, Opgg>,
) -> Result<opgg::MayhemList<opgg::MayhemAugment>, String> {
    source
        .mayhem_augments(patch)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn mayhem_champion_augments(
    key: String,
    patch: Option<String>,
    source: State<'_, Opgg>,
) -> Result<Option<Vec<opgg::MayhemAugment>>, String> {
    source
        .mayhem_champion_augments(key, patch)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn mayhem_champion_build(
    key: String,
    patch: Option<String>,
    source: State<'_, Opgg>,
) -> Result<Option<opgg::MayhemBuild>, String> {
    source
        .mayhem_build(key, patch)
        .await
        .map_err(|error| error.to_string())
}

pub fn run() -> tauri::Result<()> {
    // Do not forward a second launch until the tray and window manager are ready.
    #[cfg(windows)]
    let startup = autolaunch::instance_lock_file("startup.lock")?;
    #[cfg(windows)]
    startup.lock()?;
    #[cfg(windows)]
    let confirmation = if std::env::var_os("POROL_RESTORED_APP").is_some() {
        None
    } else {
        use poro_update::transaction::{Installation, Startup};
        let exe = std::env::current_exe()?;
        match Installation::new(&exe).startup()? {
            Startup::Recover => {
                poro_update::request_recovery(&exe)?;
                return Ok(());
            }
            Startup::Candidate(owner) => Some(std::sync::Arc::new(Mutex::new(Some(owner)))),
            Startup::Normal => None,
        }
    };
    let lolps_sources = match LolpsTierSource::new() {
        Ok(source) => Some(LolpsSources {
            counters: LolpsCounters::new(&source),
            tiers: CachedTierSource::new(source, Duration::from_secs(60 * 60)),
        }),
        Err(error) => {
            eprintln!("tier source initialization failed: {error}");
            None
        }
    };

    #[cfg(windows)]
    let mut trial_ready = false;
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().skip(1).any(|arg| arg == autolaunch::BACKGROUND) {
                autolaunch::open(app);
            }
        }))
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg(autolaunch::BACKGROUND)
                .build(),
        )
        .manage(autolaunch::Preference::default())
        .manage(autolaunch::MainWindow::default())
        .manage(preferences::Store::default())
        .manage(AutoInstalling::default())
        .manage(PendingUpdate::default())
        .manage(InstallGuard(tokio::sync::Semaphore::new(1)))
        .manage(lcu_watch::GamePhase::default())
        .manage(skill_overlay::Overlay::default())
        .manage(AutoAcceptSettings::default())
        .manage(LobbyState::default())
        .manage(RuneApplier::default())
        .manage(ItemSetApplier::default())
        .manage(SpellApplier::default())
        .manage(TierState(lolps_sources))
        .manage(Opgg::default())
        .manage(BlitzArena::default())
        .manage(game_data::GameDataCache::default())
        .manage(match_search::MatchSearchState::default())
        .register_asynchronous_uri_scheme_protocol("portrait", |ctx, request, responder| {
            let cache = ctx
                .app_handle()
                .try_state::<std::sync::Arc<portrait::Cache>>()
                .map(|cache| cache.inner().clone());
            let id = portrait::request_id(request.uri().path());
            tauri::async_runtime::spawn(async move {
                let bytes = match (cache, id) {
                    (Some(cache), Some(id)) => cache.get(id).await,
                    _ => None,
                };
                responder.respond(portrait::response(bytes));
            });
        })
        // 창 1280×760 고정: PowerToys FancyZones 같은 외부 프로그램이 크기를 바꾸면 되돌린다.
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                autolaunch::close(window);
            }
            if let tauri::WindowEvent::Resized(size) = event {
                let _ = window.emit(
                    "main-visible",
                    window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false),
                );
                if size.width == 0 || size.height == 0 || window.is_minimized().unwrap_or(false) {
                    return;
                }
                let scale = window.scale_factor().unwrap_or(1.0);
                let (w, h) = (
                    (1280.0 * scale).round() as i64,
                    (760.0 * scale).round() as i64,
                );
                if (size.width as i64 - w).abs() > 1 || (size.height as i64 - h).abs() > 1 {
                    let _ = window.set_size(tauri::LogicalSize::new(1280.0, 760.0));
                }
            }
        })
        .setup(move |app| {
            #[cfg(windows)]
            {
                // Fail closed if the plugin ever falls through without forwarding.
                let instance = autolaunch::instance_lock_file("instance.lock")?;
                instance.try_lock()?;
                app.manage(instance);
            }
            autolaunch::setup_tray(app.handle())?;
            app.manage(LolInstall::new());
            #[cfg(windows)]
            skill_overlay::start(app.handle());
            #[cfg(windows)]
            augment_watch::start(app.handle());
            lcu_watch::start(app.handle().clone());
            let loaded = preferences::load(app.handle());
            if !std::env::args_os()
                .skip(1)
                .any(|arg| arg == autolaunch::BACKGROUND)
            {
                autolaunch::ensure(app.handle(), true)?;
            } else if !loaded {
                autolaunch::migrate_hidden(app.handle())?;
            }
            #[cfg(windows)]
            drop(startup);
            if let Ok(root) = app.path().app_cache_dir() {
                if let Some(cache) = portrait::Cache::new(root.join("portraits")) {
                    app.manage(cache);
                }
                if let Some(sources) = &app.state::<TierState>().0 {
                    tauri::async_runtime::spawn(
                        sources.counters.set_cache_path(root.join("counters.json")),
                    );
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ingame_snapshot,
            match_search::search_summoner,
            match_search::search_most_champions,
            match_search::search_summoner_suggest,
            match_search::search_opgg_games,
            match_search::search_opgg_build,
            match_search::search_fow_lp,
            match_search::search_lp_history,
            match_search::search_flex_rank,
            app_version,
            preferences::initialize_preferences,
            preferences::save_preferences,
            auto_installing,
            bench_swap,
            in_game_pick,
            team_lobby,
            skill_overlay::set_skill_overlay_order,
            skill_overlay::restart_overlays,
            skill_overlay::set_in_game_skill_order,
            apply_rune_page,
            apply_item_set,
            apply_summoner_spells,
            cancel_rune_apply,
            cancel_item_set_apply,
            cancel_spell_apply,
            update_check,
            update_install,
            tier_versions,
            tier_list,
            champion_counters,
            lane_matchup,
            champion_patch_history,
            latest_patch_notes,
            open_official_patch_notes,
            open_item_set_folder,
            foreign_item_sets,
            move_foreign_item_sets,
            rift_build,
            rift_synergy,
            saved_rift_build,
            arena_champions,
            arena_augments,
            arena_champion,
            aram_champions,
            aram_champion,
            mayhem_champions,
            mayhem_augments,
            mayhem_champion_build,
            mayhem_champion_augments,
            game_data::game_data
        ])
        .build(tauri::generate_context!())?
        .run(move |_, _event| {
            // Stay in the tray when the last webview is destroyed. Explicit exits have a code.
            if let tauri::RunEvent::ExitRequested {
                code: None,
                ref api,
                ..
            } = _event
            {
                api.prevent_exit();
            }
            #[cfg(windows)]
            if let Some(state) = &confirmation {
                match _event {
                    tauri::RunEvent::Ready => {
                        trial_ready = true;
                        let state = state.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_secs(3));
                            confirm_update(&state);
                        });
                    }
                    tauri::RunEvent::Exit if trial_ready => confirm_update(state),
                    _ => (),
                }
            }
        });
    Ok(())
}

#[cfg(windows)]
fn confirm_update(state: &Mutex<Option<poro_update::transaction::Confirmation>>) {
    let mut owner = state.lock().unwrap();
    if let Some(trial) = owner.as_ref() {
        match trial.confirm() {
            Ok(()) => *owner = None,
            Err(e) => eprintln!("update confirmation: {e}"),
        }
    }
}
