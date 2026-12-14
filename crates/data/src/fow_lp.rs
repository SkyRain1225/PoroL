use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

use reqwest::{Client, Url, redirect::Policy};
use serde::Serialize;
use tokio::sync::Mutex;

use crate::CacheEntry;

const BASE_URL: &str = "https://www.fow.lol";
const CACHE_TTL: Duration = Duration::from_secs(600);
const CACHE_CAPACITY: usize = 64;
const MAX_BODY: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FowLpGame {
    pub started_at: i64,
    pub ended_at: i64,
    pub champion_id: u32,
    pub queue_id: u32,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub lp_change: i32,
}

#[derive(Default)]
struct Account {
    sid: Option<u64>,
    games: Option<CacheEntry<Vec<FowLpGame>>>,
}

type Accounts = VecDeque<((String, String), Arc<Mutex<Account>>)>;

pub struct FowLp {
    client: Client,
    accounts: Mutex<Accounts>,
}

impl FowLp {
    pub fn new() -> reqwest::Result<Self> {
        let client = Client::builder()
            .user_agent("PoroL")
            .timeout(Duration::from_secs(10))
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .build()?;
        Ok(Self {
            client,
            accounts: Mutex::default(),
        })
    }

    pub async fn games(&self, name: &str, tag: &str) -> Vec<FowLpGame> {
        let key = (name.to_lowercase(), tag.to_lowercase());
        let account = {
            let mut accounts = self.accounts.lock().await;
            let account = if let Some(index) = accounts.iter().position(|(id, _)| *id == key) {
                accounts.remove(index).unwrap().1
            } else {
                if accounts.len() == CACHE_CAPACITY {
                    // Active lookups and their waiters must keep sharing the same entry.
                    let Some(index) = accounts
                        .iter()
                        .position(|(_, entry)| Arc::strong_count(entry) == 1)
                    else {
                        return Vec::new();
                    };
                    accounts.remove(index);
                }
                Arc::new(Mutex::new(Account::default()))
            };
            accounts.push_back((key, Arc::clone(&account)));
            account
        };
        let mut account = account.lock().await;
        if let Some(cached) = &account.games
            && cached.fetched_at.elapsed() < CACHE_TTL
        {
            return cached.value.clone();
        }
        let games = self
            .fetch_games(name, tag, &mut account.sid)
            .await
            .unwrap_or_default();
        account.games = Some(CacheEntry {
            fetched_at: Instant::now(),
            value: games.clone(),
        });
        games
    }

    async fn fetch_games(
        &self,
        name: &str,
        tag: &str,
        sid: &mut Option<u64>,
    ) -> Option<Vec<FowLpGame>> {
        let sid = match *sid {
            Some(sid) => sid,
            None => {
                let mut profile = Url::parse(&format!("{BASE_URL}/find/kr")).ok()?;
                profile
                    .path_segments_mut()
                    .ok()?
                    .push(&format!("{name}-{tag}"));
                let parsed = parse_sid(&self.body(profile).await?)?;
                *sid = Some(parsed);
                parsed
            }
        };
        let mut url = Url::parse(&format!("{BASE_URL}/api/games")).ok()?;
        url.query_pairs_mut()
            .append_pair("type", "all")
            .append_pair("region", "kr")
            .append_pair("sid", &sid.to_string())
            .append_pair("champ", "0");
        Some(parse_games(&self.body(url).await?))
    }

    async fn body(&self, url: Url) -> Option<String> {
        let mut response = self.client.get(url).send().await.ok()?;
        if !response.status().is_success()
            || response
                .content_length()
                .is_some_and(|size| size > MAX_BODY as u64)
        {
            return None;
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if chunk.len() > MAX_BODY - body.len() {
                return None;
            }
            body.extend_from_slice(&chunk);
        }
        String::from_utf8(body).ok()
    }
}

struct Tag<'a> {
    name: &'a str,
    attributes: &'a str,
    following: &'a str,
}

