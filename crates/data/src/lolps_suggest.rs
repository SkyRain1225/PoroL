use futures_util::{StreamExt, stream::FuturesUnordered};
use reqwest::{Client, RequestBuilder, Url};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::Semaphore;

use crate::{
    TierSourceError,
    lolps::{LolpsTierSource, read_response},
    opgg_games::OpggGames,
};

const ENDPOINT: &str = "https://lol.ps/api/autocomplete/";
const SUGGESTION_LIMIT: usize = 30;
const PROFILE_LIMIT: usize = 8;
const PROFILE_CONCURRENCY: usize = 4;

type Result<T> = std::result::Result<T, SuggestError>;

#[derive(Debug, Error)]
pub enum SuggestError {
    #[error("invalid summoner suggestion query")]
    InvalidInput,
    #[error(transparent)]
    Lolps(#[from] TierSourceError),
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub game_name: String,
    pub tag_line: String,
    pub tier: String,
    pub rank: String,
    pub profile_icon_id: Option<u32>,
    pub lp: Option<u32>,
}

pub fn normalize_suggestion_query(query: &str) -> Result<String> {
    if query.trim().chars().count() > 64 || query.chars().any(char::is_control) {
        return Err(SuggestError::InvalidInput);
    }
    let parts = query.split_once('#');
    let (name, tag) = parts.unwrap_or((query, ""));
    let (name, tag) = (name.trim(), tag.trim());
    let name_len = name.chars().count();
    let tag_len = tag.chars().count();
    if name_len == 0
        || tag_len > 16
        || name_len + tag_len < 2
        || tag.contains('#')
        || (name == ".." && parts.is_none())
    {
        return Err(SuggestError::InvalidInput);
    }
    if parts.is_some() {
        Ok(format!("{name}#{tag}"))
    } else {
        Ok(name.to_owned())
    }
}

pub struct LolpsSuggest {
    client: Client,
    profile_slots: Semaphore,
}

impl LolpsSuggest {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: LolpsTierSource::new()?.client().clone(),
            profile_slots: Semaphore::new(PROFILE_CONCURRENCY),
        })
    }

    fn suggestion_request(&self, query: &str) -> Result<RequestBuilder> {
        let path = normalize_suggestion_query(query)?.replace('#', "_");
        let mut url = Url::parse(ENDPOINT).map_err(|_| TierSourceError::InvalidLolpsBaseUrl)?;
        url.path_segments_mut()
            .map_err(|_| TierSourceError::InvalidLolpsBaseUrl)?
            .pop_if_empty()
            .push(&path)
            .push("summoner.json");
        Ok(self.client.get(url))
    }

    pub async fn suggest(&self, query: &str) -> Result<Vec<Suggestion>> {
        let body = read_response(self.suggestion_request(query)?).await?;
        parse_suggestions(&body)
    }

    pub async fn enrich_suggestions(&self, suggestions: &mut [Suggestion], opgg: &OpggGames) {
        let mut lookups = FuturesUnordered::new();
        for suggestion in suggestions.iter_mut().take(PROFILE_LIMIT) {
            lookups.push(self.enrich_suggestion(suggestion, opgg));
        }
        while lookups.next().await.is_some() {}
    }

    async fn enrich_suggestion(&self, suggestion: &mut Suggestion, opgg: &OpggGames) {
        // The shared semaphore caps lookups across overlapping queries.
        let Ok(_permit) = self.profile_slots.acquire().await else {
            return;
        };
        if let Ok(profile) = opgg
            .profile(&suggestion.game_name, &suggestion.tag_line)
            .await
        {
            suggestion.profile_icon_id = Some(profile.profile_icon_id).filter(|id| *id != 0);
            suggestion.lp = profile.league_points;
        }
    }
}

#[derive(Deserialize)]
struct SuggestionResponse {
    data: Vec<RawSuggestion>,
}

#[derive(Deserialize)]
struct RawSuggestion {
    game_name: Option<String>,
    tag_line: Option<String>,
    #[serde(default)]
    tier: String,
    #[serde(default)]
    rank: String,
}

