use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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

impl ChampSelect {
    pub(super) fn current_champion(&self) -> Option<u32> {
        self.selected_champion(self.local_player()?)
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
        let lane = match (mode, player.assigned_position.as_deref()) {
            (GameKind::Rift, Some("top")) => Some(PickLane::Top),
            (GameKind::Rift, Some("jungle")) => Some(PickLane::Jungle),
            (GameKind::Rift, Some("middle")) => Some(PickLane::Mid),
            (GameKind::Rift, Some("bottom")) => Some(PickLane::Bottom),
            (GameKind::Rift, Some("utility")) => Some(PickLane::Support),
            _ => None,
        };
        Some(ChampSelectPick {
            mode,
            champion_id,
            lane,
        })
    }
}

pub(super) fn parse_pick(
    status: reqwest::StatusCode,
    bytes: &[u8],
    mode: GameKind,
) -> crate::Result<Option<ChampSelectPick>> {
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(crate::LcuError::SessionUnavailable);
    }
    let session: ChampSelect =
        serde_json::from_slice(bytes).map_err(|_| crate::LcuError::SessionUnavailable)?;
    Ok(session.pick(mode))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_session_returns_none() {
        assert_eq!(
            parse_pick(reqwest::StatusCode::NOT_FOUND, b"", GameKind::Aram),
            Ok(None)
        );
        assert!(parse_pick(reqwest::StatusCode::UNAUTHORIZED, b"", GameKind::Aram).is_err());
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
