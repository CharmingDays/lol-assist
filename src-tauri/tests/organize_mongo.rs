use lol_assist_lib::config::AppConfig;
use lol_assist_lib::store::{load_app_data, organize_database, MATCH_PARTICIPANTS};
use mongodb::bson::{doc, Document};
use mongodb::Client;
use serde_json::json;

fn mongo_uri() -> String {
    AppConfig::load()
        .mongodb_uri
        .unwrap_or_else(|| "mongodb://127.0.0.1:27017".into())
}

fn match_doc(
    match_id: &str,
    version: &str,
    ended: i64,
    puuid: &str,
    champ: &str,
    win: bool,
) -> Document {
    mongodb::bson::to_document(&json!({
        "metadata": { "matchId": match_id, "participants": [puuid, "opp"] },
        "info": {
            "gameVersion": version,
            "gameDuration": 1800,
            "gameEndTimestamp": ended,
            "gameCreation": ended - 1_800_000,
            "queueId": 420,
            "participants": [
                {
                    "puuid": puuid,
                    "riotIdGameName": if puuid == "local-puuid" { "Kowaii" } else { "Sample" },
                    "riotIdTagline": "NA1",
                    "participantId": 1,
                    "teamId": 100,
                    "championName": champ,
                    "teamPosition": "MIDDLE",
                    "win": win,
                    "kills": 6,
                    "deaths": 2,
                    "assists": 8,
                    "totalMinionsKilled": 190,
                    "neutralMinionsKilled": 12,
                    "goldEarned": 12100,
                    "visionScore": 18,
                    "totalDamageDealtToChampions": 22000,
                    "detectorWardsPlaced": 2,
                    "item0": 6655,
                    "challenges": { "killParticipation": 0.58 }
                },
                {
                    "puuid": "opp",
                    "riotIdGameName": "Rival",
                    "riotIdTagline": "NA1",
                    "participantId": 6,
                    "teamId": 200,
                    "championName": "Syndra",
                    "teamPosition": "MIDDLE",
                    "win": !win,
                    "kills": 2,
                    "deaths": 6,
                    "assists": 3,
                    "totalMinionsKilled": 170,
                    "neutralMinionsKilled": 8,
                    "goldEarned": 10800,
                    "visionScore": 14,
                    "totalDamageDealtToChampions": 16000,
                    "item0": 6655
                }
            ]
        }
    }))
    .unwrap()
}

fn timeline_doc(match_id: &str) -> Document {
    mongodb::bson::to_document(&json!({
        "metadata": { "matchId": match_id },
        "info": {
            "frames": [
                {
                    "timestamp": 0,
                    "participantFrames": {
                        "1": { "totalGold": 500, "minionsKilled": 0, "jungleMinionsKilled": 0 },
                        "6": { "totalGold": 500, "minionsKilled": 0, "jungleMinionsKilled": 0 }
                    },
                    "events": []
                },
                {
                    "timestamp": 600000,
                    "participantFrames": {
                        "1": { "totalGold": 4200, "minionsKilled": 78, "jungleMinionsKilled": 4 },
                        "6": { "totalGold": 3700, "minionsKilled": 70, "jungleMinionsKilled": 2 }
                    },
                    "events": [
                        { "type": "CHAMPION_KILL", "timestamp": 512000, "killerId": 1, "victimId": 6 }
                    ]
                }
            ]
        }
    }))
    .unwrap()
}