impl<'a> Tag<'a> {
    fn attr(&self, name: &str) -> Option<&'a str> {
        let mut rest = self.attributes.trim_start();
        while !rest.is_empty() {
            let end = rest
                .find(|c: char| c.is_ascii_whitespace() || c == '=')
                .unwrap_or(rest.len());
            let (key, tail) = rest.split_at(end);
            rest = tail.trim_start();
            let Some(tail) = rest.strip_prefix('=') else {
                continue;
            };
            rest = tail.trim_start();
            let (value, tail) = if let Some(quote @ ('\'' | '"')) = rest.chars().next() {
                rest[1..].split_once(quote)?
            } else {
                rest.split_at(
                    rest.find(|c: char| c.is_ascii_whitespace())
                        .unwrap_or(rest.len()),
                )
            };
            if key.eq_ignore_ascii_case(name) {
                return Some(value);
            }
            rest = tail.trim_start();
        }
        None
    }

    fn classes(&self) -> impl Iterator<Item = &'a str> {
        self.attr("class")
            .unwrap_or_default()
            .split_ascii_whitespace()
    }

    fn text(&self) -> Option<&'a str> {
        Some(self.following.split_once('<')?.0.trim())
    }
}

// The feed puts HTML inside quoted tooltip attributes. Ignore those inner tags.
fn tags(mut html: &str) -> impl Iterator<Item = Tag<'_>> {
    std::iter::from_fn(move || {
        loop {
            let (_, start) = html.split_once('<')?;
            html = start;
            if let Some(comment) = start.strip_prefix("!--") {
                html = comment.split_once("-->")?.1;
                continue;
            }
            let name_end =
                start.find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '<'))?;
            let (name, attributes) = start.split_at(name_end);
            if !name
                .trim_start_matches('/')
                .starts_with(|c: char| c.is_ascii_alphabetic())
            {
                continue;
            }
            let mut quote = None;
            let end = attributes.char_indices().find_map(|(index, c)| {
                match (quote, c) {
                    (Some(open), c) if c == open => quote = None,
                    (None, '\'' | '"') => quote = Some(c),
                    (None, '>') => return Some(index),
                    _ => {}
                }
                None
            })?;
            html = &attributes[end + 1..];
            return Some(Tag {
                name: name.trim_end_matches('/'),
                attributes: &attributes[..end],
                following: html,
            });
        }
    })
}

fn parse_sid(html: &str) -> Option<u64> {
    tags(html).find_map(|tag| {
        // The match list tabs carry the games URL; `data-api` is only used by other widgets.
        let api = tag.attr("data-overwrite-api")?.replace("&amp;", "&");
        let query = api.strip_prefix("/api/games?")?;
        let pairs = || query.split('&').filter_map(|pair| pair.split_once('='));
        if !pairs().any(|pair| pair == ("region", "kr")) {
            return None;
        }
        let (_, sid) = pairs().find(|(key, _)| *key == "sid")?;
        if sid.is_empty() || !sid.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        sid.parse().ok()
    })
}

fn parse_games(html: &str) -> Vec<FowLpGame> {
    let mut games = Vec::new();
    let mut html = tags(html);
    while let Some(tag) = html.next() {
        if !tag.name.eq_ignore_ascii_case("div") || !tag.classes().any(|class| class == "game") {
            continue;
        }
        let mut depth = 1;
        let row = html.by_ref().take_while(|tag| {
            if tag.name.eq_ignore_ascii_case("div") {
                depth += 1;
            } else if tag.name.eq_ignore_ascii_case("/div") {
                depth -= 1;
            }
            depth > 0
        });
        games.extend(parse_game(std::iter::once(tag).chain(row)));
    }
    games
}

fn parse_game<'a>(tags: impl Iterator<Item = Tag<'a>>) -> Option<FowLpGame> {
    let (mut queue_id, mut champion_id, mut times, mut lp_change) = (None, None, None, None);
    let [mut kills, mut deaths, mut assists] = [None; 3];
    for tag in tags {
        queue_id = queue_id.or_else(|| tag.attr("data-queue-id"));
        if champion_id.is_none() && tag.name.eq_ignore_ascii_case("img") {
            champion_id = tag
                .attr("src")
                .and_then(|src| src.rsplit_once("champ/")?.1.strip_suffix("_64.png"));
        }
        if times.is_none() {
            times = tag.attr("tipsy").and_then(|value| {
                let (start, end) = value.split_once("<br>~<br>")?;
                Some((kst_timestamp(start)?, kst_timestamp(end)?))
            });
        }
        if tag.name.eq_ignore_ascii_case("span") {
            for class in tag.classes() {
                match class {
                    "k_string" => kills = tag.text(),
                    "d_string" => deaths = tag.text(),
                    "a_string" => assists = tag.text(),
                    "win-gap" | "lose-gap" => lp_change = tag.text(),
                    _ => {}
                }
            }
        }
    }
    let queue_id = queue_id?.parse().ok()?;
    let (started_at, ended_at) = times?;
    if !matches!(queue_id, 420 | 440) || ended_at < started_at {
        return None;
    }
    Some(FowLpGame {
        started_at,
        ended_at,
        champion_id: champion_id?.parse().ok()?,
        queue_id,
        kills: kills?.parse().ok()?,
        deaths: deaths?.parse().ok()?,
        assists: assists?.parse().ok()?,
        lp_change: lp_change?.parse().ok()?,
    })
}

