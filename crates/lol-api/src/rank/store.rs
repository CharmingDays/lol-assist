use crate::error::{ApiError, Result};
use async_trait::async_trait;
use mongodb::bson::{doc, Document};
use mongodb::{Client, Collection};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

pub const DATABASE_NAME: &str = "lol_coaching";
pub const MATCHES_COLLECTION: &str = "rank_matches";
pub const TIMELINES_COLLECTION: &str = "rank_timelines";
pub const PLAYERS_COLLECTION: &str = "rank_players";
pub const RUNS_COLLECTION: &str = "rank_runs";
pub const META_COLLECTION: &str = "rank_meta";

#[async_trait]
pub trait RankStore: Send + Sync {
    async fn match_doc(&self, match_id: &str) -> Result<Option<Value>>;
    async fn timeline_doc(&self, match_id: &str) -> Result<Option<Value>>;
    async fn save_match(&self, match_id: &str, doc: Value) -> Result<()>;
    async fn save_timeline(&self, match_id: &str, doc: Value) -> Result<()>;
    async fn save_player(&self, puuid: &str, doc: Value) -> Result<()>;
    async fn save_run(&self, doc: Value) -> Result<()>;
    async fn save_meta(&self, doc: Value) -> Result<()>;
}

pub fn allowed_database(name: &str) -> Result<String> {
    let trimmed = name.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("discord") {
        return Err(ApiError::message(
            "refusing to use a Discord database; local rank data belongs in lol_coaching",
        ));
    }
    if trimmed != DATABASE_NAME {
        return Err(ApiError::message(
            "local rank data is stored only in MongoDB database lol_coaching",
        ));
    }
    Ok(DATABASE_NAME.into())
}

pub fn redact_mongo_uri(uri: &str) -> String {
    if let Some(scheme_end) = uri.find("://") {
        let rest = &uri[scheme_end + 3..];
        if let Some(at) = rest.find('@') {
            let creds = &rest[..at];
            if let Some(colon) = creds.find(':') {
                return format!(
                    "{}://{}:[redacted]@{}",
                    &uri[..scheme_end],
                    &creds[..colon],
                    &rest[at + 1..]
                );
            }
        }
    }
    "mongodb://[redacted]".into()
}

pub fn match_id_of(doc: &Value) -> Option<String> {
    doc.pointer("/metadata/matchId")
        .and_then(|value| value.as_str())
        .map(|value| value.to_string())
        .or_else(|| {
            doc.get("matchId")
                .and_then(|value| value.as_str())
                .map(|value| value.to_string())
        })
}

#[derive(Default)]
pub struct MemoryRankStore {
    matches: Mutex<HashMap<String, Value>>,
    timelines: Mutex<HashMap<String, Value>>,
    players: Mutex<HashMap<String, Value>>,
    runs: Mutex<Vec<Value>>,
    meta: Mutex<Option<Value>>,
}

#[async_trait]
impl RankStore for MemoryRankStore {
    async fn match_doc(&self, match_id: &str) -> Result<Option<Value>> {
        Ok(self.matches.lock().unwrap().get(match_id).cloned())
    }

    async fn timeline_doc(&self, match_id: &str) -> Result<Option<Value>> {
        Ok(self.timelines.lock().unwrap().get(match_id).cloned())
    }

    async fn save_match(&self, match_id: &str, doc: Value) -> Result<()> {
        self.matches.lock().unwrap().insert(match_id.into(), doc);
        Ok(())
    }

    async fn save_timeline(&self, match_id: &str, doc: Value) -> Result<()> {
        self.timelines.lock().unwrap().insert(match_id.into(), doc);
        Ok(())
    }

    async fn save_player(&self, puuid: &str, doc: Value) -> Result<()> {
        self.players.lock().unwrap().insert(puuid.into(), doc);
        Ok(())
    }

    async fn save_run(&self, doc: Value) -> Result<()> {
        self.runs.lock().unwrap().push(doc);
        Ok(())
    }

    async fn save_meta(&self, doc: Value) -> Result<()> {
        *self.meta.lock().unwrap() = Some(doc);
        Ok(())
    }
}

impl MemoryRankStore {
    pub fn match_count(&self) -> usize {
        self.matches.lock().unwrap().len()
    }

    pub fn meta(&self) -> Option<Value> {
        self.meta.lock().unwrap().clone()
    }
}

pub struct MongoRankStore {
    matches: Collection<Document>,
    timelines: Collection<Document>,
    players: Collection<Document>,
    runs: Collection<Document>,
    meta: Collection<Document>,
}

