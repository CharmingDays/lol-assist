use anyhow::{Context, Result};
use serde::Deserialize;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub riot_id: String,
    pub region: String,
    pub puuid: Option<String>,
    pub rank_tier: Option<String>,
    pub current_patch: Option<String>,
    pub mongodb_uri: Option<String>,
    pub mongodb_database: String,
    pub matches_collection: String,
    pub timelines_collection: String,
    pub player_matches_collection: String,
    pub player_timelines_collection: String,
    pub update_token: Option<String>,
    pub config_path: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
struct FileConfig {
    player: Option<PlayerSection>,
    mongodb: Option<MongoSection>,
    updates: Option<UpdateSection>,
}

#[derive(Debug, Default, Deserialize)]
struct UpdateSection {
    github_token: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct PlayerSection {
    riot_id: Option<String>,
    region: Option<String>,
    puuid: Option<String>,
    rank_tier: Option<String>,
    current_patch: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct MongoSection {
    uri: Option<String>,
    database: Option<String>,
    matches_collection: Option<String>,
    timelines_collection: Option<String>,
    player_matches_collection: Option<String>,
    player_timelines_collection: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            riot_id: "Kowaii#NA1".into(),
            region: "North America".into(),
            puuid: None,
            rank_tier: None,
            current_patch: None,
            mongodb_uri: None,
            mongodb_database: "lol_coaching".into(),
            matches_collection: "matches".into(),
            timelines_collection: "timelines".into(),
            player_matches_collection: "player_matches".into(),
            player_timelines_collection: "player_timelines".into(),
            update_token: None,
            config_path: None,
        }
    }
}

impl AppConfig {
    pub fn load() -> Self {
        let mut config = Self::default();
        if let Some(path) = find_config_path() {
            match read_file_config(&path) {
                Ok(file) => {
                    apply_file(&mut config, file);
                    config.config_path = Some(path);
                }
                Err(err) => {
                    eprintln!("Could not read config file {}: {err}", path.display());
                }
            }
        }
        apply_env(&mut config);
        config
    }

    pub fn mongodb_configured(&self) -> bool {
        self.mongodb_uri
            .as_ref()
            .map(|uri| !uri.trim().is_empty())
            .unwrap_or(false)
    }
}

fn find_config_path() -> Option<PathBuf> {
    if let Ok(path) = env::var("LOL_ASSIST_CONFIG") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }

    let mut candidates = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd.join("config.toml"));
        candidates.push(cwd.join("src-tauri").join("config.toml"));
    }
    if let Some(dir) = dirs_config_dir() {
        candidates.push(dir.join("lol-assist").join("config.toml"));
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn dirs_config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }
}

fn read_file_config(path: &Path) -> Result<FileConfig> {
    let raw = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let parsed = toml::from_str(&raw).with_context(|| format!("parsing {}", path.display()))?;
    Ok(parsed)
}

fn apply_file(config: &mut AppConfig, file: FileConfig) {
    if let Some(player) = file.player {
        if let Some(riot_id) = nonempty(player.riot_id) {
            config.riot_id = riot_id;
        }
        if let Some(region) = nonempty(player.region) {
            config.region = region;
        }
        config.puuid = nonempty(player.puuid);
        config.rank_tier = nonempty(player.rank_tier);
        config.current_patch = nonempty(player.current_patch);
    }
    if let Some(mongo) = file.mongodb {
        if let Some(uri) = nonempty(mongo.uri) {
            config.mongodb_uri = Some(uri);
        }
        if let Some(database) = nonempty(mongo.database) {
            config.mongodb_database = database;
        }
        if let Some(name) = nonempty(mongo.matches_collection) {
            config.matches_collection = name;
        }
        if let Some(name) = nonempty(mongo.timelines_collection) {
            config.timelines_collection = name;
        }
        if let Some(name) = nonempty(mongo.player_matches_collection) {
            config.player_matches_collection = name;
        }
        if let Some(name) = nonempty(mongo.player_timelines_collection) {
            config.player_timelines_collection = name;
        }
    }
    if let Some(updates) = file.updates {
        config.update_token = nonempty(updates.github_token);
    }
}

fn apply_env(config: &mut AppConfig) {
    if let Ok(uri) = env::var("MONGODB_URI") {
        if !uri.trim().is_empty() {
            config.mongodb_uri = Some(uri);
        }
    }
    if let Ok(database) = env::var("MONGODB_DATABASE") {
        if !database.trim().is_empty() {
            config.mongodb_database = database;
        }
    }
    if let Ok(riot_id) = env::var("LOL_RIOT_ID") {
        if !riot_id.trim().is_empty() {
            config.riot_id = riot_id;
        }
    }
    if let Ok(region) = env::var("LOL_REGION") {
        if !region.trim().is_empty() {
            config.region = region;
        }
    }
    if let Ok(puuid) = env::var("LOL_PUUID") {
        if !puuid.trim().is_empty() {
            config.puuid = Some(puuid);
        }
    }
    if let Ok(rank) = env::var("LOL_RANK_TIER") {
        if !rank.trim().is_empty() {
            config.rank_tier = Some(rank);
        }
    }
    if let Ok(patch) = env::var("LOL_CURRENT_PATCH") {
        if !patch.trim().is_empty() {
            config.current_patch = Some(patch);
        }
    }
    if let Ok(token) = env::var("LOL_ASSIST_UPDATE_TOKEN") {
        if !token.trim().is_empty() {
            config.update_token = Some(token);
        }
    }
}

fn nonempty(value: Option<String>) -> Option<String> {
    value.and_then(|text| {
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })
}
