//! Local-player match history from the Riot Games API and MongoDB.
//!
//! The League client identifies the signed-in player. Match ids, details, and
//! timelines come from Match-V5. Documents already stored in `lol_coaching` are
//! reused so the same match is not downloaded twice.

use crate::config::AppConfig;
use crate::lcu::LocalPlayer;
use crate::models::GameRecord;
use crate::mongo::{connect, records_from_match};
use crate::organize::{match_id, match_payload, timeline_payload};
use anyhow::{Context, Result};
use futures::TryStreamExt;
use lol_api::riot::{MatchQuery, Platform, RiotClient};
use mongodb::bson::{doc, Document};
use mongodb::options::{FindOneOptions, FindOptions, IndexOptions, ReplaceOptions};
use mongodb::{Collection, Database, IndexModel};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub const PLAYER_MATCH_LIMIT: u32 = 50;

const MATCH_LOOKUP_COLLECTIONS: &[&str] = &[
    "player_matches",
    "user_matches",
    "my_matches",
    "matches",
    "match_details",
    "challenger_matches",
    "MatchDetails",
    "rank_matches",
    "peer_matches",
    "same_rank_matches",
];
const TIMELINE_LOOKUP_COLLECTIONS: &[&str] = &[
    "player_timelines",
    "user_timelines",
    "timelines",
    "match_timelines",
    "MatchTimelines",
    "rank_timelines",
    "peer_timelines",
    "same_rank_timelines",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchNeed {
    pub match_id: String,
    pub need_match: bool,
    pub need_timeline: bool,
}

#[derive(Debug, Clone, Default)]
pub struct StoredHistory {
    pub matches: HashMap<String, Value>,
    pub timelines: HashMap<String, Value>,
}

pub fn riot_client_for_region(region: &str) -> Result<RiotClient> {
    let key = lol_api::riot::api_key_from_env().context(
        "Riot API key is missing. Put RIOT_API in the local .env file used for MongoDB.",
    )?;
    let platform = Platform::parse(region).unwrap_or_default();
    RiotClient::new(key, platform).map_err(|err| anyhow::anyhow!("{err}"))
}

/// Match ids newer than `last_known`, using Riot's newest-first id list.
///
/// If the last known id is missing from the list, every returned id is treated
/// as needing a freshness check. Detail and timeline downloads still skip ids
/// that are already stored.
pub fn ids_newer_than(latest_ids: &[String], last_known: Option<&str>) -> Vec<String> {
    let Some(last_known) = last_known.filter(|id| !id.is_empty()) else {
        return latest_ids.to_vec();
    };
    match latest_ids.iter().position(|id| id == last_known) {
        Some(index) => latest_ids[..index].to_vec(),
        None => latest_ids.to_vec(),
    }
}

/// Build the current 50-game window from newly seen ids plus stored ids.
pub fn merge_match_window(newer_ids: &[String], stored_ids: &[String], limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for id in newer_ids.iter().chain(stored_ids.iter()) {
        if seen.insert(id.clone()) {
            out.push(id.clone());
        }
        if out.len() >= limit {
            break;
        }
    }
    out
}

pub fn fetch_plan(
    wanted_ids: &[String],
    stored_matches: &HashSet<String>,
    stored_timelines: &HashSet<String>,
) -> Vec<FetchNeed> {
    wanted_ids
        .iter()
        .filter_map(|match_id| {
            let need_match = !stored_matches.contains(match_id);
            let need_timeline = !stored_timelines.contains(match_id);
            if need_match || need_timeline {
                Some(FetchNeed {
                    match_id: match_id.clone(),
                    need_match,
                    need_timeline,
                })
            } else {
                None
            }
        })
        .collect()
}

pub fn records_from_history(
    match_ids: &[String],
    stored: &StoredHistory,
    player: &LocalPlayer,
) -> Vec<GameRecord> {
    let mut games = Vec::new();
    for id in match_ids {
        let Some(doc) = stored.matches.get(id) else {
            continue;
        };
        if let Some(record) = record_from_riot_match(doc, stored.timelines.get(id), player) {
            games.push(record);
        }
    }
    games.sort_by(|a, b| b.ended_at_ms.cmp(&a.ended_at_ms));
    games
}

pub fn record_from_riot_match(
    doc: &Value,
    timeline: Option<&Value>,
    player: &LocalPlayer,
) -> Option<GameRecord> {
    let payload = match_payload(doc);
    let id = match_id(&payload).or_else(|| match_id(doc)).unwrap_or_default();
    let mut timelines = HashMap::new();
    if let Some(timeline) = timeline {
        timelines.insert(id, timeline_payload(timeline));
    }
    records_from_match(
        &payload,
        &timelines,
        Some(&player.riot_id),
        Some(&player.puuid),
    )
    .into_iter()
    .next()
}

pub async fn load_stored_history(config: &AppConfig, puuid: &str) -> Result<StoredHistory> {
    if !config.mongodb_configured() {
        return Ok(StoredHistory::default());
    }
    let db = connect(config).await?;
    tokio::time::timeout(Duration::from_secs(8), read_stored_history(&db, config, puuid))
        .await
        .map_err(|_| anyhow::anyhow!("MongoDB match-history read timed out"))?
}

pub async fn lookup_stored_ids(
    config: &AppConfig,
    match_ids: &[String],
) -> Result<StoredHistory> {
    if !config.mongodb_configured() || match_ids.is_empty() {
        return Ok(StoredHistory::default());
    }
    let db = connect(config).await?;
    tokio::time::timeout(
        Duration::from_secs(8),
        read_docs_by_ids(&db, config, match_ids),
    )
    .await
    .map_err(|_| anyhow::anyhow!("MongoDB match lookup timed out"))?
}

pub async fn save_player_match(
    config: &AppConfig,
    player: &LocalPlayer,
    match_doc: &Value,
) -> Result<()> {
    if !config.mongodb_configured() {
        return Ok(());
    }
    let Some(id) = match_id(match_doc) else {
        return Ok(());
    };
    let db = connect(config).await?;
    ensure_player_indexes(&db, config).await?;
    let mut stored = match_payload(match_doc);
    if let Some(obj) = stored.as_object_mut() {
        obj.insert("matchId".into(), Value::String(id.clone()));
        obj.insert("puuid".into(), Value::String(player.puuid.clone()));
        obj.insert("riotId".into(), Value::String(player.riot_id.clone()));
    }
    upsert_json(
        &db,
        &config.player_matches_collection,
        &id,
        &stored,
    )
    .await
}

pub async fn save_player_timeline(config: &AppConfig, timeline_doc: &Value) -> Result<()> {
    if !config.mongodb_configured() {
        return Ok(());
    }
    let Some(id) = match_id(timeline_doc) else {
        return Ok(());
    };
    let db = connect(config).await?;
    ensure_player_indexes(&db, config).await?;
    let mut stored = timeline_payload(timeline_doc);
    if let Some(obj) = stored.as_object_mut() {
        obj.insert("matchId".into(), Value::String(id.clone()));
    }
    upsert_json(
        &db,
        &config.player_timelines_collection,
        &id,
        &stored,
    )
    .await
}

/// Read recent match ids. When a last known id is stored, stop paging once that
/// id appears so later launches only collect matches newer than the last fetch.
pub async fn riot_match_ids_until(
    client: &RiotClient,
    puuid: &str,
    last_known: Option<&str>,
) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    let mut start = 0u32;
    let page = if last_known.is_some() { 20 } else { PLAYER_MATCH_LIMIT };
    while (ids.len() as u32) < PLAYER_MATCH_LIMIT {
        let remaining = PLAYER_MATCH_LIMIT - ids.len() as u32;
        let query = MatchQuery {
            start,
            count: remaining.min(page).max(1),
            queue: None,
            match_type: None,
        };
        let page_ids = client
            .match_ids(puuid, &query)
            .await
            .map_err(|err| anyhow::anyhow!("{err}"))?;
        if page_ids.is_empty() {
            break;
        }
        let page_len = page_ids.len() as u32;
        let mut reached_known = false;
        for id in page_ids {
            if ids.iter().any(|seen| seen == &id) {
                continue;
            }
            ids.push(id.clone());
            if last_known.is_some_and(|known| known == id) {
                reached_known = true;
                break;
            }
            if ids.len() as u32 >= PLAYER_MATCH_LIMIT {
                break;
            }
        }
        if reached_known || page_len < query.count {
            break;
        }
        start += page_len;
    }
    Ok(ids)
}

