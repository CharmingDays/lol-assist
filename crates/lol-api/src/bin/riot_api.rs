//! Command-line wrapper around the Riot Games League of Legends API.
//! Other agents can call this instead of talking to Riot hosts directly.
//! JSON goes to stdout. Errors go to stderr. The API key is never printed.

use lol_api::riot::{ChallengerFetch, MatchQuery, RiotApi};
use lol_api::ApiError;
use serde::Serialize;
use serde_json::json;
use std::env;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    match run(env::args().skip(1).collect()).await {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{}", json!({ "ok": false, "error": err.to_string() }));
            ExitCode::from(1)
        }
    }
}

async fn run(args: Vec<String>) -> lol_api::Result<ExitCode> {
    if args.is_empty() || args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print_help();
        return Ok(ExitCode::SUCCESS);
    }

    let mut region = env::var("LOL_REGION").unwrap_or_else(|_| "North America".into());
    let mut rest = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if arg == "--region" {
            region = iter
                .next()
                .ok_or_else(|| ApiError::message("--region needs a value"))?;
        } else {
            rest.push(arg);
        }
    }
    if rest.is_empty() {
        print_help();
        return Ok(ExitCode::SUCCESS);
    }

    let command = rest[0].as_str();
    if command == "status" {
        let availability = RiotApi::availability();
        print_ok(&json!({
            "riot": availability,
            "region": region,
            "keyConfigured": availability.is_ready(),
        }))?;
        return Ok(ExitCode::SUCCESS);
    }

    let api = RiotApi::from_env_for_region(&region)?;
    match command {
        "account" => {
            let account = if let Some(riot_id) = flag(&rest, "--riot-id") {
                let (name, tag) = lol_api::split_riot_id(&riot_id)?;
                api.account_by_riot_id(&name, &tag).await?
            } else if let Some(puuid) = flag(&rest, "--puuid") {
                api.account_by_puuid(&puuid).await?
            } else {
                return Err(ApiError::message(
                    "account needs --riot-id Name#TAG or --puuid",
                ));
            };
            print_ok(&account)?;
        }
        "summoner" => {
            let summoner = if let Some(puuid) = flag(&rest, "--puuid") {
                api.summoner_by_puuid(&puuid).await?
            } else if let Some(id) = flag(&rest, "--id") {
                api.summoner_by_id(&id).await?
            } else {
                return Err(ApiError::message("summoner needs --puuid or --id"));
            };
            print_ok(&summoner)?;
        }
        "league" => {
            let entries = if let Some(puuid) = flag(&rest, "--puuid") {
                api.league_by_puuid(&puuid).await?
            } else if let Some(id) = flag(&rest, "--summoner-id") {
                api.league_by_summoner(&id).await?
            } else {
                return Err(ApiError::message("league needs --puuid or --summoner-id"));
            };
            print_ok(&entries)?;
        }
        "challenger" => {
            let queue = flag(&rest, "--queue").unwrap_or_else(|| "RANKED_SOLO_5x5".into());
            print_ok(&api.challenger_league(&queue).await?)?;
        }
        "match-ids" => {
            let puuid = require_puuid(&api, &rest).await?;
            print_ok(&api.match_ids(&puuid, &match_query(&rest)).await?)?;
        }
        "match" => {
            let id = flag(&rest, "--id").ok_or_else(|| ApiError::message("match needs --id"))?;
            print_ok(&api.match_by_id(&id).await?)?;
        }
        "timeline" => {
            let id = flag(&rest, "--id").ok_or_else(|| ApiError::message("timeline needs --id"))?;
            print_ok(&api.timeline_by_id(&id).await?)?;
        }
        "lookup" => {
            let riot_id = flag(&rest, "--riot-id")
                .ok_or_else(|| ApiError::message("lookup needs --riot-id Name#TAG"))?;
            print_ok(&api.lookup_riot_id(&riot_id).await?)?;
        }
        "player-matches" => {
            let query = match_query(&rest);
            let details = has_flag(&rest, "--details") || has_flag(&rest, "--timelines");
            let timelines = has_flag(&rest, "--timelines");
            let bundle = if let Some(riot_id) = flag(&rest, "--riot-id") {
                api.player_matches_by_riot_id(&riot_id, &query, details, timelines)
                    .await?
            } else if let Some(puuid) = flag(&rest, "--puuid") {
                api.player_matches(&puuid, &query, details, timelines)
                    .await?
            } else {
                return Err(ApiError::message(
                    "player-matches needs --riot-id Name#TAG or --puuid",
                ));
            };
            print_ok(&bundle)?;
        }
        "challenger-sample" => {
            let fetch = ChallengerFetch {
                queue: flag(&rest, "--queue").unwrap_or_else(|| "RANKED_SOLO_5x5".into()),
                max_players: flag_usize(&rest, "--players").unwrap_or(5),
                matches_per_player: flag_usize(&rest, "--matches").unwrap_or(3),
                include_timelines: !has_flag(&rest, "--no-timelines"),
                ranked_queue_id: flag_u32(&rest, "--queue-id").or(Some(420)),
            };
            print_ok(&api.challenger_sample(&fetch).await?)?;
        }
        other => {
            return Err(ApiError::message(format!(
                "unknown command {other}. Run riot-api --help"
            )));
        }
    }
    Ok(ExitCode::SUCCESS)
}