impl MongoRankStore {
    pub async fn connect_from_env() -> Result<Self> {
        let uri = std::env::var("MONGODB_URI").map_err(|_| {
            ApiError::message("MONGODB_URI is not set; local rank data needs MongoDB")
        })?;
        if uri.trim().is_empty() {
            return Err(ApiError::message(
                "MONGODB_URI is not set; local rank data needs MongoDB",
            ));
        }
        let database = std::env::var("MONGODB_DATABASE").unwrap_or_else(|_| DATABASE_NAME.into());
        Self::connect(&uri, &database).await
    }

    pub async fn connect(uri: &str, database: &str) -> Result<Self> {
        let database = allowed_database(database)?;
        let client = tokio::time::timeout(Duration::from_secs(8), Client::with_uri_str(uri))
            .await
            .map_err(|_| ApiError::message("MongoDB connection timed out"))?
            .map_err(|_| {
                ApiError::message(format!(
                    "MongoDB connection failed for {}",
                    redact_mongo_uri(uri)
                ))
            })?;
        let db = client.database(&database);
        Ok(Self {
            matches: db.collection(MATCHES_COLLECTION),
            timelines: db.collection(TIMELINES_COLLECTION),
            players: db.collection(PLAYERS_COLLECTION),
            runs: db.collection(RUNS_COLLECTION),
            meta: db.collection(META_COLLECTION),
        })
    }
}

#[async_trait]
impl RankStore for MongoRankStore {
    async fn match_doc(&self, match_id: &str) -> Result<Option<Value>> {
        find_by_match_id(&self.matches, match_id).await
    }

    async fn timeline_doc(&self, match_id: &str) -> Result<Option<Value>> {
        find_by_match_id(&self.timelines, match_id).await
    }

    async fn save_match(&self, match_id: &str, doc: Value) -> Result<()> {
        upsert_by_match_id(&self.matches, match_id, doc).await
    }

    async fn save_timeline(&self, match_id: &str, doc: Value) -> Result<()> {
        upsert_by_match_id(&self.timelines, match_id, doc).await
    }

    async fn save_player(&self, puuid: &str, doc: Value) -> Result<()> {
        let bson = json_to_doc(&doc)?;
        self.players
            .replace_one(doc! { "puuid": puuid }, bson)
            .upsert(true)
            .await
            .map_err(|_| ApiError::message("could not save rank player"))?;
        Ok(())
    }

    async fn save_run(&self, doc: Value) -> Result<()> {
        self.runs
            .insert_one(json_to_doc(&doc)?)
            .await
            .map_err(|_| ApiError::message("could not save rank crawl run"))?;
        Ok(())
    }

    async fn save_meta(&self, doc: Value) -> Result<()> {
        let bson = json_to_doc(&doc)?;
        self.meta
            .replace_one(doc! { "_id": "current" }, bson)
            .upsert(true)
            .await
            .map_err(|_| ApiError::message("could not save rank patch metadata"))?;
        Ok(())
    }
}

async fn find_by_match_id(
    collection: &Collection<Document>,
    match_id: &str,
) -> Result<Option<Value>> {
    let found = collection
        .find_one(doc! { "metadata.matchId": match_id })
        .await
        .map_err(|_| ApiError::message("could not read stored rank match data"))?;
    Ok(found.map(|doc| {
        let bson = mongodb::bson::Bson::Document(doc);
        bson.into_relaxed_extjson()
    }))
}

async fn upsert_by_match_id(
    collection: &Collection<Document>,
    match_id: &str,
    doc: Value,
) -> Result<()> {
    collection
        .replace_one(doc! { "metadata.matchId": match_id }, json_to_doc(&doc)?)
        .upsert(true)
        .await
        .map_err(|_| ApiError::message("could not save rank match data"))?;
    Ok(())
}

fn json_to_doc(value: &Value) -> Result<Document> {
    mongodb::bson::to_document(value)
        .map_err(|_| ApiError::message("could not encode MongoDB document"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_discord_and_other_databases() {
        assert!(allowed_database("lol_coaching").is_ok());
        assert!(allowed_database("discord").is_err());
        assert!(allowed_database("kurusaki").is_err());
    }

    #[test]
    fn redacts_mongo_password() {
        let redacted = redact_mongo_uri("mongodb://coach:secret-pass@orange-pi:27017");
        assert!(!redacted.contains("secret-pass"));
        assert!(redacted.contains("[redacted]"));
    }
}