pub async fn load_last_match_id(config: &AppConfig, puuid: &str) -> Result<Option<String>> {
    if !config.mongodb_configured() {
        return Ok(None);
    }
    let db = connect(config).await?;
    tokio::time::timeout(Duration::from_secs(8), read_last_match_id(&db, puuid))
        .await
        .map_err(|_| anyhow::anyhow!("MongoDB last-match read timed out"))?
}

pub async fn save_last_match_id(config: &AppConfig, puuid: &str, match_id: &str) -> Result<()> {
    if !config.mongodb_configured() || puuid.is_empty() || match_id.is_empty() {
        return Ok(());
    }
    let db = connect(config).await?;
    let coll: Collection<Document> = db.collection("player_history_meta");
    coll.replace_one(
        doc! { "puuid": puuid },
        doc! {
            "puuid": puuid,
            "lastMatchId": match_id,
            "updatedAtMs": chrono::Utc::now().timestamp_millis(),
        },
    )
    .with_options(ReplaceOptions::builder().upsert(true).build())
    .await?;
    Ok(())
}

async fn read_last_match_id(db: &Database, puuid: &str) -> Result<Option<String>> {
    let coll: Collection<Document> = db.collection("player_history_meta");
    let Some(doc) = coll.find_one(doc! { "puuid": puuid }).await? else {
        return Ok(None);
    };
    Ok(doc
        .get_str("lastMatchId")
        .ok()
        .map(|value| value.to_string())
        .filter(|value| !value.is_empty()))
}

