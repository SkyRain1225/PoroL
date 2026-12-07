#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChampionId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Lane {
    Top,
    Jungle,
    Mid,
    Bottom,
    Support,
    Aram,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChampSelectPhase {
    Picking,
    LockedIn,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChampSelectSession {
    pub phase: ChampSelectPhase,
    pub my_champion: Option<ChampionId>,
    pub my_lane: Option<Lane>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunePage {
    pub name: String,
    pub primary_style_id: u32,
    pub sub_style_id: u32,
    pub selected_perk_ids: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSet {
    pub name: String,
    pub blocks: Vec<ItemBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemBlock {
    pub name: String,
    pub items: Vec<ItemStack>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemStack {
    pub item_id: u32,
    pub count: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T>(value: &T)
    where
        T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
    {
        let json = serde_json::to_string(value).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value);
    }

    #[test]
    fn sessions_round_trip_with_optional_fields() {
        round_trip(&ChampSelectSession {
            phase: ChampSelectPhase::Picking,
            my_champion: None,
            my_lane: None,
        });
        round_trip(&ChampSelectSession {
            phase: ChampSelectPhase::LockedIn,
            my_champion: Some(ChampionId(22)),
            my_lane: Some(Lane::Bottom),
        });
        assert_eq!(serde_json::to_string(&ChampionId(22)).unwrap(), "22");
    }

    #[test]
    fn loadouts_round_trip() {
        round_trip(&RunePage {
            name: "Example runes".into(),
            primary_style_id: 8000,
            sub_style_id: 8100,
            selected_perk_ids: vec![8005, 8126],
        });
        round_trip(&ItemSet {
            name: "Example items".into(),
            blocks: vec![ItemBlock {
                name: "Start".into(),
                items: vec![ItemStack {
                    item_id: 2003,
                    count: 2,
                }],
            }],
        });
    }
}
