use data::{TierSourceError, lolps::parse_tier_list};
use domain::ChampionId;

#[test]
fn parses_tier_list_fixture() {
    let entries = parse_tier_list(include_str!("fixtures/lolps_tierlist_top.json")).unwrap();
    assert_eq!(entries.len(), 3);

    let first = &entries[0];
    assert_eq!(first.champion_id, ChampionId(86));
    assert_eq!(first.name_kr.as_deref(), Some("가렌"));
    assert_eq!(first.rank, 1);
    assert_eq!(first.tier, "1");
    assert!((first.win_rate - 0.5159).abs() < 1e-12);
    assert!((first.pick_rate - 0.082).abs() < 1e-12);
    assert!((first.ban_rate - 0.0205).abs() < 1e-12);
}

#[test]
fn rejects_unsuccessful_status() {
    assert_eq!(
        parse_tier_list(r#"{"status":"error","data":{"message":"failed"}}"#),
        Err(TierSourceError::LolpsRequestFailed)
    );
}

#[test]
fn accepts_empty_tier_list() {
    assert!(
        parse_tier_list(r#"{"status":"success","data":[]}"#)
            .unwrap()
            .is_empty()
    );
}