async fn read_stored_history(
    db: &Database,
    config: &AppConfig,
    puuid: &str,
) -> Result<StoredHistory> {
    let mut stored = StoredHistory::default();
    let collections = db.list_collection_names().await.unwrap_or_default();
    let match_collection = if collections
        .iter()
        .any(|name| name == &config.player_matches_collection)
    {
        config.player_matches_collection.as_str()
    } else {
        "player_matches"
    };
    if collections.iter().any(|name| name == match_collection) {
        let collection: Collection<Document> = db.collection(match_collection);
        let filter = doc! {
            "$or": [
                { "puuid": puuid },
                { "metadata.participants": puuid },
                { "info.participants.puuid": puuid },
            ]
        };
        let options = FindOptions::builder()
            .sort(doc! { "info.gameEndTimestamp": -1, "info.gameCreation": -1 })
            .limit(PLAYER_MATCH_LIMIT as i64)
            .build();
        let mut cursor = collection.find(filter).with_options(options).await?;
        while let Some(doc) = cursor.try_next().await? {
            let json = crate::mongo::bson_to_json(doc);
            if let Some(id) = match_id(&json) {
                stored.matches.insert(id, json);
            }
        }
    }

    let ids: Vec<String> = stored.matches.keys().cloned().collect();
    let timelines = read_timelines_by_ids(db, config, &ids, &collections).await?;
    stored.timelines = timelines;
    Ok(stored)
}

async fn read_docs_by_ids(
    db: &Database,
    config: &AppConfig,
    match_ids: &[String],
) -> Result<StoredHistory> {
    let collections = db.list_collection_names().await.unwrap_or_default();
    let mut stored = StoredHistory::default();
    for id in match_ids {
        if let Some(doc) = find_match_doc(db, config, id, &collections).await? {
            stored.matches.insert(id.clone(), doc);
        }
    }
    stored.timelines = read_timelines_by_ids(db, config, match_ids, &collections).await?;
    Ok(stored)
}

