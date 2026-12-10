use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GameKind {
    Rift,
    Aram,
    Mayhem,
    Arena,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PickLane {
    Top,
    Jungle,
    Mid,
    Bottom,
    Support,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChampSelectPick {
    pub mode: GameKind,
    pub champion_id: u32,
    pub lane: Option<PickLane>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchChampion {
    pub champion_id: i32,
    pub is_priority: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChampSelectBench {
    pub mode: GameKind,
    pub champions: Vec<BenchChampion>,
    /// 우리 팀 모두가 챔피언을 고른 뒤에야 대기석과 교체할 수 있다.
    pub swappable: bool,
    /// 교체가 막혀 있는 동안, 클라이언트가 알려 준 남은 시간.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait: Option<BenchWait>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchWait {
    pub ends_at: u64,
    pub total_ms: u64,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Timer {
    phase: String,
    adjusted_time_left_in_phase: f64,
    total_time_in_phase: f64,
    internal_now_in_epoch_ms: f64,
    is_infinite: bool,
}

impl Timer {
    fn wait(&self) -> Option<BenchWait> {
        if self.is_infinite
            || self.internal_now_in_epoch_ms <= 0.0
            || self.total_time_in_phase <= 0.0
        {
            return None;
        }
        let ends_at = self.internal_now_in_epoch_ms + self.adjusted_time_left_in_phase.max(0.0);
        Some(BenchWait {
            // 갱신 때마다 생기는 몇 ms 차이로 화면에 다시 보내지 않게 반올림한다.
            ends_at: (ends_at / 250.0).round() as u64 * 250,
            total_ms: self.total_time_in_phase as u64,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameflowSession {
    game_data: GameData,
    map: Map,
}

#[derive(Deserialize)]
struct GameData {
    queue: Queue,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Queue {
    id: i32,
    game_mode: String,
}

#[derive(Deserialize)]
struct Map {
    id: i32,
}

impl GameflowSession {
    pub fn queue_info(&self) -> (i32, &str, i32) {
        let queue = &self.game_data.queue;
        (queue.id, &queue.game_mode, self.map.id)
    }

    pub fn kind(&self) -> Option<GameKind> {
        match self.queue_info() {
            (_, "CLASSIC" | "SWIFTPLAY" | "PRACTICETOOL", 11) => Some(GameKind::Rift),
            (_, "ARAM", _) => Some(GameKind::Aram),
            (_, "KIWI", _) => Some(GameKind::Mayhem),
            (_, "CHERRY", _) => Some(GameKind::Arena),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChampSelect {
    local_player_cell_id: i32,
    my_team: Vec<Player>,
    #[serde(default)]
    actions: Vec<Vec<Action>>,
    #[serde(default)]
    bench_enabled: bool,
    #[serde(default)]
    bench_champions: Vec<BenchChampion>,
    #[serde(default)]
    timer: Option<Timer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Action {
    actor_cell_id: i32,
    #[serde(default, deserialize_with = "champion_or_none")]
    champion_id: u32,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    completed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Player {
    cell_id: i32,
    #[serde(deserialize_with = "champion_or_none")]
    champion_id: u32,
    #[serde(default, deserialize_with = "champion_or_none")]
    champion_pick_intent: u32,
    assigned_position: Option<String>,
    #[serde(default, deserialize_with = "spell_or_none")]
    spell1_id: Option<u32>,
    #[serde(default, deserialize_with = "spell_or_none")]
    spell2_id: Option<u32>,
}

/// 음수 챔피언 번호는 "없음"(0)으로 읽는다. 한 칸 때문에 세션 전체를 버리지 않는다.
fn champion_or_none<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let id = i64::deserialize(deserializer)?;
    if id < 0 {
        static SEEN: std::sync::Once = std::sync::Once::new();
        SEEN.call_once(|| eprintln!("[champ-select] negative champion id seen: {id}"));
    }
    Ok(u32::try_from(id).unwrap_or(0))
}

/// 범위를 벗어난 스펠 번호(비어 있는 칸)는 "없음"으로 읽는다.
fn spell_or_none<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u32>, D::Error> {
    let id = Option::<serde_json::Number>::deserialize(deserializer)?;
    Ok(id
        .and_then(|id| id.as_u64())
        .and_then(|id| u32::try_from(id).ok()))
}

impl Player {
    fn pick_lane(&self, mode: GameKind) -> Option<PickLane> {
        if mode != GameKind::Rift {
            return None;
        }
        match self.assigned_position.as_deref()? {
            "top" => Some(PickLane::Top),
            "jungle" => Some(PickLane::Jungle),
            "middle" => Some(PickLane::Mid),
            "bottom" => Some(PickLane::Bottom),
            "utility" => Some(PickLane::Support),
            _ => None,
        }
    }
}

impl ChampSelect {
    pub(super) fn bench(self, mode: GameKind) -> Option<ChampSelectBench> {
        if self.bench_enabled && matches!(mode, GameKind::Aram | GameKind::Mayhem) {
            let swappable = self.team_picked();
            self.log_wait(swappable);
            let wait = self.timer.as_ref().filter(|_| !swappable).and_then(Timer::wait);
            Some(ChampSelectBench {
                mode,
                swappable,
                wait,
                champions: self.bench_champions,
            })
        } else {
            None
        }
    }

    /// 임시 확인용: 카드 선택 구간의 실제 값을 개발 로그에 남긴다. 한 판 확인한 뒤 지운다.
    fn log_wait(&self, swappable: bool) {
        static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
        let Some(timer) = &self.timer else { return };
        let team: Vec<u32> = self.my_team.iter().map(|player| player.champion_id).collect();
        let picks: Vec<(i32, bool)> = self
            .actions
            .iter()
            .flatten()
            .filter(|action| action.kind == "pick")
            .map(|action| (action.actor_cell_id, action.completed))
            .collect();
        let state = format!(
            "phase={} total={} team={team:?} picks={picks:?} swappable={swappable}",
            timer.phase, timer.total_time_in_phase
        );
        let Ok(mut last) = LAST.lock() else { return };
        if *last != state {
            eprintln!("[bench-wait] {state} left={}", timer.adjusted_time_left_in_phase);
            *last = state;
        }
    }

    fn team_picked(&self) -> bool {
        self.my_team.iter().all(|player| player.champion_id != 0)
            && self.actions.iter().flatten().all(|action| {
                action.kind != "pick"
                    || action.completed
                    || !self
                        .my_team
                        .iter()
                        .any(|player| player.cell_id == action.actor_cell_id)
            })
    }

    pub(super) fn current_champion(&self) -> Option<u32> {
        self.selected_champion(self.local_player()?)
    }

    pub(super) fn assigned_lane(&self, mode: GameKind) -> Option<PickLane> {
        self.local_player()?.pick_lane(mode)
    }

    pub(super) fn pick_locked(&self) -> bool {
        let mut local_picks = self.actions.iter().flatten().filter(|action| {
            action.actor_cell_id == self.local_player_cell_id && action.kind == "pick"
        });
        local_picks.next().is_some_and(|action| action.completed)
            && local_picks.all(|action| action.completed)
    }

    /// 지금 점멸이 놓인 키. 점멸을 들지 않았으면 알 수 없다.
    pub(super) fn flash_key(&self) -> Option<&'static str> {
        const FLASH: u32 = 4;
        let player = self.local_player()?;
        if player.spell1_id == Some(FLASH) {
            Some("D")
        } else if player.spell2_id == Some(FLASH) {
            Some("F")
        } else {
            None
        }
    }

    fn local_player(&self) -> Option<&Player> {
        self.my_team
            .iter()
            .find(|p| p.cell_id == self.local_player_cell_id)
    }

    fn selected_champion(&self, player: &Player) -> Option<u32> {
        // 확정 전 선택(호버)도 포함: 내 픽 행동의 챔피언 → 팀 칸 챔피언 → 선택 예고 순.
        let hovered = self
            .actions
            .iter()
            .flatten()
            .filter(|a| {
                a.actor_cell_id == self.local_player_cell_id && a.kind == "pick" && !a.completed
            })
            .map(|a| a.champion_id)
            .filter(|&id| id != 0)
            .last();
        hovered
            .or(Some(player.champion_id).filter(|&id| id != 0))
            .or(Some(player.champion_pick_intent).filter(|&id| id != 0))
    }

    pub(super) fn spells_for(&self, champion_id: u32) -> Option<[u32; 2]> {
        let player = self.local_player()?;
        if self.selected_champion(player)? != champion_id {
            return None;
        }
        Some([player.spell1_id?, player.spell2_id?])
    }

    pub(super) fn pick(&self, mode: GameKind) -> Option<ChampSelectPick> {
        let player = self.local_player()?;
        let lane = player.pick_lane(mode);
        let Some(champion_id) = self.selected_champion(player) else {
            if lane.is_some() {
                self.log_no_pick(player);
            }
            return None;
        };
        Some(ChampSelectPick {
            mode,
            champion_id,
            lane,
        })
    }

    /// 라인은 있는데 챔피언을 못 찾을 때, 내 칸의 값이 바뀔 때마다 한 번 남긴다.
    fn log_no_pick(&self, player: &Player) {
        static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
        let actions: Vec<(u32, bool)> = self
            .actions
            .iter()
            .flatten()
            .filter(|a| a.actor_cell_id == self.local_player_cell_id && a.kind == "pick")
            .map(|a| (a.champion_id, a.completed))
            .collect();
        let state = format!(
            "cell={} champion={} intent={} picks={actions:?}",
            self.local_player_cell_id, player.champion_id, player.champion_pick_intent
        );
        let Ok(mut last) = LAST.lock() else { return };
        if *last != state {
            eprintln!("[champ-select] no pick yet: {state}");
            *last = state;
        }
    }
}

pub(super) fn parse_session(
    status: reqwest::StatusCode,
    bytes: &[u8],
) -> crate::Result<Option<ChampSelect>> {
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(crate::LcuError::SessionUnavailable);
    }
    serde_json::from_slice(bytes).map(Some).map_err(|error| {
        log_parse_error(&error);
        crate::LcuError::SessionUnavailable
    })
}

/// 세션을 읽지 못하면 화면에는 아무 반응이 없으므로 이유를 로그에 남긴다.
/// 같은 이유는 한 번만 남기고, 팀원 정보가 든 본문은 남기지 않는다.
fn log_parse_error(error: &serde_json::Error) {
    static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let message = error.to_string();
    // 위치(column)는 갱신마다 달라지므로 비교에서 뺀다.
    let reason = message.split(" at line ").next().unwrap_or_default();
    let Ok(mut last) = LAST.lock() else { return };
    if *last != reason {
        eprintln!("[champ-select] session parse failed: {message}");
        *last = reason.to_owned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_session_returns_none() {
        assert!(
            parse_session(reqwest::StatusCode::NOT_FOUND, b"")
                .unwrap()
                .is_none()
        );
        assert!(parse_session(reqwest::StatusCode::UNAUTHORIZED, b"").is_err());
    }

    #[test]
    fn bench_keeps_session_order_even_without_a_pick() {
        let fixture = br#"{
            "localPlayerCellId": 1,
            "myTeam": [{"cellId": 1, "championId": 0}],
            "benchEnabled": true,
            "benchChampions": [{"championId": 55, "isPriority": false},
                               {"championId": 22, "isPriority": true}]
        }"#;
        for mode in [
            GameKind::Aram,
            GameKind::Mayhem,
            GameKind::Rift,
            GameKind::Arena,
        ] {
            let session = parse_session(reqwest::StatusCode::OK, fixture)
                .unwrap()
                .unwrap();
            assert!(session.pick(mode).is_none());
            let bench = session.bench(mode);
            if matches!(mode, GameKind::Aram | GameKind::Mayhem) {
                assert_eq!(
                    serde_json::to_value(bench.unwrap()).unwrap(),
                    json!({
                        "mode": mode,
                        "champions": [{"championId": 55, "isPriority": false},
                                      {"championId": 22, "isPriority": true}],
                        "swappable": false
                    })
                );
            } else {
                assert!(bench.is_none());
            }
        }
    }

    #[test]
    fn bench_wait_ends_when_the_client_timer_does() {
        let wait = |swappable_team: u32| {
            let fixture = json!({
                "localPlayerCellId": 1,
                "myTeam": [{"cellId": 1, "championId": swappable_team}],
                "benchEnabled": true,
                "timer": {"phase": "BAN_PICK", "adjustedTimeLeftInPhase": 9100,
                          "totalTimeInPhase": 15000, "internalNowInEpochMs": 1000000,
                          "isInfinite": false}
            });
            parse_session(reqwest::StatusCode::OK, fixture.to_string().as_bytes())
                .unwrap()
                .unwrap()
                .bench(GameKind::Aram)
                .unwrap()
                .wait
        };
        assert_eq!(
            wait(0),
            Some(BenchWait {
                ends_at: 1_009_000,
                total_ms: 15_000
            })
        );
        assert_eq!(wait(22), None);
    }

    #[test]
    fn bench_is_swappable_only_after_the_whole_team_has_picked() {
        let swappable = |teammate: i32, teammate_done: bool| {
            let fixture = json!({
                "localPlayerCellId": 1,
                "myTeam": [{"cellId": 1, "championId": 22},
                           {"cellId": 2, "championId": teammate}],
                "actions": [[
                    {"actorCellId": 1, "championId": 22, "completed": true, "type": "pick"},
                    {"actorCellId": 2, "championId": teammate, "completed": teammate_done, "type": "pick"},
                    {"actorCellId": 6, "championId": 0, "completed": false, "type": "pick"}
                ]],
                "benchEnabled": true,
                "benchChampions": []
            });
            parse_session(reqwest::StatusCode::OK, fixture.to_string().as_bytes())
                .unwrap()
                .unwrap()
                .bench(GameKind::Aram)
                .unwrap()
                .swappable
        };
        assert!(swappable(55, true));
        assert!(!swappable(0, true));
        assert!(!swappable(55, false));
    }

    #[test]
    fn missing_bench_fields_leave_the_bench_disabled() {
        let fixture = br#"{"localPlayerCellId": 1, "myTeam": [{"cellId": 1, "championId": 22}]}"#;
        let session = parse_session(reqwest::StatusCode::OK, fixture)
            .unwrap()
            .unwrap();
        assert_eq!(session.pick(GameKind::Aram).unwrap().champion_id, 22);
        assert!(!session.bench_enabled);
        assert!(session.bench_champions.is_empty());
        assert!(session.bench(GameKind::Aram).is_none());
    }

    #[test]
    fn classifies_by_mode_and_map() {
        for (name, map, expected) in [
            ("CLASSIC", 11, Some(GameKind::Rift)),
            ("SWIFTPLAY", 11, Some(GameKind::Rift)),
            ("CLASSIC", 12, None),
            ("SWIFTPLAY", 12, None),
            ("PRACTICETOOL", 11, Some(GameKind::Rift)),
            ("ARAM", 12, Some(GameKind::Aram)),
            ("KIWI", 12, Some(GameKind::Mayhem)),
            ("CHERRY", 30, Some(GameKind::Arena)),
            ("URF", 11, None),
            ("TFT", 22, None),
            ("JADE", 11, None),
            ("TUTORIAL", 11, None),
        ] {
            let session: GameflowSession = serde_json::from_value(json!({
                "gameData":{"queue":{"id":9999,"gameMode":name}}, "map":{"id":map}
            }))
            .unwrap();
            assert_eq!(session.kind(), expected);
        }
    }

    #[test]
    fn only_the_assigned_local_champion_is_published() {
        for (position, lane) in [
            ("top", Some("top")),
            ("jungle", Some("jungle")),
            ("middle", Some("mid")),
            ("bottom", Some("bottom")),
            ("utility", Some("support")),
            ("", None),
        ] {
            let mut session: ChampSelect = serde_json::from_value(json!({
                "localPlayerCellId": 4, "myTeam":[{"cellId":2,"championId":9},
                    {"cellId":4,"championId":22,"championPickIntent":103,"assignedPosition":position}]
            })).unwrap();
            assert_eq!(
                serde_json::to_value(session.pick(GameKind::Rift)).unwrap(),
                json!({"mode":"rift","championId":22,"lane":lane})
            );
            assert_eq!(session.pick(GameKind::Aram).unwrap().lane, None);
            session.my_team[1].champion_id = 0;
            assert_eq!(session.pick(GameKind::Rift).unwrap().champion_id, 103);
            session.my_team[1].champion_pick_intent = 0;
            assert!(session.pick(GameKind::Rift).is_none());
            session.local_player_cell_id = 8;
            assert!(session.pick(GameKind::Rift).is_none());
        }
    }

    #[test]
    fn reads_only_the_local_rift_lane_before_a_pick() {
        let mut session: ChampSelect = serde_json::from_value(json!({
            "localPlayerCellId": 4,
            "myTeam": [
                {"cellId": 2, "championId": 0, "assignedPosition": "top"},
                {"cellId": 4, "championId": 0, "assignedPosition": "utility"}
            ]
        }))
        .unwrap();
        assert!(session.pick(GameKind::Rift).is_none());
        assert_eq!(
            session.assigned_lane(GameKind::Rift),
            Some(PickLane::Support)
        );
        for mode in [GameKind::Aram, GameKind::Arena, GameKind::Mayhem] {
            assert_eq!(session.assigned_lane(mode), None);
        }

        session.my_team[1].assigned_position = Some("middle".into());
        assert_eq!(session.assigned_lane(GameKind::Rift), Some(PickLane::Mid));
        for position in [None, Some(""), Some("unselected")] {
            session.my_team[1].assigned_position = position.map(str::to_owned);
            assert_eq!(session.assigned_lane(GameKind::Rift), None);
        }
        session.local_player_cell_id = 8;
        assert_eq!(session.assigned_lane(GameKind::Rift), None);
    }

    #[test]
    fn hovered_pick_before_lock_is_published() {
        let session: ChampSelect = serde_json::from_value(json!({
            "localPlayerCellId": 1,
            "myTeam":[{"cellId":1,"championId":0}],
            "actions":[[{"actorCellId":1,"championId":0,"type":"ban"},
                        {"actorCellId":2,"championId":55,"type":"pick"}],
                       [{"actorCellId":1,"championId":157,"type":"pick","completed":false}]]
        }))
        .unwrap();
        assert_eq!(session.pick(GameKind::Aram).unwrap().champion_id, 157);
    }

    #[test]
    fn lock_requires_at_least_one_local_pick_and_all_local_picks_completed() {
        let mut session: ChampSelect = serde_json::from_value(json!({
            "localPlayerCellId": 1,
            "myTeam": [{"cellId": 1, "championId": 55, "championPickIntent": 157}]
        }))
        .unwrap();
        assert!(!session.pick_locked());

        session.actions = serde_json::from_value(json!([
            [{"actorCellId": 1, "type": "ban", "completed": false},
             {"actorCellId": 2, "type": "pick", "completed": true},
             {"actorCellId": 3, "type": "pick", "completed": false}]
        ]))
        .unwrap();
        assert!(!session.pick_locked());

        let first_pick: Action = serde_json::from_value(json!({
            "actorCellId": 1, "type": "pick", "completed": false
        }))
        .unwrap();
        session.actions.push(vec![first_pick]);
        assert!(!session.pick_locked());
        session.actions[1][0].completed = true;
        assert!(session.pick_locked());

        let second_pick: Action = serde_json::from_value(json!({
            "actorCellId": 1, "type": "pick", "completed": false
        }))
        .unwrap();
        session.actions.push(vec![second_pick]);
        assert!(!session.pick_locked());
        session.actions[2][0].completed = true;
        assert!(session.pick_locked());
    }

    #[test]
    fn a_negative_champion_id_does_not_discard_the_session() {
        let fixture = json!({
            "localPlayerCellId": 1,
            "myTeam": [{"cellId": 1, "championId": 0, "championPickIntent": -1},
                       {"cellId": 2, "championId": -1}],
            "actions": [[{"actorCellId": 6, "championId": -1, "type": "ban", "completed": true}],
                        [{"actorCellId": 1, "championId": 157, "type": "pick", "completed": false}]]
        });
        let session = parse_session(reqwest::StatusCode::OK, fixture.to_string().as_bytes())
            .unwrap()
            .unwrap();
        assert_eq!(session.pick(GameKind::Rift).unwrap().champion_id, 157);
    }

    #[test]
    fn current_champion_uses_the_traded_pick_over_the_completed_action() {
        let session: ChampSelect = serde_json::from_value(json!({
            "localPlayerCellId": 1,
            "myTeam": [{"cellId": 1, "championId": 55}],
            "actions": [[{"actorCellId": 1, "championId": 157, "type": "pick", "completed": true}]]
        }))
        .unwrap();
        assert_eq!(session.current_champion(), Some(55));
    }
}