async fn require_puuid(api: &RiotApi, args: &[String]) -> lol_api::Result<String> {
    if let Some(puuid) = flag(args, "--puuid") {
        return Ok(puuid);
    }
    if let Some(riot_id) = flag(args, "--riot-id") {
        return Ok(api.lookup_riot_id(&riot_id).await?.account.puuid);
    }
    Err(ApiError::message("need --puuid or --riot-id Name#TAG"))
}

fn match_query(args: &[String]) -> MatchQuery {
    MatchQuery {
        start: flag_u32(args, "--start").unwrap_or(0),
        count: flag_u32(args, "--count").unwrap_or(20),
        queue: flag_u32(args, "--queue"),
        match_type: flag(args, "--type"),
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find_map(|pair| {
        if pair[0] == name {
            Some(pair[1].clone())
        } else {
            None
        }
    })
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|arg| arg == name)
}

fn flag_u32(args: &[String], name: &str) -> Option<u32> {
    flag(args, name).and_then(|value| value.parse().ok())
}

fn flag_usize(args: &[String], name: &str) -> Option<usize> {
    flag(args, name).and_then(|value| value.parse().ok())
}

fn print_ok<T: Serialize>(data: &T) -> lol_api::Result<()> {
    let payload = json!({ "ok": true, "data": data });
    println!(
        "{}",
        serde_json::to_string_pretty(&payload).map_err(|_| ApiError::Parse)?
    );
    Ok(())
}

fn print_help() {
    println!(
        "\
riot-api — Riot Games League of Legends API wrapper for other agents

Reads the key from RIOT_API, or RIOT_API_KEY if RIOT_API is empty.
Never pass the key on the command line. JSON is written to stdout.

Usage:
  riot-api status
  riot-api lookup --riot-id Name#TAG
  riot-api account --riot-id Name#TAG
  riot-api account --puuid PUUID
  riot-api summoner --puuid PUUID
  riot-api league --puuid PUUID
  riot-api challenger [--queue RANKED_SOLO_5x5]
  riot-api match-ids --riot-id Name#TAG [--count 20] [--queue 420]
  riot-api match --id NA1_123
  riot-api timeline --id NA1_123
  riot-api player-matches --riot-id Name#TAG --details --timelines --count 5
  riot-api challenger-sample --players 5 --matches 3

Options:
  --region North America     Platform routing, default LOL_REGION or North America
  --help                     Show this help
"
    );
}
