use anyhow::{bail, Result};
use lol_assist_lib::config::AppConfig;
use lol_assist_lib::mongo;
use lol_assist_lib::store::{organize_database, OrganizeReport};

#[tokio::main]
async fn main() -> Result<()> {
    let apply = std::env::args().any(|arg| arg == "--apply");
    let config = AppConfig::load();
    if !config.mongodb_configured() {
        bail!("Set MONGODB_URI in a local .env file or the environment. Do not commit the URI.");
    }
    if config.mongodb_database != "lol_coaching" {
        eprintln!(
            "Organizing database {}. Other databases, including Discord, are not opened.",
            config.mongodb_database
        );
    }
    let db = mongo::connect_for_organize(&config).await?;
    let report = organize_database(&db, apply).await?;
    print_report(&report);
    Ok(())
}

fn print_report(report: &OrganizeReport) {
    println!("database: {}", report.database);
    println!("applied: {}", report.applied);
    println!("collections: {}", report.collections.join(", "));
    println!("match documents: {}", report.match_docs);
    println!("unique matches: {}", report.unique_matches);
    println!("duplicate matches: {}", report.duplicate_matches);
    println!("timeline documents: {}", report.timeline_docs);
    println!("unique timelines: {}", report.unique_timelines);
    println!("duplicate timelines: {}", report.duplicate_timelines);
    println!("players: {}", report.players);
    println!("player-match links: {}", report.links);
    println!("participant games: {}", report.participant_games);
    println!("patches: {}", report.patches.join(", "));
    if let Some(patch) = &report.current_patch {
        println!("current patch: {patch}");
    }
    for note in &report.notes {
        println!("note: {note}");
    }
}
