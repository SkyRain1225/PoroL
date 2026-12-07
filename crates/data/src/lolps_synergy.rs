use domain::{ChampionId, Lane};
use serde::Serialize;
use serde_json::Value;

use crate::{
    CachedTierSource, Result, TierFilter, TierSource, TierSourceError,
    counters::{CounterQuery, LolpsCounters},
    lolps::read_detail_response,
};

#[derive(Serialize)]
pub struct SynergyGroup {
    lane: &'static str,
    rows: Vec<SynergyRow>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SynergyRow {
    champion_id: u32,
    win_rate: f64,
    games: u32,
    synergy: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartnerSlot {
    First,
    Second,
}

type Duo = (u32, PartnerSlot, &'static str);

fn duos(lane_id: u32) -> &'static [Duo] {
    use PartnerSlot::{First, Second};
    match lane_id {
        0 => &[(2, Second, "jungle")],
        1 => &[(1, First, "mid"), (3, Second, "support")],
        2 => &[(1, Second, "jungle")],
        3 => &[(0, Second, "support")],
        4 => &[(0, First, "bottom"), (3, First, "jungle")],
        _ => &[],
    }
}

pub async fn lookup(
    counters: &LolpsCounters,
    champion: ChampionId,
    lane: Lane,
    filter: TierFilter,
    tiers: &CachedTierSource<impl TierSource>,
) -> Result<Vec<SynergyGroup>> {
    let query = counters.query(champion, lane, filter, tiers).await?;
    match duos(query.lane_id) {
        [duo] => Ok(vec![fetch(counters, query, *duo).await?]),
        [first, second] => {
            let (first, second) = tokio::join!(
                fetch(counters, query, *first),
                fetch(counters, query, *second),
            );
            Ok([first, second].into_iter().filter_map(Result::ok).collect())
        }
        _ => Err(TierSourceError::Unavailable),
    }
}

async fn fetch(counters: &LolpsCounters, query: CounterQuery, duo: Duo) -> Result<SynergyGroup> {
    let (duo_id, slot, lane) = duo;
    let body = read_detail_response(|| counters.duo_request(query, duo_id)).await?;
    let rows =
        parse(&body, query.champion_id, slot).ok_or(TierSourceError::InvalidLolpsResponse)?;
    Ok(SynergyGroup { lane, rows })
}

fn parse(body: &str, champion: ChampionId, slot: PartnerSlot) -> Option<Vec<SynergyRow>> {
    let response: Value = serde_json::from_str(body).ok()?;
    let rows = response.get("data")?.as_array()?;
    let (partner_key, champion_key) = match slot {
        PartnerSlot::First => ("championId1", "championId2"),
        PartnerSlot::Second => ("championId2", "championId1"),
    };
    Some(
        rows.iter()
            .filter_map(|row| {
                let champion_id = u32::try_from(row.get(partner_key)?.as_u64()?).ok()?;
                if champion_id == 0
                    || champion_id == champion.0
                    || row.get(champion_key)?.as_u64()? != u64::from(champion.0)
                {
                    return None;
                }
                let win_rate: f64 = row.get("duoWinrate")?.as_str()?.parse().ok()?;
                let synergy: f64 = row.get("synergyScore")?.as_str()?.parse().ok()?;
                if !(0.0..=100.0).contains(&win_rate) || !synergy.is_finite() {
                    return None;
                }
                Some(SynergyRow {
                    champion_id,
                    win_rate: win_rate / 100.0,
                    games: u32::try_from(row.get("count")?.as_u64()?).ok()?,
                    synergy,
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counters::rift_lane_id;
    use serde_json::json;

    const BOTTOM: &str = include_str!("fixtures/lolps_duo_bottom.json");
    const SUPPORT: &str = include_str!("fixtures/lolps_duo_support.json");

    #[test]
    fn bottom_fixture_uses_the_second_champion() {
        let rows = parse(BOTTOM, ChampionId(222), PartnerSlot::Second).unwrap();
        assert_eq!(
            rows.iter().map(|row| row.champion_id).collect::<Vec<_>>(),
            [412, 117, 111, 53]
        );
        assert!((rows[0].win_rate - 0.5149).abs() < 1e-12);
        assert_eq!(rows[0].games, 9601);
        assert_eq!(rows[0].synergy, 111.03);
    }

    #[test]
    fn support_fixture_uses_the_first_champion_and_filters_invalid_rows() {
        let mut fixture: Value = serde_json::from_str(SUPPORT).unwrap();
        let rows = fixture["data"].as_array_mut().unwrap();
        for (key, value) in [
            ("championId1", json!(412)),
            ("championId1", json!(u64::MAX)),
            ("duoWinrate", json!("100.01")),
            ("duoWinrate", json!("-0.01")),
            ("duoWinrate", json!("NaN")),
            ("synergyScore", json!("inf")),
            ("count", json!(-1)),
            ("count", json!(u64::MAX)),
            ("duoWinrate", json!("invalid")),
        ] {
            let mut invalid = rows[0].clone();
            invalid[key] = value;
            rows.push(invalid);
        }
        rows[0]["synergyScore"] = json!("-116.01");

        let rows = parse(&fixture.to_string(), ChampionId(412), PartnerSlot::First).unwrap();
        assert_eq!(
            rows.iter().map(|row| row.champion_id).collect::<Vec<_>>(),
            [145, 523, 222]
        );
        assert!((rows[0].win_rate - 0.5142).abs() < 1e-12);
        assert_eq!(rows[0].games, 13107);
        assert_eq!(rows[0].synergy, -116.01);
    }

    #[test]
    fn maps_rift_lanes_to_duos_and_partner_slots() {
        use PartnerSlot::{First, Second};

        let cases: [(Lane, &[Duo]); 5] = [
            (Lane::Top, &[(2, Second, "jungle")]),
            (Lane::Jungle, &[(1, First, "mid"), (3, Second, "support")]),
            (Lane::Mid, &[(1, Second, "jungle")]),
            (Lane::Bottom, &[(0, Second, "support")]),
            (Lane::Support, &[(0, First, "bottom"), (3, First, "jungle")]),
        ];
        for (lane, expected) in cases {
            assert_eq!(duos(rift_lane_id(lane).unwrap()), expected, "{lane:?}");
        }
        assert_eq!(rift_lane_id(Lane::Aram), None);
    }
}
