use anyhow::{Context, Result};
use serde::Deserialize;
use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone)]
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

impl fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppConfig")
            .field("riot_id", &self.riot_id)
            .field("region", &self.region)
            .field("puuid", &self.puuid)
            .field("rank_tier", &self.rank_tier)
            .field("current_patch", &self.current_patch)
            .field(
                "mongodb_uri",
                &self.mongodb_uri.as_ref().map(|_| "[redacted]"),
            )
            .field("mongodb_database", &self.mongodb_database)
            .field("matches_collection", &self.matches_collection)
            .field("timelines_collection", &self.timelines_collection)
            .field("player_matches_collection", &self.player_matches_collection)
            .field(
                "player_timelines_collection",
                &self.player_timelines_collection,
            )
            .field(
                "update_token",
                &self.update_token.as_ref().map(|_| "[redacted]"),
            )
            .field("config_path", &self.config_path)
            .finish()
    }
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
            player_matches_collection: "local_player_matches".into(),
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
        apply_mongo_settings(&mut config);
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

pub fn dirs_config_dir() -> Option<PathBuf> {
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

fn apply_mongo_settings(config: &mut AppConfig) {
    let settings = lol_api::mongo_settings();
    if let Some(uri) = settings.uri {
        config.mongodb_uri = Some(uri);
    }
    if let Some(database) = settings.database {
        config.mongodb_database = database;
    }
}

fn apply_env(config: &mut AppConfig) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn loads_mongodb_uri_from_env_file_and_ignores_config_toml() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = temp_dir();
        let env_path = dir.join(".env");
        let config_path = dir.join("config.toml");
        fs::write(
            &env_path,
            "MONGODB_URI=mongodb://coach:secret-pass@127.0.0.1:27017\nMONGODB_DATABASE=lol_coaching\n",
        )
        .unwrap();
        fs::write(
            &config_path,
            "[mongodb]\nuri = \"mongodb://toml-user:toml-pass@127.0.0.1:27017\"\ndatabase = \"from_toml\"\nmatches_collection = \"custom_matches\"\n",
        )
        .unwrap();

        let previous = snapshot_env();
        unsafe {
            env::set_var("LOL_ASSIST_ENV", &env_path);
            env::set_var("LOL_ASSIST_CONFIG", &config_path);
            env::remove_var("MONGODB_URI");
            env::remove_var("MONGODB_DATABASE");
        }

        let config = AppConfig::load();
        restore_env(previous);
        let _ = fs::remove_dir_all(&dir);

        assert!(config.mongodb_configured());
        assert!(config
            .mongodb_uri
            .as_deref()
            .is_some_and(|uri| uri.contains("@127.0.0.1:27017") && !uri.contains("toml-user")));
        assert_eq!(config.mongodb_database, "lol_coaching");
        assert_eq!(config.matches_collection, "custom_matches");
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("secret-pass"));
        assert!(!rendered.contains("toml-pass"));
    }

    #[test]
    fn config_toml_uri_alone_does_not_configure_mongodb() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = temp_dir();
        let env_path = dir.join("missing.env");
        let config_path = dir.join("config.toml");
        fs::write(
            &config_path,
            "[mongodb]\nuri = \"mongodb://toml-user:toml-pass@127.0.0.1:27017\"\ndatabase = \"lol_coaching\"\n",
        )
        .unwrap();

        let previous = snapshot_env();
        unsafe {
            env::set_var("LOL_ASSIST_ENV", &env_path);
            env::set_var("LOL_ASSIST_CONFIG", &config_path);
            env::remove_var("MONGODB_URI");
            env::remove_var("MONGODB_DATABASE");
        }

        let config = AppConfig::load();
        restore_env(previous);
        let _ = fs::remove_dir_all(&dir);

        assert!(!config.mongodb_configured());
        assert_eq!(config.mongodb_database, "lol_coaching");
    }

    struct EnvSnapshot {
        assist_env: Option<std::ffi::OsString>,
        assist_config: Option<std::ffi::OsString>,
        uri: Option<std::ffi::OsString>,
        database: Option<std::ffi::OsString>,
    }

    fn snapshot_env() -> EnvSnapshot {
        EnvSnapshot {
            assist_env: env::var_os("LOL_ASSIST_ENV"),
            assist_config: env::var_os("LOL_ASSIST_CONFIG"),
            uri: env::var_os("MONGODB_URI"),
            database: env::var_os("MONGODB_DATABASE"),
        }
    }

    fn restore_env(previous: EnvSnapshot) {
        restore("LOL_ASSIST_ENV", previous.assist_env);
        restore("LOL_ASSIST_CONFIG", previous.assist_config);
        restore("MONGODB_URI", previous.uri);
        restore("MONGODB_DATABASE", previous.database);
    }

    fn restore(name: &str, previous: Option<std::ffi::OsString>) {
        unsafe {
            match previous {
                Some(value) => env::set_var(name, value),
                None => env::remove_var(name),
            }
        }
    }

    fn temp_dir() -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "lol-assist-config-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}
