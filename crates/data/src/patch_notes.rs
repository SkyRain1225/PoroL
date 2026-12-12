use std::time::Duration;

use reqwest::{Client, StatusCode, header::ACCEPT_LANGUAGE, redirect::Policy};
use serde::{Deserialize, Serialize};

use crate::opgg::Error;

const URL: &str = "https://op.gg/ko/lol/patch-notes";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchNotes {
    pub patch_version: String,
    pub official_url: String,
    pub champions: Vec<Change>,
    pub items: Vec<Change>,
    pub runes_systems: Vec<Change>,
    pub arena_aram: Vec<Change>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub entity_id: Option<u32>,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub summary: String,
    pub player_note: String,
    pub details: Vec<Detail>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all(serialize = "camelCase"))]
pub struct Detail {
    pub text: Option<String>,
    pub game_mode: Option<String>,
    pub target_key: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Payload {
    meta: Meta,
    data: Categories,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Meta {
    patch_version: String,
    official_url: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Categories {
    champions: Option<Vec<Entity>>,
    items: Option<Vec<Entity>>,
    runes: Option<Vec<Entity>>,
    summoner_spells: Option<Vec<Entity>>,
    systems: Option<Vec<Entity>>,
    augments: Option<Vec<Entity>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Entity {
    id: Option<u32>,
    display: Option<Display>,
    changes: Option<Vec<RawChange>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Display {
    label: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawChange {
    title: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    summary: Option<String>,
    player_note: Option<String>,
    details: Option<Vec<Detail>>,
}

fn changes(entities: Option<Vec<Entity>>) -> impl Iterator<Item = Change> {
    entities.into_iter().flatten().flat_map(|entity| {
        let entity_id = entity.id;
        let label = entity.display.and_then(|display| display.label);
        entity
            .changes
            .into_iter()
            .flatten()
            .map(move |change| Change {
                entity_id,
                title: change
                    .title
                    .filter(|title| !title.trim().is_empty())
                    .or_else(|| label.clone())
                    .unwrap_or_default(),
                kind: change.kind.unwrap_or_default(),
                summary: change.summary.unwrap_or_default(),
                player_note: change.player_note.unwrap_or_default(),
                details: change.details.unwrap_or_default(),
            })
    })
}

pub async fn fetch() -> Result<PatchNotes, Error> {
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(Policy::none())
        .user_agent(USER_AGENT)
        .build()
        .map_err(|_| Error::Unavailable)?;
    let mut response = client
        .get(URL)
        .header(ACCEPT_LANGUAGE, "ko")
        .send()
        .await
        .map_err(transport)?;
    if response.status() != StatusCode::OK {
        return Err(Error::Status(response.status().as_u16()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        if chunk.len() > MAX_BYTES - body.len() {
            return Err(Error::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    parse(std::str::from_utf8(&body).map_err(|_| Error::Invalid)?)
}

fn transport(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport
    }
}

fn parse(html: &str) -> Result<PatchNotes, Error> {
    // Decode the outer JSON strings before reading the embedded object. Next.js
    // can split a record across pushes, including in the middle of patchNotes.
    let mut payload = String::new();
    for chunk in html.split("self.__next_f.push([1,").skip(1) {
        let mut stream = serde_json::Deserializer::from_str(chunk).into_iter::<String>();
        payload.push_str(
            &stream
                .next()
                .ok_or(Error::Invalid)?
                .map_err(|_| Error::Invalid)?,
        );
    }
    const MARKER: &str = "\"patchNotes\":";
    payload
        .match_indices(MARKER)
        .filter_map(|(index, _)| {
            let json = payload[index + MARKER.len()..].trim_start();
            if !json.starts_with('{') {
                return None;
            }
            // Deserialize one object and leave the remaining Flight records unread.
            serde_json::Deserializer::from_str(json)
                .into_iter::<Payload>()
                .next()?
                .ok()
        })
        .find_map(to_patch_notes)
        .ok_or(Error::Invalid)
}

fn to_patch_notes(Payload { meta, data }: Payload) -> Option<PatchNotes> {
    if meta.patch_version.trim().is_empty()
        || [
            &data.champions,
            &data.items,
            &data.runes,
            &data.summoner_spells,
            &data.systems,
            &data.augments,
        ]
        .iter()
        .all(|category| category.is_none())
    {
        return None;
    }
    Some(PatchNotes {
        patch_version: meta.patch_version,
        official_url: meta.official_url.unwrap_or_default(),
        champions: changes(data.champions).collect(),
        items: changes(data.items).collect(),
        runes_systems: changes(data.runes)
            .chain(changes(data.summoner_spells))
            .chain(changes(data.systems))
            .collect(),
        arena_aram: changes(data.augments).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push(chunk: &str) -> String {
        format!(
            "<script>self.__next_f.push([1,{}])</script>",
            serde_json::to_string(chunk).unwrap()
        )
    }

    #[test]
    fn parses_patch_notes_across_rsc_chunks() {
        let html = push("6:{\"patchNotes\":\"패치 노트\"}\n7:{\"patch")
            + &push(
                r#"Notes":{
            "meta":{"patch_version":"16.23","locale":"ko"},
            "data":{
                "champions":[{"id":22,"changes":[{"type":"buff","title":"애쉬",
                    "summary":"A \"quoted\" {value}","player_note":null}]}],
                "items":[{"changes":[{"type":"nerf","title":"아이템"}]}],
                "runes":[{"changes":[{"title":"룬"}]}],
                "summoner_spells":[{"changes":[{"title":"주문"}]}],
                "systems":[{"display":{"label":"시스템"},"changes":[{"player_note":"참고"}]}],
                "augments":[{"changes":[{"type":"added","title":"증강",
                    "details":[{"text":"효과 추가","game_mode":"ARAM","target_key":"Q","type":"buff"}]}]}]
            }}, "other":true}
        8:null"#,
            );
        let notes = parse(&html).unwrap();
        assert_eq!(notes.patch_version, "16.23");
        assert_eq!(notes.official_url, "");
        assert_eq!(notes.champions[0].title, "애쉬");
        assert_eq!(notes.champions[0].summary, "A \"quoted\" {value}");
        assert_eq!(notes.champions[0].player_note, "");
        assert_eq!(notes.items[0].kind, "nerf");
        assert_eq!(
            notes
                .runes_systems
                .iter()
                .map(|change| change.title.as_str())
                .collect::<Vec<_>>(),
            ["룬", "주문", "시스템"]
        );
        assert_eq!(notes.runes_systems[2].player_note, "참고");
        let detail = &notes.arena_aram[0].details[0];
        assert_eq!(detail.text.as_deref(), Some("효과 추가"));
        assert_eq!(detail.game_mode.as_deref(), Some("ARAM"));
        assert_eq!(detail.target_key.as_deref(), Some("Q"));
        assert_eq!(detail.kind.as_deref(), Some("buff"));
    }

    #[test]
    fn rejects_missing_patch_notes() {
        assert!(matches!(
            parse(&push(r#"7:{"notes":{}}"#)),
            Err(Error::Invalid)
        ));
    }

    #[test]
    fn rejects_unrecognized_categories() {
        let html = push(r#"7:{"patchNotes":{"meta":{"patch_version":"16.23"},"data":{"new":[]}}}"#);
        assert!(matches!(parse(&html), Err(Error::Invalid)));
    }
}
