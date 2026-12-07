#![forbid(unsafe_code)]

use std::{env, process::ExitCode};

use data::{TierFilter, TierSource, lolps::LolpsTierSource};
use domain::Lane;

fn parse_lane(value: &str) -> Option<Lane> {
    match value {
        "top" => Some(Lane::Top),
        "jungle" => Some(Lane::Jungle),
        "mid" => Some(Lane::Mid),
        "bottom" => Some(Lane::Bottom),
        "support" => Some(Lane::Support),
        "aram" => Some(Lane::Aram),
        _ => None,
    }
}

async fn print_tier_list(lane: Lane) -> data::Result<()> {
    let source = LolpsTierSource::new()?;
    let mut entries = source.tier_list(lane, TierFilter::default()).await?;
    entries.sort_by_key(|entry| entry.rank);

    println!("순위\t이름\t승률\t픽률\t밴률\t티어");
    for entry in entries.into_iter().take(10) {
        let name = entry
            .name_kr
            .unwrap_or_else(|| entry.champion_id.0.to_string());
        println!(
            "{}\t{}\t{:.2}%\t{:.2}%\t{:.2}%\t{}",
            entry.rank,
            name,
            entry.win_rate * 100.0,
            entry.pick_rate * 100.0,
            entry.ban_rate * 100.0,
            entry.tier
        );
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let lane = args
        .next()
        .as_deref()
        .and_then(|value| value.to_str())
        .and_then(parse_lane);
    let Some(lane) = lane.filter(|_| args.next().is_none()) else {
        eprintln!(
            "사용법 cargo run -p data --example fetch_tier -- <top|jungle|mid|bottom|support|aram>"
        );
        return ExitCode::FAILURE;
    };

    match print_tier_list(lane).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
