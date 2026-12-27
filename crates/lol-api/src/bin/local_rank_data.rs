//! local rank data — crawl same-rank comparison matches for the signed-in player.
//! Uses the LCU client for identity and the Riot API wrapper for rank and matches.
//! Never prints the Riot API key, LCU password, or MongoDB password.

use lol_api::rank::{
    run_local_rank_crawl, watch_local_rank_logins, MongoRankStore, RankCrawlConfig,
};
use lol_api::RiotApi;
use serde_json::json;
use std::env;
use std::process::ExitCode;
use std::time::Duration;

#[tokio::main]
async fn main() -> ExitCode {
    match run(env::args().skip(1).collect()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{}", json!({ "ok": false, "error": err.to_string() }));
            ExitCode::from(1)
        }
    }
}

async fn run(args: Vec<String>) -> lol_api::Result<()> {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print_help();
        return Ok(());
    }
    let command = args.first().map(String::as_str).unwrap_or("watch");
    let config = RankCrawlConfig {
        max_players: flag_usize(&args, "--players").unwrap_or(8),
        matches_per_player: flag_usize(&args, "--matches").unwrap_or(3),
        include_timelines: !args.iter().any(|arg| arg == "--no-timelines"),
        queue: "RANKED_SOLO_5x5".into(),
    };

    match command {
        "watch" | "run" => {}
        other if other.starts_with("--") => {}
        other => {
            return Err(lol_api::ApiError::message(format!(
                "unknown command {other}. Run local-rank-data --help"
            )));
        }
    }

    let riot = RiotApi::from_env()?;
    let store = MongoRankStore::connect_from_env().await?;
    if command == "run" {
        let report = run_local_rank_crawl(&riot, &store, &config).await?;
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "ok": true, "data": report }))
                .map_err(|_| lol_api::ApiError::Parse)?
        );
        return Ok(());
    }

    let poll = flag_u64(&args, "--poll-secs").unwrap_or(5);
    watch_local_rank_logins(&riot, &store, &config, Duration::from_secs(poll.max(2))).await
}

fn flag_usize(args: &[String], name: &str) -> Option<usize> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .and_then(|pair| pair[1].parse().ok())
}

fn flag_u64(args: &[String], name: &str) -> Option<u64> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .and_then(|pair| pair[1].parse().ok())
}

fn print_help() {
    println!(
        "\
local rank data — crawl comparison matches for the signed-in player's rank

Identifies the local player from the League client, reads that player's ranked
solo queue rank, then uses the Riot API wrapper to collect matches from other
players in the same rank. Results are stored in MongoDB database lol_coaching.

A newly signed-in account is detected by the watch loop: when the LCU PUUID
changes, the crawl runs again.

Usage:
  local-rank-data watch [--players 8] [--matches 3] [--poll-secs 5]
  local-rank-data run [--players 8] [--matches 3] [--no-timelines]

Environment:
  RIOT_API or RIOT_API_KEY
  MONGODB_URI
  MONGODB_DATABASE   must be lol_coaching
  LOL_REGION         default North America

The Riot API key, LCU password, and MongoDB password are never printed.
"
    );
}
