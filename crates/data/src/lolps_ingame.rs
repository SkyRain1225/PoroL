use reqwest::Url;
use serde_json::{Map, Value, json};

use crate::{
    CachedTierSource, Result, TierSourceError,
    lolps::{LolpsTierSource, read_response},
};

fn endpoint(parts: &[&str]) -> Result<Url> {
    let mut url = Url::parse("https://lol.ps").map_err(|_| TierSourceError::InvalidLolpsBaseUrl)?;
    url.path_segments_mut()
        .map_err(|_| TierSourceError::InvalidLolpsBaseUrl)?
        .extend(parts.iter().copied());
    url.set_query(Some("region=kr"));
    Ok(url)
}

impl CachedTierSource<LolpsTierSource> {
    pub async fn ingame_snapshot(&self, name: &str, tag: &str) -> Result<Option<Value>> {
        let slug = format!("{name}_{tag}");
        let url = endpoint(&["summoner", &slug, "__data.json"])?;
        let body = read_response(self.source.client().get(url)).await?;
        let puuid = profile_puuid(&body)?;
        let url = endpoint(&["api", "summoner", &puuid, "spectator.json"])?;
        match read_response(self.source.client().get(url)).await {
            Ok(body) => parse_spectator(&body, &format!("{name}#{tag}")),
            Err(TierSourceError::LolpsHttpStatus(404)) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn parse_json(body: &str) -> Result<Value> {
    serde_json::from_str(body).map_err(|_| TierSourceError::InvalidLolpsResponse)
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn profile_puuid(body: &str) -> Result<String> {
    for line in body.lines().filter(|line| !line.trim().is_empty()) {
        let node = parse_json(line)?;
        let tables = list(&node["nodes"]).iter().chain(std::iter::once(&node));
        for table in tables {
            let values = list(&table["data"]);
            for item in values {
                if let Some(id) = item["puuid"]
                    .as_u64()
                    .and_then(|index| values.get(usize::try_from(index).ok()?))
                    .and_then(Value::as_str)
                    .filter(|id| id.len() > 40)
                {
                    return Ok(id.to_owned());
                }
            }
        }
    }
    Err(TierSourceError::InvalidLolpsResponse)
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
}

fn participant_info(info: &Value) -> Value {
    let matches: Vec<_> = list(&info["matchResults"])
        .iter()
        .filter_map(|m| {
            let win = m["win"]
                .as_bool()
                .or_else(|| Some(m["win"].as_u64()? != 0))?;
            Some(json!({"championId": m["champion_id"].as_u64()?, "win": win}))
        })
        .collect();
    json!({
        "tier": info["tier"].as_str().filter(|s| !s.is_empty()).unwrap_or("UNRANKED"),
        "rank": info["rank"].as_str().filter(|s| !s.is_empty()),
        "lp": number(&info["lp"]), "psScore": number(&info["psScore"]),
        "mainLane": info["mainLane"], "mainLanes": info["mainLanes"].as_array(),
        "ganked": number(&info["ganked"]), "turrets": number(&info["turrets"]),
        "seasonStat": info["seasonStat"], "championStat": info["championStat"],
        "matchResults": matches
    })
}

fn normalized_id(id: &str) -> String {
    id.replace(' ', "").to_lowercase()
}

fn predicted_blue(data: &Value, roster: &[Value]) -> Option<i64> {
    const LANE_WEIGHTS: [f64; 5] = [0.82, 1.04, 1.24, 1.27, 0.63];
    const MISMATCH_PENALTIES: [f64; 6] = [0.0, 0.0, 1.7, 2.2, 2.2, 2.2];

    let weights = data["laneScoreWeights"]
        .as_array()
        .filter(|w| !w.is_empty());
    let mut weighted_scores = [0.0; 2];
    let mut weight_sums = [0.0; 2];
    let mut off_lane = [0; 2];
    let mut lane_diff = 0.0;

    for player in roster {
        let team = match player["teamId"].as_u64() {
            Some(100) => 0,
            Some(200) => 1,
            _ => continue,
        };
        let Some(id) = player["puuid"].as_str().filter(|id| !id.is_empty()) else {
            continue;
        };
        let lane = &player["laneId"];
        let lane_index = lane.as_u64().and_then(|id| usize::try_from(id).ok());
        if let Some(winrate) =
            lane_index.and_then(|lane| list(&data["championLaneWinrate"][id]).get(lane)?.as_f64())
        {
            let delta = winrate - 0.5;
            lane_diff += if team == 0 { delta } else { -delta };
        }
        if player["isAnonymous"].as_bool() == Some(true) {
            continue;
        }

        let info = &data["participantInfo"][id];
        if let (Some(score), Some(lane)) = (info["psScore"].as_f64(), lane_index) {
            let weight = match weights {
                Some(weights) => weights.get(lane).and_then(Value::as_f64),
                None => LANE_WEIGHTS.get(lane).copied(),
            };
            if let Some(weight) = weight {
                weighted_scores[team] += weight * score;
                weight_sums[team] += weight;
            }
        }
        if let (Some(main_lanes), Some(lane)) = (info["mainLanes"].as_array(), lane.as_f64())
            && !main_lanes.iter().any(|main| main.as_f64() == Some(lane))
        {
            off_lane[team] += 1;
        }
    }

    if weight_sums.contains(&0.0) {
        return None;
    }
    let [blue_ps, red_ps] = std::array::from_fn(|i| (weighted_scores[i] / weight_sums[i]).powi(3));
    let [blue_total, red_total] = ["blue", "red"].map(|side| {
        list(&data["timelineWinrate"][side]["total"])
            .iter()
            .filter_map(Value::as_f64)
            .sum::<f64>()
            .powi(40)
    });
    let base =
        (blue_ps / (blue_ps + red_ps) * 0.9 + blue_total / (blue_total + red_total) * 0.1) * 100.0;
    if !base.is_finite() {
        return None;
    }
    let mut blue = base;
    if lane_diff != 0.0 {
        let probability = (base / 100.0).clamp(0.01, 0.99);
        let coef = data["championLaneCoef"]
            .as_f64()
            .filter(|&coef| coef != 0.0)
            .unwrap_or(3.3);
        let logit = (probability / (1.0 - probability)).ln() + coef * lane_diff;
        blue = 100.0 / (1.0 + (-logit).exp());
    }
    let penalty = |count: usize| match data["laneMismatchPenalty"].as_array() {
        Some(penalties) if !penalties.is_empty() => {
            penalties[count.min(penalties.len() - 1)].as_f64()
        }
        _ => Some(MISMATCH_PENALTIES[count.min(MISMATCH_PENALTIES.len() - 1)]),
    };
    blue = blue + penalty(off_lane[1])? - penalty(off_lane[0])?;
    blue.is_finite()
        .then(|| blue.clamp(1.0, 99.0).round() as i64)
}

fn parse_spectator(body: &str, riot_id: &str) -> Result<Option<Value>> {
    let response = parse_json(body)?;
    if response.get("error").is_some_and(|error| !error.is_null())
        || response["status"]
            .as_str()
            .is_some_and(|status| status != "success")
    {
        return Err(TierSourceError::LolpsRequestFailed);
    }
    let data = response
        .get("data")
        .ok_or(TierSourceError::InvalidLolpsResponse)?;
    if data.is_null() {
        return Ok(None);
    }
    let roster = data["participants"]
        .as_array()
        .filter(|p| !p.is_empty())
        .ok_or(TierSourceError::InvalidLolpsResponse)?;
    let requested = normalized_id(riot_id);
    let mut self_puuid = None;
    let mut participants = Vec::new();
    let mut info = Map::new();
    let mut timeline = json!({"blue": {}, "red": {}});
    // The profile and spectator APIs use a different ID namespace from the LCU.
    for p in roster {
        let id = p["puuid"].as_str().unwrap_or_default();
        if p["riotId"]
            .as_str()
            .is_some_and(|s| normalized_id(s) == requested)
            && !id.is_empty()
        {
            self_puuid = Some(id);
        }
        participants.push(json!({
            "puuid": id, "riotId": p["riotId"].as_str().unwrap_or_default(),
            "teamId": p["teamId"], "laneId": p["laneId"], "championId": p["championId"],
            "profileIconId": p["profileIconId"], "spell1Id": p["spell1Id"], "spell2Id": p["spell2Id"],
            "keystone": p["perks"]["perkIds"][0], "subStyle": p["perks"]["perkSubStyle"]
        }));
        info.insert(
            id.to_owned(),
            participant_info(&data["participantInfo"][id]),
        );
        let side = if p["teamId"] == 100 { "blue" } else { "red" };
        timeline[side][id] = series(&data["timelineWinrate"][side][id]);
    }
    let mut ratios = Map::new();
    for side in ["blue", "red"] {
        timeline[side]["total"] = series(&data["timelineWinrate"][side]["total"]);
        let ratio = &data["adApRatio"][side];
        ratios.insert(side.to_owned(), json!({
            "ap": number(&ratio["ap"]), "ad": number(&ratio["ad"]), "trueDamage": number(&ratio["true"])
        }));
    }
    let prediction = predicted_blue(data, roster);
    let bans: Vec<_> = list(&data["bannedChampions"])
        .iter()
        .filter_map(|b| {
            Some(json!({"teamId": b["teamId"].as_u64()?, "championId": b["championId"].as_i64()?}))
        })
        .collect();
    Ok(Some(json!({
        "selfPuuid": self_puuid,
        "snapshot": {
            "participants": participants, "participantInfo": info,
            "timelineWinrate": timeline, "adApRatio": ratios, "bannedChampions": bans,
            "predictedWinrate": {"blue": prediction, "red": prediction.map(|b| 100 - b)},
            "gameStartTime": data["gameStartTime"], "mapId": data["mapId"],
            "gameQueueConfigId": data["gameQueueConfigId"]
        }
    })))
}

fn series(value: &Value) -> Value {
    Value::Array(
        list(value)
            .iter()
            .take(26)
            .map(|v| json!(number(v).filter(|n| (0.0..=100.0).contains(n))))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_references_in_separate_devalue_tables() {
        let id = "fixture".repeat(7);
        let table = json!({"nodes":[null, {"data":[{"puuid":44},{"puuid":2},id]}]});
        assert_eq!(profile_puuid(&format!("{{}}\n{table}")).unwrap(), id);
        assert!(profile_puuid(r#"{"data":[{"puuid":-1}]}"#).is_err());
        assert!(
            endpoint(&["summoner", "fixture /_TEST", "__data.json"])
                .unwrap()
                .as_str()
                .contains("fixture%20%2F_TEST")
        );
    }

    #[test]
    fn distinguishes_absence_from_failure() {
        assert_eq!(
            parse_spectator(r#"{"data":null}"#, "fixture").unwrap(),
            None
        );
        for body in [
            "{}",
            "invalid",
            r#"{"error":"failed","data":null}"#,
            r#"{"data":{}}"#,
        ] {
            assert!(parse_spectator(body, "fixture").is_err());
        }
    }

    #[test]
    fn maps_sparse_roster_and_paired_timeline_minutes() {
        let mut totals = vec![60; 27];
        totals[26] = 0;
        let response = json!({"data":{
            "participants":[{"teamId":100,"riotId":"Mock Player#TEST","puuid":"fake-blue",
                "perks":{"perkIds":[42],"perkSubStyle":5}}, {"teamId":200,"puuid":"fake-red"}],
            "participantInfo":{"fake-red":{"tier":null, "matchResults":[{"champion_id":1,"win":1}]}},
            "adApRatio":{"blue":{"true":"4"}},
            "timelineWinrate":{"blue":{"total":totals},"red":{"total":[40, null]}},
            "gameStartTime":0
        }});
        let result = parse_spectator(&response.to_string(), "mockplayer#test")
            .unwrap()
            .unwrap();
        assert_eq!(result["selfPuuid"], "fake-blue");
        let s = &result["snapshot"];
        assert_eq!(s["participants"][0]["keystone"], 42);
        assert!(s["participants"][1]["laneId"].is_null());
        assert_eq!(s["participantInfo"]["fake-blue"]["tier"], "UNRANKED");
        assert_eq!(
            s["participantInfo"]["fake-red"]["matchResults"][0]["win"],
            true
        );
        assert_eq!(s["adApRatio"]["blue"]["trueDamage"], 4.0);
        assert_eq!(s["predictedWinrate"], json!({"blue":null,"red":null}));
        assert_eq!(list(&s["timelineWinrate"]["blue"]["total"]).len(), 26);
        assert_eq!(s["timelineWinrate"]["red"]["fake-red"], json!([]));
    }

    #[test]
    fn predicts_from_weighted_ps_champion_lanes_and_off_lanes() {
        let mut blue_totals = vec![json!(50); 26];
        blue_totals.push(json!(52));
        let mut red_totals = vec![json!(50); 26];
        red_totals.push(Value::Null);
        let response = json!({"data": {
            "participants": [
                {"teamId":100,"laneId":0,"puuid":"fake-blue-a"},
                {"teamId":100,"laneId":1,"puuid":"fake-blue-b"},
                {"teamId":100,"laneId":0,"puuid":"fake-anon","isAnonymous":true},
                {"teamId":100,"laneId":2,"puuid":"fake-string-score"},
                {"teamId":200,"laneId":0,"puuid":"fake-red-a"},
                {"teamId":200,"laneId":1,"puuid":"fake-red-b"},
                {"teamId":200,"laneId":2,"puuid":"fake-red-c"}
            ],
            "participantInfo": {
                "fake-blue-a":{"psScore":52,"mainLanes":[1]},
                "fake-blue-b":{"psScore":56,"mainLanes":[1]},
                "fake-anon":{"psScore":500,"mainLanes":[1]},
                "fake-string-score":{"psScore":"500"},
                "fake-red-a":{"psScore":50,"mainLanes":[1]},
                "fake-red-b":{"psScore":50,"mainLanes":[2]},
                "fake-red-c":{"psScore":50,"mainLanes":[0]}
            },
            "laneScoreWeights":[1,3,2],
            "championLaneWinrate":{"fake-blue-b":[null,0.57],"fake-red-a":[0.53]},
            "championLaneCoef":2.4,
            "laneMismatchPenalty":[0,1.25,4.75],
            "timelineWinrate":{"blue":{"total":blue_totals},"red":{"total":red_totals}}
        }});
        let result = parse_spectator(&response.to_string(), "fixture")
            .unwrap()
            .unwrap();
        // PS means 55 and 50, timeline sums 1352 and 1300, and lane diff +0.04
        // give 61.95345% before adding 4.75 and subtracting 1.25.
        assert_eq!(
            result["snapshot"]["predictedWinrate"],
            json!({"blue":65,"red":35})
        );
    }
}
