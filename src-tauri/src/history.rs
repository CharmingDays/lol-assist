//! Local-player match history from the Riot Games API and MongoDB.
//!
//! The League client identifies the signed-in player. Match ids, details, and
//! timelines come from Match-V5. Documents already stored in `lol_coaching` are
//! reused so the same match is not downloaded twice.

use crate::config::AppConfig;
use crate::lcu::LocalPlayer;
use crate::models::GameRecord;
use crate::mongo::{connect, records_from_match};
use crate::organize::{
    looks_like_link, looks_like_match, match_id, match_payload, timeline_payload,
};
use anyhow::{Context, Result};
use futures::TryStreamExt;
use lol_api::riot::{MatchQuery, Platform, RiotClient};
use mongodb::bson::{doc, Document};
use mongodb::options::{FindOneOptions, FindOptions, IndexOptions, ReplaceOptions};
use mongodb::{Collection, Database, IndexModel};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub const PLAYER_MATCH_LIMIT: u32 = 20;

/// Challenger collector link collections. Full local-player matches must not
/// be written here, or `{ puuid, match_id }` rows can be overwritten or mixed.
const LINK_COLLECTIONS: &[&str] = &[
    "player_matches",
    "player_match_links",
    "match_players",
    "challenger_player_matches",
];

pub const DEFAULT_LOCAL_MATCH_COLLECTION: &str = "local_player_matches";

