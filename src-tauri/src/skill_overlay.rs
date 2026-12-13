use std::sync::{Arc, Mutex};

use lcu::{ChampSelectPick, LcuClient};
use tauri::State;
use tokio::sync::watch;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::start;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Skill {
    Q,
    W,
    E,
    R,
}

impl Skill {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "Q" => Some(Self::Q),
            "W" => Some(Self::W),
            "E" => Some(Self::E),
            "R" => Some(Self::R),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct Plan {
    champion_id: u32,
    order: Vec<Skill>,
}

impl Plan {
    fn new(champion_id: u32, order: &[String]) -> Option<Self> {
        // Keep the contiguous prefix from the UI. Some sources stop at 15 or contain empty slots.
        let order: Vec<_> = order
            .iter()
            .take(18)
            .map_while(|entry| Skill::parse(entry))
            .collect();
        (!order.is_empty()).then_some(Self { champion_id, order })
    }

    fn next_skill(&self, level: u8, ranks: [u8; 4]) -> Option<Skill> {
        if !(1..=18).contains(&level) {
            return None;
        }
        let free_r = match self.champion_id {
            // Karma, Elise, Nidalee and Jayce start with one free rank of R.
            43 | 60 | 76 | 126 => 1,
            // Alternate skill systems or ability sets that can change during play.
            77 | 102 | 150 | 234 | 240 | 517 | 523 | 910 => return None,
            _ => 0,
        };
        let mut invested = ranks;
        invested[Skill::R as usize] = invested[Skill::R as usize].checked_sub(free_r)?;
        // Jayce never levels R and takes each basic skill to six instead.
        let jayce = self.champion_id == 126;
        let basic_cap = level.div_ceil(2).min(if jayce { 6 } else { 5 });
        let ultimate_cap = if jayce {
            0
        } else {
            [6, 11, 16]
                .into_iter()
                .filter(|minimum| level >= *minimum)
                .count() as u8
        };
        let caps = [basic_cap, basic_cap, basic_cap, ultimate_cap];
        if invested.iter().zip(caps).any(|(&rank, cap)| rank > cap) {
            return None;
        }
        let spent: usize = invested.iter().map(|&rank| usize::from(rank)).sum();
        if spent >= usize::from(level) || spent >= self.order.len() {
            return None;
        }

        // Find the first upgrade in the known order that the player has not taken
        // and can afford at the current level, including after taking skills out of order.
        let mut expected = [0; 4];
        for &skill in self.order.iter().take(usize::from(level)) {
            let index = skill as usize;
            expected[index] += 1;
            if expected[index] > invested[index] && invested[index] < caps[index] {
                return Some(skill);
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ButtonRect {
    x: i32,
    y: i32,
    size: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// The overlay window: the button plus room for the glow and the arrow above it.
/// The margins must match the viewBox in `ui/src/SkillOverlay.tsx`.
fn window_rect(button: ButtonRect) -> WindowRect {
    let side = (f64::from(button.size) * 0.3).round() as i32;
    let top = (f64::from(button.size) * 0.95).round() as i32;
    WindowRect {
        x: button.x - side,
        y: button.y - top,
        width: button.size + 2 * side,
        height: button.size + top + side,
    }
}

fn button_rect(width: i32, height: i32, hud_scale: f64, skill: Skill) -> ButtonRect {
    // Measured at 3440×1440. Scaling pitch by height / 1440 at other
    // resolutions is an estimate. All coordinates and sizes are physical pixels.
    let pitch = (58.8 + 30.1 * hud_scale) * f64::from(height) / 1440.0;
    // The measured HUD sits 3px (at 1440p) left of the screen-centred estimate.
    let nudge_x = 3.0 * f64::from(height) / 1440.0;
    let center_x = f64::from(width) / 2.0 + (skill as i32 - 3) as f64 * pitch - nudge_x;
    let center_y = f64::from(height) - 2.38 * pitch;
    let size = (0.74 * pitch).round() as i32;
    ButtonRect {
        x: (center_x - f64::from(size) / 2.0).round() as i32,
        y: (center_y - f64::from(size) / 2.0).round() as i32,
        size,
    }
}

#[derive(Default)]
struct PickOrder {
    revision: u32,
    pick: Option<ChampSelectPick>,
    pick_available: bool,
    plan: Option<Plan>,
}

pub(crate) struct Game {
    /// Empty until known: an app that missed champ select fills it during the game.
    plan: watch::Sender<Option<Arc<Plan>>>,
    pub(crate) pick: Option<ChampSelectPick>,
    pub(crate) client: Arc<LcuClient>,
    pub(crate) in_progress: watch::Sender<bool>,
}

impl Game {
    fn set_in_progress(&self, in_progress: bool) {
        self.in_progress.send_if_modified(|current| {
            let changed = *current != in_progress;
            *current = in_progress;
            changed
        });
    }
}

#[derive(Default)]
pub struct Overlay {
    selection: Mutex<PickOrder>,
    enabled: watch::Sender<bool>,
    pub(crate) game: watch::Sender<Option<Arc<Game>>>,
    pub(crate) augment_enabled: watch::Sender<bool>,
}

impl Overlay {
    pub fn observe_pick(&self, pick: ChampSelectPick) -> u32 {
        let mut selection = self.selection.lock().unwrap();
        if selection.pick != Some(pick) {
            selection.revision = selection.revision.wrapping_add(1);
            selection.pick = Some(pick);
            selection.plan = None;
        }
        selection.pick_available = true;
        selection.revision
    }

    pub fn invalidate_pick(&self) {
        self.selection.lock().unwrap().pick_available = false;
    }

    fn clear_pick(&self) {
        let mut selection = self.selection.lock().unwrap();
        selection.pick = None;
        selection.pick_available = false;
        selection.plan = None;
    }

    fn set_order(&self, revision: u32, champion_id: u32, mode: lcu::GameKind, order: Vec<String>) {
        let mut selection = self.selection.lock().unwrap();
        if selection.revision != revision
            || !selection
                .pick
                .is_some_and(|pick| pick.champion_id == champion_id && pick.mode == mode)
        {
            return;
        }
        selection.plan = Plan::new(champion_id, &order);
    }

    /// Fills a running game that has no skill order yet, never replacing one from champ select.
    /// Returns false while there is no game, so the caller can try again.
    fn set_in_game_order(&self, champion_id: u32, mode: lcu::GameKind, order: Vec<String>) -> bool {
        let Some(game) = self.game.borrow().clone() else {
            return false;
        };
        if game
            .pick
            .is_some_and(|pick| pick.champion_id != champion_id || pick.mode != mode)
        {
            return true;
        }
        if let Some(plan) = Plan::new(champion_id, &order) {
            game.plan.send_if_modified(|current| {
                let empty = current.is_none();
                if empty {
                    *current = Some(Arc::new(plan));
                }
                empty
            });
        }
        true
    }

    pub fn update_phase(&self, phase: &str, client: &Arc<LcuClient>) {
        match phase {
            "ChampSelect" => self.stop_game(),
            "GameStart" | "InProgress" => {
                let in_progress = phase == "InProgress";
                let existing = self.game.borrow().clone();
                if let Some(game) = existing {
                    game.set_in_progress(in_progress);
                } else {
                    let mut selection = self.selection.lock().unwrap();
                    let available = std::mem::take(&mut selection.pick_available);
                    self.game.send_replace(Some(Arc::new(Game {
                        pick: selection.pick.take().filter(|_| available),
                        plan: watch::channel(
                            selection.plan.take().filter(|_| available).map(Arc::new),
                        )
                        .0,
                        client: Arc::clone(client),
                        in_progress: watch::channel(in_progress).0,
                    })));
                }
            }
            "Reconnect" => self.pause_game(),
            _ => self.reset(),
        }
    }

    pub fn pause_game(&self) {
        self.invalidate_pick();
        if let Some(game) = self.game.borrow().as_ref() {
            game.set_in_progress(false);
        }
    }

    fn stop_game(&self) {
        self.game.send_if_modified(|game| game.take().is_some());
    }

    /// Wakes both overlay tasks so one that gave up on this game starts over. The game is kept.
    fn restart_game(&self) {
        self.game.send_modify(|_| {});
    }

    pub fn reset(&self) {
        self.clear_pick();
        self.stop_game();
    }
}

#[tauri::command]
pub fn set_skill_overlay_enabled(enabled: bool, state: State<'_, Overlay>) {
    state.enabled.send_if_modified(|current| {
        let changed = *current != enabled;
        *current = enabled;
        changed
    });
}

#[tauri::command]
pub async fn restart_overlays(
    state: State<'_, Overlay>,
    opgg: State<'_, data::opgg::Opgg>,
) -> Result<(), ()> {
    opgg.clear_cache().await;
    state.restart_game();
    Ok(())
}

#[tauri::command]
pub fn set_skill_overlay_order(
    revision: u32,
    champion_id: u32,
    mode: lcu::GameKind,
    order: Vec<String>,
    state: State<'_, Overlay>,
) {
    state.set_order(revision, champion_id, mode, order);
}

#[tauri::command]
pub fn set_in_game_skill_order(
    champion_id: u32,
    mode: lcu::GameKind,
    order: Vec<String>,
    state: State<'_, Overlay>,
) -> bool {
    state.set_in_game_order(champion_id, mode, order)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Skill::*;

    #[test]
    fn window_leaves_room_around_the_button() {
        let button = ButtonRect {
            x: 1000,
            y: 900,
            size: 100,
        };
        assert_eq!(
            window_rect(button),
            WindowRect {
                x: 970,
                y: 805,
                width: 160,
                height: 225,
            }
        );
    }

    fn plan(champion_id: u32) -> Plan {
        Plan {
            champion_id,
            order: vec![Q, W, E, Q, Q, R],
        }
    }

    #[test]
    fn uses_available_points_and_only_a_known_build_prefix() {
        let plan = plan(103);
        assert_eq!(plan.next_skill(1, [0, 0, 0, 0]), Some(Q));
        assert_eq!(plan.next_skill(1, [1, 0, 0, 0]), None);
        assert_eq!(plan.next_skill(4, [1, 1, 0, 0]), Some(E)); // banked points
        assert_eq!(plan.next_skill(4, [2, 0, 0, 0]), Some(W)); // took Q twice before W
        assert_eq!(plan.next_skill(6, [3, 1, 1, 0]), Some(R));
        assert_eq!(plan.next_skill(7, [3, 1, 1, 1]), None); // prefix ends
        assert_eq!(plan.next_skill(3, [0, 0, 0, 1]), None); // unexpected free R
        let early_r = Plan {
            champion_id: 103,
            order: vec![R],
        };
        assert_eq!(early_r.next_skill(5, [0; 4]), None);
    }

    #[test]
    fn counts_free_ultimates_without_consuming_a_point() {
        for champion in [43, 60, 76, 126] {
            let plan = plan(champion);
            assert_eq!(plan.next_skill(1, [0, 0, 0, 1]), Some(Q));
            assert_eq!(plan.next_skill(1, [1, 0, 0, 1]), None);
            assert_eq!(plan.next_skill(2, [1, 0, 0, 1]), Some(W));
            assert_eq!(plan.next_skill(2, [1, 0, 0, 0]), None);
        }
        // Karma, Elise and Nidalee spend a point on R at six.
        for champion in [43, 60, 76] {
            assert_eq!(plan(champion).next_skill(6, [3, 1, 1, 1]), Some(R));
            assert_eq!(plan(champion).next_skill(6, [3, 1, 1, 2]), None);
        }
        for champion in [77, 523] {
            assert_eq!(plan(champion).next_skill(6, [3, 1, 1, 1]), None);
        }
    }

    #[test]
    fn jayce_levels_basic_skills_to_six_and_never_r() {
        let jayce = Plan {
            champion_id: 126,
            order: vec![Q, W, E, Q, Q, W, Q, W, Q, W, Q, W, W, E, E, E, E, E],
        };
        assert_eq!(jayce.next_skill(6, [3, 1, 1, 1]), Some(W));
        assert_eq!(jayce.next_skill(11, [5, 4, 1, 1]), Some(Q)); // sixth rank of Q
        assert_eq!(jayce.next_skill(18, [6, 6, 5, 1]), Some(E));
        assert_eq!(jayce.next_skill(18, [6, 6, 6, 1]), None);
    }

    #[test]
    fn carries_only_the_current_pick_into_one_game() {
        use lcu::{GameKind, parse_command_line};

        let overlay = Overlay::default();
        let mode = GameKind::Aram;
        let mut pick = ChampSelectPick {
            mode,
            champion_id: 103,
            lane: None,
        };
        let old_revision = overlay.observe_pick(pick);
        pick.champion_id = 43;
        let revision = overlay.observe_pick(pick);
        overlay.set_order(old_revision, pick.champion_id, mode, vec!["W".into()]);
        overlay.set_order(revision, pick.champion_id, GameKind::Rift, vec!["E".into()]);
        assert!(overlay.selection.lock().unwrap().plan.is_none());
        overlay.set_order(
            revision,
            pick.champion_id,
            mode,
            ["Q", "", "E"].map(String::from).to_vec(),
        );

        let credentials =
            parse_command_line("--app-port=1234 --remoting-auth-token=fixture-only").unwrap();
        let client = Arc::new(LcuClient::new(credentials).unwrap());
        overlay.update_phase("GameStart", &client);
        let game = overlay.game.borrow().clone().unwrap();
        assert_eq!(game.plan.borrow().as_ref().unwrap().order, [Q]);
        assert!(!*game.in_progress.borrow());
        overlay.update_phase("InProgress", &client);
        assert!(*game.in_progress.borrow());
        overlay.update_phase("Reconnect", &client);
        assert!(!*game.in_progress.borrow());
        overlay.update_phase("EndOfGame", &client);
        overlay.update_phase("InProgress", &client);
        assert!(overlay.game.borrow().as_ref().unwrap().pick.is_none());
        assert!(overlay.game.borrow().as_ref().unwrap().plan.borrow().is_none());

        overlay.update_phase("ChampSelect", &client);
        let revision = overlay.observe_pick(pick);
        overlay.set_order(revision, pick.champion_id, mode, vec!["Q".into()]);
        overlay.invalidate_pick();
        overlay.update_phase("GameStart", &client);
        assert!(overlay.game.borrow().as_ref().unwrap().pick.is_none());
        assert!(overlay.game.borrow().as_ref().unwrap().plan.borrow().is_none());
    }

    #[test]
    fn fills_a_missing_skill_order_once_during_the_game() {
        let overlay = Overlay::default();
        let mode = lcu::GameKind::Rift;
        let order = |skill: &str| vec![skill.to_string()];
        assert!(!overlay.set_in_game_order(103, mode, order("Q"))); // no game yet

        let credentials =
            lcu::parse_command_line("--app-port=1234 --remoting-auth-token=fixture-only").unwrap();
        let client = Arc::new(LcuClient::new(credentials).unwrap());
        overlay.update_phase("InProgress", &client);
        let game = overlay.game.borrow().clone().unwrap();
        let plans = game.plan.subscribe();
        assert!(overlay.set_in_game_order(103, mode, Vec::new()));
        assert!(plans.borrow().is_none());
        assert!(overlay.set_in_game_order(103, mode, order("W")));
        assert!(overlay.set_in_game_order(103, mode, order("E")));
        assert_eq!(plans.borrow().as_ref().unwrap().order, [W]);

        // A known champion rejects an order for anyone else.
        overlay.update_phase("ChampSelect", &client);
        overlay.observe_pick(ChampSelectPick {
            mode,
            champion_id: 103,
            lane: None,
        });
        overlay.update_phase("InProgress", &client);
        let game = overlay.game.borrow().clone().unwrap();
        assert!(overlay.set_in_game_order(43, mode, order("Q")));
        assert!(overlay.set_in_game_order(103, lcu::GameKind::Aram, order("Q")));
        assert!(game.plan.borrow().is_none());
        assert!(overlay.set_in_game_order(103, mode, order("Q")));
        assert_eq!(game.plan.borrow().as_ref().unwrap().order, [Q]);
    }

    #[test]
    fn mayhem_game_keeps_the_champion_without_a_skill_order() {
        let overlay = Overlay::default();
        let pick = ChampSelectPick {
            mode: lcu::GameKind::Mayhem,
            champion_id: 103,
            lane: None,
        };
        overlay.observe_pick(pick);
        let credentials =
            lcu::parse_command_line("--app-port=1234 --remoting-auth-token=fixture-only").unwrap();
        let client = Arc::new(LcuClient::new(credentials).unwrap());
        overlay.update_phase("GameStart", &client);
        let game = overlay.game.borrow().clone().unwrap();
        assert_eq!(game.pick, Some(pick));
        assert!(game.plan.borrow().is_none());
        overlay.update_phase("InProgress", &client);
        assert!(*game.in_progress.borrow());
        overlay.pause_game();
        assert!(!*game.in_progress.borrow());
        overlay.update_phase("EndOfGame", &client);
        assert!(overlay.game.borrow().is_none());
    }

    #[test]
    fn places_the_ring_in_physical_pixels() {
        assert_eq!(
            button_rect(3440, 1440, 0.0, Q),
            ButtonRect {
                x: 1519,
                y: 1278,
                size: 44
            }
        );
        assert_eq!(
            button_rect(3440, 1440, 0.5, W),
            ButtonRect {
                x: 1542,
                y: 1237,
                size: 55
            }
        );
        assert_eq!(
            button_rect(3440, 1440, 1.0, R),
            ButtonRect {
                x: 1684,
                y: 1195,
                size: 66
            }
        );
        assert_eq!(
            button_rect(1720, 720, 1.0, E),
            ButtonRect {
                x: 798,
                y: 598,
                size: 33
            }
        );
    }
}