async fn read_timelines_by_ids(
    db: &Database,
    config: &AppConfig,
    match_ids: &[String],
    collections: &[String],
) -> Result<HashMap<String, Value>> {
    let mut timelines = HashMap::new();
    for id in match_ids {
        if let Some(doc) = find_timeline_doc(db, config, id, collections).await? {
            timelines.insert(id.clone(), doc);
        }
    }
    Ok(timelines)
}

async fn find_match_doc(
    db: &Database,
    config: &AppConfig,
    id: &str,
    collections: &[String],
) -> Result<Option<Value>> {
    let mut names = vec![config.player_matches_collection.as_str()];
    names.extend(MATCH_LOOKUP_COLLECTIONS.iter().copied());
    find_in_collections(db, id, collections, &names, true).await
}

async fn find_timeline_doc(
    db: &Database,
    config: &AppConfig,
    id: &str,
    collections: &[String],
) -> Result<Option<Value>> {
    let mut names = vec![config.player_timelines_collection.as_str()];
    names.extend(TIMELINE_LOOKUP_COLLECTIONS.iter().copied());
    find_in_collections(db, id, collections, &names, false).await
}

async fn find_in_collections(
    db: &Database,
    id: &str,
    collections: &[String],
    names: &[&str],
    want_match: bool,
) -> Result<Option<Value>> {
    let mut seen = HashSet::new();
    for name in names {
        if !seen.insert(*name) {
            continue;
        }
        if !collections.iter().any(|existing| existing == name) {
            continue;
        }
        let collection: Collection<Document> = db.collection(name);
        let filter = doc! {
            "$or": [
                { "matchId": id },
                { "metadata.matchId": id },
                { "match.metadata.matchId": id },
                { "data.metadata.matchId": id },
            ]
        };
        if let Some(doc) = collection
            .find_one(filter)
            .with_options(FindOneOptions::builder().build())
            .await?
        {
            let json = crate::mongo::bson_to_json(doc);
            let payload = if want_match {
                match_payload(&json)
            } else {
                timeline_payload(&json)
            };
            return Ok(Some(payload));
        }
    }
    Ok(None)
}

async fn upsert_json(db: &Database, collection: &str, match_id: &str, value: &Value) -> Result<()> {
    let document = mongodb::bson::to_document(value).context("converting match JSON for MongoDB")?;
    let coll: Collection<Document> = db.collection(collection);
    coll.replace_one(doc! { "matchId": match_id }, document)
        .with_options(ReplaceOptions::builder().upsert(true).build())
        .await?;
    Ok(())
}

async fn ensure_player_indexes(db: &Database, config: &AppConfig) -> Result<()> {
    create_unique_match_id(db, &config.player_matches_collection).await?;
    create_unique_match_id(db, &config.player_timelines_collection).await?;
    Ok(())
}

