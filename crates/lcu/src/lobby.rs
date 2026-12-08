use std::collections::HashMap;

use futures_util::future::join_all;
use reqwest::StatusCode;
use serde::Serialize;
use serde_json::Value;

use crate::{LcuClient, LcuError, Result, decode};

const SPECTATOR_TEAM: u64 = 300;

#[derive(Default)]
pub struct LobbyReader {
    profiles: HashMap<String, Profile>,
    tiers: HashMap<String, Tier>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum Tier {
    Unranked,
    Iron,
    Bronze,
    Silver,
    Gold,
    Platinum,
    Emerald,
    Diamond,
    Master,
    Grandmaster,
    Challenger,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    id: String,
    team_id: u64,
    game_name: Option<String>,
    tag_line: Option<String>,
    profile_icon_id: Option<u64>,
    tier: Tier,
}

#[derive(Default)]
struct Profile {
    puuid: Option<String>,
    game_name: Option<String>,
    tag_line: Option<String>,
    legacy_name: Option<String>,
    icon: Option<u64>,
}

struct Member {
    id: String,
    summoner_id: Option<u64>,
    team_id: u64,
    profile: Profile,
}

fn string(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn enabled(value: &Value) -> Option<bool> {
    value.as_bool().or_else(|| value.as_str()?.parse().ok())
}

impl Profile {
    fn parse(value: &Value) -> Self {
        let name = string(&value["summonerName"]).or_else(|| string(&value["displayName"]));
        let riot_id = name.and_then(|name| name.rsplit_once('#'));
        Self {
            puuid: string(&value["puuid"])
                .or_else(|| string(&value["summonerPuuid"]))
                .or_else(|| string(value).filter(|id| !id.bytes().all(|b| b.is_ascii_digit())))
                .filter(|id| {
                    !id.is_empty()
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                })
                .map(str::to_owned),
            game_name: string(&value["gameName"])
                .or_else(|| {
                    riot_id
                        .map(|(name, _)| name)
                        .filter(|name| !name.is_empty())
                })
                .map(str::to_owned),
            tag_line: string(&value["tagLine"])
                .or_else(|| riot_id.map(|(_, tag)| tag).filter(|tag| !tag.is_empty()))
                .map(str::to_owned),
            legacy_name: name.map(str::to_owned),
            icon: number(&value["profileIconId"]).or_else(|| number(&value["summonerIconId"])),
        }
    }

    fn fill_missing(&mut self, other: Self) {
        self.puuid = self.puuid.take().or(other.puuid);
        self.game_name = self.game_name.take().or(other.game_name);
        self.tag_line = self.tag_line.take().or(other.tag_line);
        self.legacy_name = self.legacy_name.take().or(other.legacy_name);
        self.icon = self.icon.or(other.icon);
    }

    fn needs_lookup(&self) -> bool {
        self.game_name.is_none()
            || self.tag_line.is_none()
            || self.icon.is_none()
            || self.puuid.is_none()
    }
}

fn spectator_entries(value: &Value) -> Option<Box<dyn Iterator<Item = &Value> + '_>> {
    if let Some(entries) = value.as_array() {
        return Some(Box::new(entries.iter()));
    }
    let object = value.as_object()?;
    if object.contains_key("puuid")
        || object.contains_key("summonerPuuid")
        || object.contains_key("summonerId")
    {
        return Some(Box::new(std::iter::once(value)));
    }
    Some(Box::new(object.values()))
}

fn parse_members(lobby: &Value) -> Result<Option<Vec<Member>>> {
    let config = &lobby["gameConfig"];
    let is_custom = enabled(&config["isCustom"]).or_else(|| enabled(&lobby["isCustom"]));
    if lobby.is_null() || is_custom == Some(false) {
        return Ok(None);
    }
    if is_custom.is_none() {
        return Err(LcuError::SessionUnavailable);
    }

    let members = lobby["members"].as_array();
    let blue = config["customTeam100"].as_array();
    let red = config["customTeam200"].as_array();
    let spectator_lists = [config, lobby]
        .into_iter()
        .flat_map(|container| {
            ["customSpectators", "spectators", "customTeam300"]
                .into_iter()
                .filter_map(|key| spectator_entries(&container[key]))
        })
        .collect::<Vec<_>>();
    if members.is_none() && blue.is_none() && red.is_none() && spectator_lists.is_empty() {
        return Err(LcuError::SessionUnavailable);
    }

    let candidates = members
        .into_iter()
        .flatten()
        .map(|value| (value, None))
        .chain(blue.into_iter().flatten().map(|value| (value, Some(100))))
        .chain(red.into_iter().flatten().map(|value| (value, Some(200))))
        .chain(
            spectator_lists
                .into_iter()
                .flatten()
                .map(|value| (value, Some(SPECTATOR_TEAM))),
        );
    let mut result: Vec<Member> = Vec::new();
    for (value, fallback_team) in candidates {
        if enabled(&value["isBot"]) == Some(true)
            || number(&value["botChampionId"]).is_some_and(|id| id > 0)
            || string(&value["botId"]).is_some_and(|id| id != "0")
        {
            continue;
        }
        let team_id = if fallback_team == Some(SPECTATOR_TEAM)
            || enabled(&value["isSpectator"]) == Some(true)
        {
            Some(SPECTATOR_TEAM)
        } else {
            number(&value["teamId"])
                .filter(|&id| id != 0)
                .or(fallback_team)
        };
        let Some(team_id @ (100 | 200 | SPECTATOR_TEAM)) = team_id else {
            continue;
        };
        let profile = Profile::parse(value);
        let summoner_id = number(&value["summonerId"])
            .or_else(|| number(value))
            .filter(|&id| id > 0);
        if let Some(existing) = result.iter_mut().find(|member| {
            (profile.puuid.is_some() && member.profile.puuid == profile.puuid)
                || (summoner_id.is_some() && member.summoner_id == summoner_id)
        }) {
            if team_id == SPECTATOR_TEAM {
                existing.team_id = team_id;
            }
            existing.summoner_id = existing.summoner_id.or(summoner_id);
            existing.profile.fill_missing(profile);
            if let Some(puuid) = &existing.profile.puuid {
                existing.id.clone_from(puuid);
            }
            continue;
        }
        let Some(id) = profile
            .puuid
            .clone()
            .or_else(|| summoner_id.map(|id| format!("summoner:{id}")))
        else {
            continue;
        };
        result.push(Member {
            id,
            summoner_id,
            team_id,
            profile,
        });
    }
    Ok(Some(result))
}

fn parse_tier(stats: &Value) -> Option<Tier> {
    let map = stats["queueMap"].as_object();
    let queues = stats["queues"].as_array();
    if map.is_none() && queues.is_none() {
        return None;
    }
    for queue in ["RANKED_SOLO_5x5", "RANKED_FLEX_SR"] {
        let tier = map
            .and_then(|map| map.get(queue))
            .and_then(|entry| read_tier(&entry["tier"]))
            .or_else(|| {
                queues?
                    .iter()
                    .filter(|entry| string(&entry["queueType"]) == Some(queue))
                    .find_map(|entry| read_tier(&entry["tier"]))
            });
        if tier.is_some() {
            return tier;
        }
    }
    Some(Tier::Unranked)
}

fn read_tier(tier: &Value) -> Option<Tier> {
    Some(match string(tier)?.to_ascii_uppercase().as_str() {
        "IRON" => Tier::Iron,
        "BRONZE" => Tier::Bronze,
        "SILVER" => Tier::Silver,
        "GOLD" => Tier::Gold,
        "PLATINUM" => Tier::Platinum,
        "EMERALD" => Tier::Emerald,
        "DIAMOND" => Tier::Diamond,
        "MASTER" => Tier::Master,
        "GRANDMASTER" => Tier::Grandmaster,
        "CHALLENGER" => Tier::Challenger,
        _ => return None,
    })
}

async fn fetch_profile(client: &LcuClient, member: &Member) -> Option<Profile> {
    if let Some(puuid) = &member.profile.puuid {
        let path = format!("/lol-summoner/v2/summoners/puuid/{puuid}");
        let response = client.get(&path).await.ok()?;
        if response.status() != StatusCode::NOT_FOUND {
            let value: Value = decode(response).await.ok()?;
            return Some(Profile::parse(&value));
        }
    }
    let path = format!("/lol-summoner/v1/summoners/{}", member.summoner_id?);
    let value: Value = decode(client.get(&path).await.ok()?).await.ok()?;
    Some(Profile::parse(&value))
}

async fn fetch_tier(client: &LcuClient, puuid: &str) -> Option<Tier> {
    let response = client
        .get(&format!("/lol-ranked/v1/ranked-stats/{puuid}"))
        .await
        .ok()?;
    if response.status() == StatusCode::NOT_FOUND {
        return Some(Tier::Unranked);
    }
    parse_tier(&decode(response).await.ok()?)
}

impl LobbyReader {
    pub async fn read(&mut self, client: &LcuClient) -> Result<Option<Vec<Participant>>> {
        let response = client.get("/lol-lobby/v2/lobby").await?;
        if matches!(
            response.status(),
            StatusCode::NOT_FOUND | StatusCode::NO_CONTENT
        ) {
            return Ok(None);
        }
        let Some(members) = parse_members(&decode(response).await?)? else {
            return Ok(None);
        };
        let profiles = &self.profiles;
        let tiers = &self.tiers;
        let enriched = join_all(members.into_iter().map(|member| async move {
            let fetched = if member.profile.needs_lookup() && !profiles.contains_key(&member.id) {
                fetch_profile(client, &member).await
            } else {
                None
            };
            let fallback = fetched.as_ref().or_else(|| profiles.get(&member.id));
            let profile = member.profile;
            let puuid = profile.puuid.or_else(|| fallback?.puuid.clone());
            let tier = match &puuid {
                Some(puuid) => match tiers.get(puuid) {
                    Some(tier) => Some(*tier),
                    None => fetch_tier(client, puuid).await,
                },
                None => None,
            };
            let participant = Participant {
                id: puuid.clone().unwrap_or_else(|| member.id.clone()),
                team_id: member.team_id,
                game_name: profile
                    .game_name
                    .or_else(|| fallback?.game_name.clone())
                    .or(profile.legacy_name)
                    .or_else(|| fallback?.legacy_name.clone()),
                tag_line: profile.tag_line.or_else(|| fallback?.tag_line.clone()),
                profile_icon_id: profile.icon.or_else(|| fallback?.icon),
                tier: tier.unwrap_or(Tier::Unranked),
            };
            (participant, member.id, fetched, puuid.zip(tier))
        }))
        .await;
        let mut participants: Vec<Participant> = Vec::new();
        for (participant, member_id, profile, rank) in enriched {
            if let Some(profile) = profile {
                self.profiles.insert(member_id, profile);
            }
            if let Some((puuid, tier)) = rank {
                self.tiers.insert(puuid, tier);
            }
            // A summoner ID from one list can resolve to a PUUID from another.
            if let Some(existing) = participants
                .iter_mut()
                .find(|entry| entry.id == participant.id)
            {
                if participant.team_id == SPECTATOR_TEAM {
                    existing.team_id = SPECTATOR_TEAM;
                }
                existing.game_name = existing.game_name.take().or(participant.game_name);
                existing.tag_line = existing.tag_line.take().or(participant.tag_line);
                existing.profile_icon_id = existing.profile_icon_id.or(participant.profile_icon_id);
                if existing.tier == Tier::Unranked {
                    existing.tier = participant.tier;
                }
            } else {
                participants.push(participant);
            }
        }
        Ok(Some(participants))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn custom_lobby_reads_players_and_spectators_once() {
        let lobby = json!({
            "gameConfig": { "isCustom": true, "customTeam200": [
                { "summonerId": "2", "summonerName": "Example Two#TEST", "summonerIconId": 7 },
                { "summonerId": 1 },
                { "summonerId": 3, "botChampionId": 42 },
                { "puuid": "fixture-spectator" }
            ], "customSpectators": [
                { "puuid": "fixture-spectator", "summonerName": "Watcher#TEST" },
                { "summonerId": 4, "teamId": 100 },
                "fixture-scalar"
            ]},
            "members": [
                { "teamId": "100", "summonerId": 1, "puuid": "fixture-one" },
                { "teamId": 200, "puuid": "fixture-bot", "isBot": true },
                { "teamId": 100, "puuid": "fixture-spectator", "isSpectator": true },
                { "teamId": 300, "puuid": "fixture-other" },
                null
            ],
            "spectators": { "one": { "summonerPuuid": "fixture-other" }, "two": 5 }
        });
        let members = parse_members(&lobby).unwrap().unwrap();
        assert_eq!(
            members
                .iter()
                .map(|member| (member.id.as_str(), member.team_id))
                .collect::<Vec<_>>(),
            [
                ("fixture-one", 100),
                ("fixture-spectator", SPECTATOR_TEAM),
                ("fixture-other", SPECTATOR_TEAM),
                ("summoner:2", 200),
                ("summoner:4", SPECTATOR_TEAM),
                ("fixture-scalar", SPECTATOR_TEAM),
                ("summoner:5", SPECTATOR_TEAM),
            ]
        );
        assert_eq!(members[1].profile.game_name.as_deref(), Some("Watcher"));
        assert_eq!(members[3].profile.game_name.as_deref(), Some("Example Two"));
        assert_eq!(members[3].profile.tag_line.as_deref(), Some("TEST"));
        assert_eq!(members[3].profile.icon, Some(7));
        assert!(
            parse_members(&json!({"gameConfig":{"isCustom":false}}))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn rank_prefers_solo_then_flex_then_unranked() {
        let mut stats = json!({
            "queueMap": { "RANKED_SOLO_5x5": { "tier": "gold" } },
            "queues": [{ "queueType": "RANKED_FLEX_SR", "tier": "DIAMOND" }]
        });
        assert_eq!(parse_tier(&stats), Some(Tier::Gold));
        stats["queueMap"]["RANKED_SOLO_5x5"]["tier"] = json!("UNRANKED");
        assert_eq!(parse_tier(&stats), Some(Tier::Diamond));
        stats["queues"] = json!([]);
        assert_eq!(parse_tier(&stats), Some(Tier::Unranked));
        assert_eq!(parse_tier(&json!({})), None);
    }
}