const MATCH_LOOKUP_COLLECTIONS: &[&str] = &[
    "local_player_matches",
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

pub fn split_riot_id(riot_id: &str) -> Result<(String, String)> {
    match riot_id.split_once('#') {
        Some((name, tag)) if !name.trim().is_empty() && !tag.trim().is_empty() => {
            Ok((name.trim().to_string(), tag.trim().to_string()))
        }
        _ => anyhow::bail!("Signed-in Riot ID is missing a tag line"),
    }
}

/// League client PUUIDs are 36-character UUIDs. Match-V5 needs the encrypted
/// Riot API PUUID from Account-V1, looked up by Riot ID.
pub async fn resolve_api_puuid(client: &RiotClient, riot_id: &str) -> Result<String> {
    let (game_name, tag_line) = split_riot_id(riot_id)?;
    let account = client
        .account_by_riot_id(&game_name, &tag_line)
        .await
        .map_err(|err| anyhow::anyhow!("{err}"))?;
    if account.puuid.trim().is_empty() {
        anyhow::bail!("Riot account lookup did not return a player id");
    }
    Ok(account.puuid)
}

pub fn history_player(local: &LocalPlayer, api_puuid: &str) -> LocalPlayer {
    LocalPlayer {
        riot_id: local.riot_id.clone(),
        region: local.region.clone(),
        puuid: api_puuid.to_string(),
        profile_icon_id: local.profile_icon_id,
    }
}

/// Collection used to persist the signed-in player's Match-V5 documents.
/// `player_matches` is reserved for Challenger link rows.
pub fn local_match_collection(config: &AppConfig) -> String {
    let name = config.player_matches_collection.trim();
    if name.is_empty() || LINK_COLLECTIONS.contains(&name) {
        DEFAULT_LOCAL_MATCH_COLLECTION.into()
    } else {
        name.to_string()
    }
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

/// Build the current 20-game window from newly seen ids plus stored ids.
pub fn merge_match_window(
    newer_ids: &[String],
    stored_ids: &[String],
    limit: usize,
) -> Vec<String> {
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
    let id = match_id(&payload)
        .or_else(|| match_id(doc))
        .unwrap_or_default();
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
    tokio::time::timeout(
        Duration::from_secs(8),
        read_stored_history(&db, config, puuid),
    )
    .await
    .map_err(|_| anyhow::anyhow!("MongoDB match-history read timed out"))?
}

pub async fn lookup_stored_ids(config: &AppConfig, match_ids: &[String]) -> Result<StoredHistory> {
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
        anyhow::bail!("downloaded match is missing a match id");
    };
    let db = connect(config).await?;
    let collection = writable_match_collection(&db, config).await?;
    ensure_player_indexes(&db, &collection, &config.player_timelines_collection).await?;
    let mut stored = match_payload(match_doc);
    if let Some(obj) = stored.as_object_mut() {
        obj.insert("matchId".into(), Value::String(id.clone()));
        obj.insert("puuid".into(), Value::String(player.puuid.clone()));
        obj.insert("riotId".into(), Value::String(player.riot_id.clone()));
    }
    upsert_json(&db, &collection, &id, &stored).await
}

pub async fn save_player_timeline(config: &AppConfig, timeline_doc: &Value) -> Result<()> {
    if !config.mongodb_configured() {
        return Ok(());
    }
    let Some(id) = match_id(timeline_doc) else {
        anyhow::bail!("downloaded timeline is missing a match id");
    };
    let db = connect(config).await?;
    let match_collection = writable_match_collection(&db, config).await?;
    ensure_player_indexes(&db, &match_collection, &config.player_timelines_collection).await?;
    let mut stored = timeline_payload(timeline_doc);
    if let Some(obj) = stored.as_object_mut() {
        obj.insert("matchId".into(), Value::String(id.clone()));
    }
    upsert_json(&db, &config.player_timelines_collection, &id, &stored).await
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
    let page = if last_known.is_some() {
        20
    } else {
        PLAYER_MATCH_LIMIT
    };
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
    save_history_progress(config, puuid, Some(match_id), &[]).await
}

/// Record fetch progress so a close or interruption can resume from matches
/// already stored instead of downloading the same payloads again.
pub async fn save_history_progress(
    config: &AppConfig,
    puuid: &str,
    last_match_id: Option<&str>,
    stored_ids: &[String],
) -> Result<()> {
    if !config.mongodb_configured() || puuid.is_empty() {
        return Ok(());
    }
    let db = connect(config).await?;
    let coll: Collection<Document> = db.collection("player_history_meta");
    let existing = coll.find_one(doc! { "puuid": puuid }).await?;
    let last = last_match_id
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .or_else(|| {
            existing
                .as_ref()
                .and_then(|doc| doc.get_str("lastMatchId").ok())
                .map(str::to_string)
        })
        .unwrap_or_default();
    let stored: Vec<String> = if stored_ids.is_empty() {
        existing
            .as_ref()
            .and_then(|doc| doc.get_array("storedMatchIds").ok())
            .map(|rows| {
                rows.iter()
                    .filter_map(|value| value.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        stored_ids.to_vec()
    };
    coll.replace_one(
        doc! { "puuid": puuid },
        doc! {
            "puuid": puuid,
            "lastMatchId": last,
            "storedMatchIds": stored,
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
    let mut match_collections = vec![local_match_collection(config)];
    if config.player_matches_collection != match_collections[0] {
        match_collections.push(config.player_matches_collection.clone());
    }
    for match_collection in match_collections {
        if !collections.iter().any(|name| name == &match_collection) {
            continue;
        }
        let collection: Collection<Document> = db.collection(&match_collection);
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
            if looks_like_link(&json) || !looks_like_match(&json) {
                continue;
            }
            if let Some(id) = match_id(&json) {
                stored.matches.entry(id).or_insert(json);
            }
        }
        if stored.matches.len() >= PLAYER_MATCH_LIMIT as usize {
            break;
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
    let local = local_match_collection(config);
    let mut names = vec![local.as_str(), config.player_matches_collection.as_str()];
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
            if want_match && (looks_like_link(&json) || !looks_like_match(&json)) {
                continue;
            }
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
    let document =
        mongodb::bson::to_document(value).context("converting match JSON for MongoDB")?;
    let coll: Collection<Document> = db.collection(collection);
    coll.replace_one(doc! { "matchId": match_id }, document)
        .with_options(ReplaceOptions::builder().upsert(true).build())
        .await?;
    Ok(())
}

async fn writable_match_collection(db: &Database, config: &AppConfig) -> Result<String> {
    let preferred = local_match_collection(config);
    if collection_holds_links(db, &preferred).await? {
        return Ok(DEFAULT_LOCAL_MATCH_COLLECTION.into());
    }
    Ok(preferred)
}

async fn collection_holds_links(db: &Database, name: &str) -> Result<bool> {
    let collections = db.list_collection_names().await.unwrap_or_default();
    if !collections.iter().any(|existing| existing == name) {
        return Ok(false);
    }
    let collection: Collection<Document> = db.collection(name);
    let Some(doc) = collection.find_one(doc! {}).await? else {
        return Ok(false);
    };
    Ok(looks_like_link(&crate::mongo::bson_to_json(doc)))
}

async fn ensure_player_indexes(
    db: &Database,
    match_collection: &str,
    timeline_collection: &str,
) -> Result<()> {
    if !LINK_COLLECTIONS.contains(&match_collection) {
        create_unique_match_id(db, match_collection).await?;
    }
    create_unique_match_id(db, timeline_collection).await?;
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
            profile_icon_id: None,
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
        let games = records_from_history(&["NA1_NEW".into(), "NA1_OLD".into()], &stored, &player());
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
    fn newer_matches_plus_stored_matches_form_the_twenty_game_window() {
        let newer = vec!["NA1_22".into(), "NA1_21".into()];
        let stored = (1..=20)
            .rev()
            .map(|n| format!("NA1_{n}"))
            .collect::<Vec<_>>();
        let window = merge_match_window(&newer, &stored, PLAYER_MATCH_LIMIT as usize);
        assert_eq!(PLAYER_MATCH_LIMIT, 20);
        assert_eq!(window.len(), 20);
        assert_eq!(window[0], "NA1_22");
        assert_eq!(window[1], "NA1_21");
        assert_eq!(window[2], "NA1_20");
        assert_eq!(window[19], "NA1_3");
        assert!(!window.iter().any(|id| id == "NA1_1" || id == "NA1_2"));
    }

    #[test]
    fn riot_id_with_spaces_splits_for_account_lookup() {
        let (name, tag) = split_riot_id("grow everyday#NA1").unwrap();
        assert_eq!(name, "grow everyday");
        assert_eq!(tag, "NA1");
        assert!(split_riot_id("Summoner").is_err());
    }

    #[test]
    fn local_matches_are_not_written_to_challenger_link_collections() {
        let mut config = AppConfig::default();
        assert_eq!(local_match_collection(&config), "local_player_matches");
        config.player_matches_collection = "player_matches".into();
        assert_eq!(local_match_collection(&config), "local_player_matches");
        config.player_matches_collection = "player_match_links".into();
        assert_eq!(local_match_collection(&config), "local_player_matches");
        config.player_matches_collection = "my_custom_local_matches".into();
        assert_eq!(local_match_collection(&config), "my_custom_local_matches");
    }

    #[test]
    fn interrupted_fetch_resumes_from_matches_already_stored() {
        let wanted = vec![
            "NA1_5".into(),
            "NA1_4".into(),
            "NA1_3".into(),
            "NA1_2".into(),
            "NA1_1".into(),
        ];
        let stored_matches = HashSet::from(["NA1_5".into(), "NA1_4".into()]);
        let stored_timelines = HashSet::from(["NA1_5".into()]);
        let plan = fetch_plan(&wanted, &stored_matches, &stored_timelines);
        assert_eq!(
            plan.iter()
                .map(|need| need.match_id.as_str())
                .collect::<Vec<_>>(),
            vec!["NA1_4", "NA1_3", "NA1_2", "NA1_1"]
        );
        assert!(!plan[0].need_match);
        assert!(plan[0].need_timeline);
        assert!(plan[1].need_match && plan[1].need_timeline);
        assert!(!plan.iter().any(|need| need.match_id == "NA1_5"));
    }

    #[tokio::test]
    async fn account_v1_resolves_the_riot_api_puuid_from_riot_id() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || serve_account_and_reject_lcu_puuid(listener));
        let client = lol_api::riot::RiotClient::with_bases(
            lol_api::Secret::new("test-riot-key-not-real"),
            lol_api::riot::Platform::Na1,
            format!("http://127.0.0.1:{port}"),
            format!("http://127.0.0.1:{port}"),
            lol_api::riot::RateLimitConfig {
                per_second: 20,
                per_two_minutes: 100,
            },
        )
        .unwrap();

        let api_puuid = resolve_api_puuid(&client, "grow everyday#NA1")
            .await
            .unwrap();
        assert_eq!(api_puuid.len(), 78);
        assert_ne!(api_puuid, "12345678-1234-1234-1234-1234567890ab");

        let lcu_ids =
            riot_match_ids_until(&client, "12345678-1234-1234-1234-1234567890ab", None).await;
        assert!(lcu_ids.is_err());

        let ids = riot_match_ids_until(&client, &api_puuid, None)
            .await
            .unwrap();
        assert_eq!(ids, vec!["NA1_50".to_string(), "NA1_49".to_string()]);
    }

    fn serve_account_and_reject_lcu_puuid(listener: std::net::TcpListener) {
        use std::io::{Read, Write};
        let api_puuid =
            "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnop";
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]);
            let (status, body) = if request.contains("/riot/account/v1/accounts/by-riot-id/") {
                (
                    "200 OK",
                    format!(
                        r#"{{"puuid":"{api_puuid}","gameName":"grow everyday","tagLine":"NA1"}}"#
                    ),
                )
            } else if request.contains("12345678-1234-1234-1234-1234567890ab") {
                (
                    "400 Bad Request",
                    r#"{"status":{"message":"Exception decrypting","status_code":400}}"#.into(),
                )
            } else if request.contains(&format!("/lol/match/v5/matches/by-puuid/{api_puuid}/ids")) {
                ("200 OK", r#"["NA1_50","NA1_49"]"#.into())
            } else {
                (
                    "404 Not Found",
                    r#"{"status":{"message":"not found"}}"#.into(),
                )
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    }

    #[tokio::test]
    async fn saved_local_matches_leave_challenger_link_rows_untouched() {
        let uri = "mongodb://127.0.0.1:27017";
        let client = match mongodb::Client::with_uri_str(uri).await {
            Ok(client) => client,
            Err(_) => {
                eprintln!("skipping MongoDB persistence test; local MongoDB is not reachable");
                return;
            }
        };
        if client.list_database_names().await.is_err() {
            eprintln!("skipping MongoDB persistence test; local MongoDB ping failed");
            return;
        }

        let db_name = format!("lol_assist_history_{}", std::process::id());
        let db = client.database(&db_name);
        db.drop().await.ok();
        db.collection::<mongodb::bson::Document>("player_matches")
            .insert_many(vec![
                doc! { "puuid": "chall-1", "match_id": "NA1_LINK", "discovered_at": 1 },
                doc! { "puuid": "chall-2", "match_id": "NA1_LINK2", "discovered_at": 2 },
            ])
            .await
            .unwrap();

        let mut config = AppConfig::default();
        config.mongodb_uri = Some(uri.into());
        config.mongodb_database = db_name.clone();
        config.player_matches_collection = "player_matches".into();

        let player = LocalPlayer {
            riot_id: "grow everyday#NA1".into(),
            region: "North America".into(),
            puuid: "api-puuid-78-characters-long-enough-for-this-test-value-0001".into(),
            profile_icon_id: None,
        };
        save_player_match(&config, &player, &sample_match("NA1_LOCAL"))
            .await
            .unwrap();
        save_player_timeline(
            &config,
            &json!({
                "metadata": { "matchId": "NA1_LOCAL" },
                "info": { "frames": [{ "timestamp": 0, "events": [] }] }
            }),
        )
        .await
        .unwrap();
        save_history_progress(
            &config,
            &player.puuid,
            Some("NA1_LOCAL"),
            &["NA1_LOCAL".into()],
        )
        .await
        .unwrap();

        let links = db
            .collection::<mongodb::bson::Document>("player_matches")
            .count_documents(doc! {})
            .await
            .unwrap();
        assert_eq!(links, 2);
        let stored_links = db
            .collection::<mongodb::bson::Document>("player_matches")
            .find_one(doc! { "match_id": "NA1_LINK" })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored_links.get_str("puuid").unwrap(), "chall-1");
        assert!(stored_links.get("info").is_none());

        let local = db
            .collection::<mongodb::bson::Document>("local_player_matches")
            .count_documents(doc! { "matchId": "NA1_LOCAL" })
            .await
            .unwrap();
        assert_eq!(local, 1);
        let timelines = db
            .collection::<mongodb::bson::Document>("player_timelines")
            .count_documents(doc! { "matchId": "NA1_LOCAL" })
            .await
            .unwrap();
        assert_eq!(timelines, 1);
        let meta = db
            .collection::<mongodb::bson::Document>("player_history_meta")
            .find_one(doc! { "puuid": &player.puuid })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(meta.get_str("lastMatchId").unwrap(), "NA1_LOCAL");

        let loaded = load_stored_history(&config, &player.puuid).await.unwrap();
        assert!(loaded.matches.contains_key("NA1_LOCAL"));
        assert!(loaded.timelines.contains_key("NA1_LOCAL"));
        let plan = fetch_plan(
            &["NA1_LOCAL".into(), "NA1_NEXT".into()],
            &loaded.matches.keys().cloned().collect(),
            &loaded.timelines.keys().cloned().collect(),
        );
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].match_id, "NA1_NEXT");

        db.drop().await.ok();
    }
}