async fn create_unique_match_id(db: &Database, collection: &str) -> Result<()> {
    let model = IndexModel::builder()
        .keys(doc! { "matchId": 1 })
        .options(
            IndexOptions::builder()
                .unique(true)
                .name("uniq_player_match_id".to_string())
                .sparse(true)
                .build(),
        )
        .build();
    db.collection::<Document>(collection)
        .create_index(model)
        .await
        .ok();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn player() -> LocalPlayer {
        LocalPlayer {
            riot_id: "Kowaii#NA1".into(),
            region: "North America".into(),
            puuid: "me".into(),
        }
    }

    fn sample_match(id: &str) -> Value {
        json!({
            "metadata": { "matchId": id, "participants": ["me"] },
            "info": {
                "gameDuration": 1800,
                "gameEndTimestamp": 2_000,
                "queueId": 420,
                "participants": [
                    {
                        "puuid": "me",
                        "riotIdGameName": "Kowaii",
                        "riotIdTagline": "NA1",
                        "participantId": 1,
                        "teamId": 100,
                        "championName": "Ahri",
                        "teamPosition": "MIDDLE",
                        "win": true,
                        "kills": 8,
                        "deaths": 3,
                        "assists": 11,
                        "totalMinionsKilled": 220,
                        "neutralMinionsKilled": 12,
                        "goldEarned": 13000,
                        "visionScore": 20,
                        "totalDamageDealtToChampions": 24000
                    },
                    {
                        "puuid": "opp",
                        "participantId": 6,
                        "teamId": 200,
                        "championName": "Syndra",
                        "teamPosition": "MIDDLE",
                        "win": false,
                        "kills": 3,
                        "deaths": 8,
                        "assists": 4,
                        "totalMinionsKilled": 190,
                        "neutralMinionsKilled": 4,
                        "goldEarned": 11000,
                        "visionScore": 12,
                        "totalDamageDealtToChampions": 16000
                    }
                ]
            }
        })
    }

    #[test]
    fn fetch_plan_skips_matches_already_stored_with_timelines() {
        let wanted = vec!["NA1_1".into(), "NA1_2".into(), "NA1_3".into()];
        let stored_matches = HashSet::from(["NA1_1".into(), "NA1_2".into()]);
        let stored_timelines = HashSet::from(["NA1_1".into()]);
        let plan = fetch_plan(&wanted, &stored_matches, &stored_timelines);
        assert_eq!(
            plan,
            vec![
                FetchNeed {
                    match_id: "NA1_2".into(),
                    need_match: false,
                    need_timeline: true,
                },
                FetchNeed {
                    match_id: "NA1_3".into(),
                    need_match: true,
                    need_timeline: true,
                },
            ]
        );
    }

    #[test]
    fn riot_match_v5_becomes_the_local_player_record() {
        let record = record_from_riot_match(&sample_match("NA1_50"), None, &player()).unwrap();
        assert_eq!(record.champion, "Ahri");
        assert_eq!(record.opponent, "Syndra");
        assert_eq!(record.role, "Mid lane");
        assert_eq!(record.kills, 8);
        assert_eq!(record.deaths, 3);
        assert!(record.won);
    }

    #[test]
    fn stored_history_keeps_the_requested_match_order() {
        let mut stored = StoredHistory::default();
        stored
            .matches
            .insert("NA1_NEW".into(), sample_match("NA1_NEW"));
        stored
            .matches
            .insert("NA1_OLD".into(), sample_match("NA1_OLD"));
        let games = records_from_history(
            &["NA1_NEW".into(), "NA1_OLD".into()],
            &stored,
            &player(),
        );
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].match_id, "NA1_NEW");
    }

    #[test]
    fn later_fetch_keeps_only_ids_newer_than_the_last_known_match() {
        let latest = vec![
            "NA1_3".into(),
            "NA1_2".into(),
            "NA1_1".into(),
            "NA1_0".into(),
        ];
        assert_eq!(
            ids_newer_than(&latest, Some("NA1_1")),
            vec!["NA1_3".to_string(), "NA1_2".to_string()]
        );
        assert!(ids_newer_than(&latest, Some("NA1_3")).is_empty());
        assert_eq!(ids_newer_than(&latest, None), latest);
    }

    #[test]
    fn newer_matches_plus_stored_matches_form_the_fifty_game_window() {
        let newer = vec!["NA1_52".into(), "NA1_51".into()];
        let stored = (1..=50)
            .rev()
            .map(|n| format!("NA1_{n}"))
            .collect::<Vec<_>>();
        let window = merge_match_window(&newer, &stored, 50);
        assert_eq!(window.len(), 50);
        assert_eq!(window[0], "NA1_52");
        assert_eq!(window[1], "NA1_51");
        assert_eq!(window[2], "NA1_50");
        assert_eq!(window[49], "NA1_3");
        assert!(!window.iter().any(|id| id == "NA1_1" || id == "NA1_2"));
    }
}
