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
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Action {
    actor_cell_id: i32,
    #[serde(default)]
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
    champion_id: u32,
    #[serde(default)]
    champion_pick_intent: u32,
    assigned_position: Option<String>,
    spell1_id: Option<u32>,
    spell2_id: Option<u32>,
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
            Some(ChampSelectBench {
                mode,
                champions: self.bench_champions,
            })
        } else {
            None
        }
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
        let champion_id = self.selected_champion(player)?;
        Some(ChampSelectPick {
            mode,
            champion_id,
            lane: player.pick_lane(mode),
        })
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
    serde_json::from_slice(bytes)
        .map(Some)
        .map_err(|_| crate::LcuError::SessionUnavailable)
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
                                      {"championId": 22, "isPriority": true}]
                    })
                );
            } else {
                assert!(bench.is_none());
            }
        }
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