fn kst_timestamp(value: &str) -> Option<i64> {
    let parts: Vec<_> = value.split_whitespace().collect();
    let [year, month, day, period, time] = parts.as_slice() else {
        return None;
    };
    let year: i64 = year.strip_suffix('.')?.parse().ok()?;
    let month: usize = month.strip_suffix('.')?.parse().ok()?;
    let day: i64 = day.strip_suffix('.')?.parse().ok()?;
    let (hour, time) = time.split_once(':')?;
    let (minute, second) = time.split_once(':')?;
    let hour: i64 = hour.parse().ok()?;
    let minute: i64 = minute.parse().ok()?;
    let second: i64 = second.parse().ok()?;
    let pm_hours = match *period {
        "오전" => 0,
        "오후" => 12,
        _ => return None,
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_lengths = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=month_lengths[month - 1]).contains(&day)
        || !(1..=12).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return None;
    }
    let leap_days_before = |year: i64| (year - 1) / 4 - (year - 1) / 100 + (year - 1) / 400;
    let days = (year - 1970) * 365 + leap_days_before(year) - leap_days_before(1970)
        + month_lengths[..month - 1].iter().sum::<i64>()
        + day
        - 1;
    let hour = hour % 12 + pm_hours;
    const KST_OFFSET_SECONDS: i64 = 9 * 3600;
    Some((days * 86400 + hour * 3600 + minute * 60 + second - KST_OFFSET_SECONDS) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sid_from_the_kr_games_attribute() {
        let html =
            r#"<div data-overwrite-api="/api/games?type=solo&amp;region=kr&amp;sid=123&amp;champ=0"></div>"#;
        assert_eq!(parse_sid(html), Some(123));
        assert_eq!(parse_sid(&html.replace("sid=123", "sid=abc")), None);
        assert_eq!(parse_sid(&html.replace("/api/games", "/api/renew")), None);
    }

    #[test]
    fn converts_kst_midnight_and_noon() {
        assert_eq!(
            kst_timestamp("1970. 1. 1. 오전 12:00:00"),
            Some(-32_400_000)
        );
        assert_eq!(kst_timestamp("1970. 1. 1. 오후 12:00:00"), Some(10_800_000));
    }

    #[test]
    fn parses_ranked_rows_with_numeric_lp_only() {
        fn row(queue: u32, gap: &str) -> String {
            format!(
                r#"<div class="game win" data-queue-id="{queue}">
                <DIV tipsy='<div><img src="champ/99_64.png"></div>'><IMG SRC='//example.test/champ/12_64.png'></DIV>
                <IMG SRC='//example.test/champ/34_64.png'>
                <SPAN class=k_string>3</SPAN>/<span class="d_string">4</span>/<span class='a_string'>5</span>
                <span tipsy='2026. 12. 13. 오후 9:19:55<br>~<br>2026. 12. 13. 오후 9:36:06'>최근</span>
                {gap}
            </div>"#
            )
        }
        let html = [
            row(420, "<span class='win-gap'>+19</span>"),
            row(440, "<span class='lose-gap'>-17</span>"),
            row(420, "<span class='win-gap'>승급</span>"),
            row(420, ""),
            row(450, "<span class='win-gap'>+25</span>"),
        ]
        .concat();
        let expected = FowLpGame {
            started_at: 1_797_164_395_000,
            ended_at: 1_797_165_366_000,
            champion_id: 12,
            queue_id: 420,
            kills: 3,
            deaths: 4,
            assists: 5,
            lp_change: 19,
        };
        assert_eq!(
            parse_games(&html),
            [
                expected.clone(),
                FowLpGame {
                    queue_id: 440,
                    lp_change: -17,
                    ..expected
                }
            ]
        );
    }
}