#[tokio::test]
async fn organize_dedups_tracks_patch_and_builds_comparisons() {
    let client = match Client::with_uri_str(&mongo_uri()).await {
        Ok(client) => client,
        Err(_) => {
            eprintln!("skipping MongoDB integration test; local MongoDB is not reachable");
            return;
        }
    };
    if client.list_database_names().await.is_err() {
        eprintln!("skipping MongoDB integration test; local MongoDB ping failed");
        return;
    }

    let db_name = format!("lol_coaching_test_{}", std::process::id());
    let db = client.database(&db_name);
    db.drop().await.ok();

    let matches = db.collection::<Document>("matches");
    let timelines = db.collection::<Document>("timelines");
    let players = db.collection::<Document>("players");
    let links = db.collection::<Document>("player_match_links");
    let peers = db.collection::<Document>("peer_matches");
    let local = db.collection::<Document>("player_matches");

    players
        .insert_many(vec![
            doc! { "puuid": "chall-1", "gameName": "ChallOne", "tagLine": "NA1", "tier": "CHALLENGER", "cohort": "challenger" },
            doc! { "puuid": "gold-1", "gameName": "GoldOne", "tagLine": "NA1", "tier": "GOLD", "cohort": "peer" },
        ])
        .await
        .unwrap();

    let mut match_docs = Vec::new();
    let mut timeline_docs = Vec::new();
    let mut link_docs = Vec::new();
    for i in 0..8 {
        let id = format!("NA1_C{i}");
        match_docs.push(match_doc(
            &id,
            "15.24.100.1",
            2_000 + i,
            "chall-1",
            "Ahri",
            true,
        ));
        timeline_docs.push(timeline_doc(&id));
        link_docs.push(doc! { "matchId": &id, "puuid": "chall-1" });
    }
    match_docs.push(match_doc(
        "NA1_C0",
        "15.24.100.1",
        2_000,
        "chall-1",
        "Ahri",
        true,
    ));
    match_docs.push(match_doc(
        "NA1_OLD",
        "15.20.1.1",
        100,
        "chall-1",
        "Ahri",
        false,
    ));
    timeline_docs.push(timeline_doc("NA1_OLD"));
    link_docs.push(doc! { "matchId": "NA1_OLD", "puuid": "chall-1" });

    matches.insert_many(match_docs).await.unwrap();
    timelines.insert_many(timeline_docs).await.unwrap();
    links.insert_many(link_docs).await.unwrap();
    peers
        .insert_one(match_doc(
            "NA1_G1",
            "15.24.100.1",
            3_000,
            "gold-1",
            "Ahri",
            true,
        ))
        .await
        .unwrap();
    local
        .insert_many(vec![
            match_doc("NA1_P1", "15.23.1.1", 4_000, "local-puuid", "Ahri", false),
            match_doc("NA1_P2", "15.24.100.1", 5_000, "local-puuid", "Ahri", true),
        ])
        .await
        .unwrap();

    let dry = organize_database(&db, false).await.unwrap();
    assert_eq!(dry.unique_matches, 10);
    assert!(dry.duplicate_matches >= 1);
    assert!(!dry.applied);

    let applied = organize_database(&db, true).await.unwrap();
    assert!(applied.applied);
    assert_eq!(
        db.collection::<Document>("matches")
            .count_documents(doc! {})
            .await
            .unwrap(),
        9
    );
    assert_eq!(
        db.collection::<Document>(MATCH_PARTICIPANTS)
            .count_documents(doc! {})
            .await
            .unwrap(),
        10
    );

    let indexes = db
        .collection::<Document>(MATCH_PARTICIPANTS)
        .list_index_names()
        .await
        .unwrap();
    assert!(indexes.iter().any(|name| name == "uniq_participant_match"));
    assert!(indexes
        .iter()
        .any(|name| name == "compare_cohort_champ_role_patch"));

    let mut config = AppConfig::default();
    config.riot_id = "Kowaii#NA1".into();
    config.puuid = Some("local-puuid".into());
    config.rank_tier = Some("GOLD".into());
    let bundle = load_app_data(&db, &config).await.unwrap();
    assert_eq!(bundle.last_game.as_ref().unwrap().match_id, "NA1_P2");
    assert_eq!(bundle.recent_games.len(), 2);
    assert_eq!(bundle.meta.current_patch.as_deref(), Some("15.24"));
    assert_eq!(bundle.challenger_games.len(), 8);
    assert!(bundle
        .challenger_games
        .iter()
        .all(|game| game.match_id != "NA1_OLD"));
    assert_eq!(bundle.same_rank_games.len(), 1);
    assert!(bundle.meta.organized);

    db.drop().await.ok();
}