fn parse_suggestions(body: &str) -> Result<Vec<Suggestion>> {
    let response: SuggestionResponse =
        serde_json::from_str(body).map_err(|_| TierSourceError::InvalidLolpsResponse)?;
    // lol.ps sometimes returns placeholder rows without game_name/tag_line.
    let mut suggestions: Vec<Suggestion> = response
        .data
        .into_iter()
        .filter_map(|item| {
            Some(Suggestion {
                game_name: item.game_name.filter(|name| !name.is_empty())?,
                tag_line: item.tag_line.filter(|tag| !tag.is_empty())?,
                tier: item.tier,
                rank: item.rank,
                profile_icon_id: None,
                lp: None,
            })
        })
        .collect();
    // Keep lol.ps order within the ranked and unranked groups.
    suggestions.sort_by_key(|suggestion| suggestion.tier.is_empty());
    suggestions.truncate(SUGGESTION_LIMIT);
    Ok(suggestions)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn skips_rows_without_riot_id() {
        let suggestions = parse_suggestions(
            r#"{"data":[{"game_name":"아이","tag_line":"KR1","tier":"","rank":""},{"summoner_name":"undefined#undefined","tier":"","rank":""}]}"#,
        )
        .unwrap();
        assert_eq!(suggestions.len(), 1);
    }

    #[test]
    fn lists_ranked_accounts_first() {
        let suggestions = parse_suggestions(
            r#"{"data":[{"game_name":"a","tag_line":"1","tier":"","rank":""},{"game_name":"b","tag_line":"2","tier":"GOLD","rank":"IV"},{"game_name":"c","tag_line":"3","tier":"","rank":""}]}"#,
        )
        .unwrap();
        let names: Vec<_> = suggestions.iter().map(|s| s.game_name.as_str()).collect();
        assert_eq!(names, ["b", "a", "c"]);
    }

    #[test]
    fn parses_ranked_suggestion() {
        let suggestions = parse_suggestions(
            r#"{"data":[{"game_name":"비개구리","tag_line":"1021","summoner_name":"비개구리#1021","tier":"GOLD","rank":"IV"}]}"#,
        )
        .unwrap();
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].game_name, "비개구리");
        assert_eq!(suggestions[0].tag_line, "1021");
        assert_eq!(suggestions[0].tier, "GOLD");
        assert_eq!(suggestions[0].rank, "IV");
    }

    #[test]
    fn accepts_empty_tier_and_rank() {
        let suggestions = parse_suggestions(
            r#"{"data":[{"game_name":"포롤","tag_line":"KR1","tier":"","rank":""}]}"#,
        )
        .unwrap();
        assert!(suggestions[0].tier.is_empty());
        assert!(suggestions[0].rank.is_empty());
    }

    #[test]
    fn serializes_missing_profile_details_as_null() {
        let suggestions = parse_suggestions(
            r#"{"data":[{"game_name":"player","tag_line":"KR1","tier":"GOLD","rank":"IV"}]}"#,
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(&suggestions[0]).unwrap(),
            json!({
                "gameName": "player", "tagLine": "KR1", "tier": "GOLD", "rank": "IV",
                "profileIconId": null, "lp": null
            })
        );
    }

    #[test]
    fn accepts_empty_data() {
        assert!(parse_suggestions(r#"{"data":[]}"#).unwrap().is_empty());
    }

    #[test]
    fn rejects_missing_data() {
        assert!(parse_suggestions(r#"{"status":"error"}"#).is_err());
    }

    #[test]
    fn rejects_invalid_json() {
        assert!(parse_suggestions(r#"{"data":["#).is_err());
    }

    #[test]
    fn keeps_the_first_thirty_results() {
        let data: Vec<_> = (0..35)
            .map(|index| json!({"game_name":"포롤","tag_line":index.to_string(),"tier":"","rank":""}))
            .collect();
        let suggestions = parse_suggestions(&json!({ "data": data }).to_string()).unwrap();
        assert_eq!(suggestions.len(), 30);
        assert_eq!(suggestions[0].tag_line, "0");
        assert_eq!(suggestions[29].tag_line, "29");
    }

    #[test]
    fn validates_partial_riot_ids() {
        for query in [
            "",
            " 한 ",
            "#KR1",
            "한#",
            "포롤#KR#1",
            "\t포롤",
            "포롤\u{0085}",
            "..",
        ] {
            assert!(normalize_suggestion_query(query).is_err(), "{query:?}");
        }
        assert!(normalize_suggestion_query(&"한".repeat(64)).is_ok());
        assert!(normalize_suggestion_query(&"한".repeat(65)).is_err());
        assert!(normalize_suggestion_query(&format!("{}#KR", "한".repeat(61))).is_ok());
        assert!(normalize_suggestion_query(&format!("{}#KR", "한".repeat(62))).is_err());
        assert_eq!(normalize_suggestion_query(" 포롤# ").unwrap(), "포롤#");
        assert_eq!(
            normalize_suggestion_query(" 포롤 # KR ").unwrap(),
            "포롤#KR"
        );
    }

    #[test]
    fn encodes_query_as_one_path_segment() {
        let search = LolpsSuggest::new().unwrap();
        let request = search
            .suggestion_request(" 비개 /% # KR1 ")
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(
            request.url().as_str(),
            "https://lol.ps/api/autocomplete/%EB%B9%84%EA%B0%9C%20%2F%25_KR1/summoner.json"
        );
    }
}
