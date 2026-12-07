use async_trait::async_trait;
use domain::ChampionId;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;
use thiserror::Error;

use crate::apply_queue::{ApplyQueue, ApplyTarget};
use crate::pick::ChampSelect;
use crate::{LcuClient, LcuCredentials, LcuError, decode};

const SESSION: &str = "/lol-champ-select/v1/session";
const MY_SELECTION: &str = "/lol-champ-select/v1/session/my-selection";
const FLASH: u32 = 4;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
pub enum FlashKey {
    D,
    F,
}

#[derive(Debug, Error, PartialEq, Eq, Serialize)]
pub enum SpellError {
    #[error("the LCU spell selection is unavailable")]
    Unavailable,
    #[error("the recommended spells must be distinct positive IDs")]
    InvalidSpells,
}

impl From<LcuError> for SpellError {
    fn from(_: LcuError) -> Self {
        Self::Unavailable
    }
}

fn valid_pair([first, second]: [u32; 2]) -> bool {
    first != 0 && second != 0 && first != second
}

fn spell_update(current: [u32; 2], recommended: [u32; 2], flash_key: FlashKey) -> Option<[u32; 2]> {
    if !valid_pair(recommended) {
        return None;
    }
    let [first, second] = recommended;
    let reversed = [second, first];
    if first == FLASH || second == FLASH {
        let flash_slot = match flash_key {
            FlashKey::D => 0,
            FlashKey::F => 1,
        };
        let desired = if recommended[flash_slot] == FLASH {
            recommended
        } else {
            reversed
        };
        return (current != desired).then_some(desired);
    }
    if current == recommended || current == reversed {
        return None;
    }
    let [slot1, slot2] = current;
    if slot1 == second || (slot1 != first && slot2 == first) {
        Some(reversed)
    } else {
        Some(recommended)
    }
}

#[derive(PartialEq, Eq)]
struct Target {
    credentials: LcuCredentials,
    champion_id: ChampionId,
    recommended: [u32; 2],
    flash_key: FlashKey,
}

#[async_trait]
impl ApplyTarget for Target {
    const SKIP_SUPERSEDED: bool = true;
    type Value = ();
    type Error = SpellError;

    async fn apply(&self, is_current: &(dyn Fn() -> bool + Sync)) -> Result<(), SpellError> {
        let client = LcuClient::new(self.credentials.clone())?;
        if client.phase().await? != "ChampSelect" {
            return Err(SpellError::Unavailable);
        }
        let session: ChampSelect = decode(client.get(SESSION).await?).await?;
        let Some(current) = session.spells_for(self.champion_id.0) else {
            return Err(SpellError::Unavailable);
        };
        if let Some([first, second]) = spell_update(current, self.recommended, self.flash_key) {
            if !is_current() {
                return Ok(());
            }
            client
                .write(
                    Method::PATCH,
                    MY_SELECTION,
                    Some(&json!({ "spell1Id": first, "spell2Id": second })),
                )
                .await?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct SpellApplier(ApplyQueue<Target>);

impl SpellApplier {
    pub fn cancel(&self, seq: u64) {
        self.0.cancel_through(seq);
    }

    pub async fn submit(
        &self,
        seq: u64,
        credentials: LcuCredentials,
        champion_id: ChampionId,
        recommended: [u32; 2],
        flash_key: FlashKey,
    ) -> Result<(), SpellError> {
        if !valid_pair(recommended) {
            return Err(SpellError::InvalidSpells);
        }
        self.0
            .submit(
                seq,
                Target {
                    credentials,
                    champion_id,
                    recommended,
                    flash_key,
                },
            )
            .await
            .map_err(|_| SpellError::Unavailable)?
            .unwrap_or(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_recommendations_need_no_update() {
        for recommended in [[0, 4], [4, 0], [4, 4]] {
            assert_eq!(spell_update([14, 4], recommended, FlashKey::F), None);
        }
    }

    #[test]
    fn puts_flash_on_the_configured_key() {
        for (flash_key, desired, swapped) in [
            (FlashKey::D, [4, 14], [14, 4]),
            (FlashKey::F, [14, 4], [4, 14]),
        ] {
            for recommended in [desired, swapped] {
                assert_eq!(
                    spell_update([14, 12], recommended, flash_key),
                    Some(desired)
                );
                assert_eq!(spell_update(swapped, recommended, flash_key), Some(desired));
                assert_eq!(spell_update(desired, recommended, flash_key), None);
            }
        }
    }

    #[test]
    fn keeps_shared_spells_in_their_slots_without_flash() {
        for (current, recommended, expected) in [
            ([14, 12], [12, 11], Some([11, 12])),
            ([12, 14], [12, 11], Some([12, 11])),
            ([4, 14], [12, 11], Some([12, 11])),
            ([12, 11], [12, 11], None),
            ([11, 12], [12, 11], None),
        ] {
            for flash_key in [FlashKey::D, FlashKey::F] {
                assert_eq!(spell_update(current, recommended, flash_key), expected);
            }
        }
    }

    #[test]
    fn spells_are_read_only_for_the_current_local_pick() {
        let mut payload = json!({
            "localPlayerCellId": 1,
            "myTeam": [
                {"cellId": 2, "championId": 55, "spell1Id": 7, "spell2Id": 4},
                {"cellId": 1, "championId": 0, "championPickIntent": 22, "spell1Id": 14, "spell2Id": 4}
            ]
        });
        let session: ChampSelect = serde_json::from_value(payload.clone()).unwrap();
        assert_eq!(session.spells_for(22), Some([14, 4]));
        assert_eq!(session.spells_for(55), None);

        payload["myTeam"][1]["championId"] = json!(103);
        let session: ChampSelect = serde_json::from_value(payload.clone()).unwrap();
        assert_eq!(session.spells_for(103), Some([14, 4]));
        assert_eq!(session.spells_for(22), None);

        payload["actions"] = json!([[{"actorCellId": 1, "championId": 157, "type": "pick"}]]);
        let session: ChampSelect = serde_json::from_value(payload).unwrap();
        assert_eq!(session.spells_for(157), Some([14, 4]));
        assert_eq!(session.spells_for(103), None);
    }
}
