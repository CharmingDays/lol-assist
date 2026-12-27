//! Load local settings from a `.env` file.
//!
//! MongoDB credentials and the Riot Games API key are never logged. A process
//! environment variable still overrides the file. `config.toml` is not a source
//! for `MONGODB_URI` or `RIOT_API`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct MongoSettings {
    pub uri: Option<String>,
    pub database: Option<String>,
}

impl std::fmt::Debug for MongoSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MongoSettings")
            .field("uri", &self.uri.as_ref().map(|_| "[redacted]"))
            .field("database", &self.database)
            .finish()
    }
}

/// Mongo settings for the desktop app and the local tools.
///
/// Precedence: process environment, then `.env`. The URI is never read from
/// `config.toml`.
pub fn mongo_settings() -> MongoSettings {
    MongoSettings {
        uri: local_env_value("MONGODB_URI"),
        database: local_env_value("MONGODB_DATABASE"),
    }
}

/// Read a setting from the process environment, then the same `.env` locations
/// used for MongoDB. Empty values are ignored. The value is never logged.
pub fn local_env_value(name: &str) -> Option<String> {
    nonempty_env(name).or_else(|| read_key_from_env_files(name))
}

/// Riot Games API key from `RIOT_API`, or `RIOT_API_KEY` when `RIOT_API` is empty.
pub fn riot_api_key() -> Option<String> {
    local_env_value("RIOT_API").or_else(|| local_env_value("RIOT_API_KEY"))
}

/// Places searched for `.env`, in order.
///
/// 1. `LOL_ASSIST_ENV`, when that variable points at a file
/// 2. `.env` beside the running executable
/// 3. the app config directory: `%APPDATA%\lol-assist\.env` on Windows, or
///    `$XDG_CONFIG_HOME/lol-assist/.env` / `~/.config/lol-assist/.env`
/// 4. `.env` in the current working directory
/// 5. `.env` in the parent of the current working directory
pub fn env_file_candidates() -> Vec<PathBuf> {
    if let Some(path) = nonempty_env("LOL_ASSIST_ENV") {
        return vec![PathBuf::from(path)];
    }

    let mut paths = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join(".env"));
        }
    }
    if let Some(dir) = config_dir() {
        paths.push(dir.join("lol-assist").join(".env"));
    }
    if let Ok(cwd) = env::current_dir() {
        paths.push(cwd.join(".env"));
        if let Some(parent) = cwd.parent() {
            paths.push(parent.join(".env"));
        }
    }
    paths
}

pub fn parse_env_file(raw: &str) -> MongoSettings {
    let mut settings = MongoSettings::default();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let Some(value) = unquote(value.trim()) else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        match key {
            "MONGODB_URI" if settings.uri.is_none() => settings.uri = Some(value),
            "MONGODB_DATABASE" if settings.database.is_none() => settings.database = Some(value),
            _ => {}
        }
    }
    settings
}

pub fn redact_mongo_uri(_uri: &str) -> String {
    "mongodb://[redacted]".into()
}

pub fn redact_mongo_text(message: &str, uri: &str) -> String {
    let mut redacted = message.to_string();
    if !uri.is_empty() {
        redacted = redacted.replace(uri, "mongodb://[redacted]");
    }
    if let Some(password) = mongo_password(uri) {
        if !password.is_empty() {
            redacted = redacted.replace(&password, "[redacted]");
        }
    }
    redacted
}

fn read_key_from_env_files(name: &str) -> Option<String> {
    for path in env_file_candidates() {
        let Some(raw) = read_env_file(&path) else {
            continue;
        };
        if let Some(value) = parse_env_key(&raw, name) {
            return Some(value);
        }
    }
    None
}

fn read_env_file(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn parse_env_key(raw: &str, name: &str) -> Option<String> {
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != name {
            continue;
        }
        let Some(value) = unquote(value.trim()) else {
            continue;
        };
        if !value.is_empty() {
            return Some(value);
        }
    }
    None
}

fn nonempty_env(name: &str) -> Option<String> {
    env::var(name).ok().and_then(|value| {
        let trimmed = value.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    })
}

fn unquote(value: &str) -> Option<String> {
    let value = value.trim();
    if value.len() >= 2 {
        let bytes = value.as_bytes();
        if (bytes[0] == b'"' && bytes[value.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[value.len() - 1] == b'\'')
        {
            return Some(value[1..value.len() - 1].to_string());
        }
    }
    if value.starts_with('"') || value.starts_with('\'') {
        return None;
    }
    Some(value.to_string())
}

fn mongo_password(uri: &str) -> Option<String> {
    let scheme_end = uri.find("://")?;
    let rest = &uri[scheme_end + 3..];
    let at = rest.find('@')?;
    let creds = &rest[..at];
    let colon = creds.find(':')?;
    Some(creds[colon + 1..].to_string())
}

fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env::var_os("APPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn parses_mongo_keys_and_ignores_comments() {
        let parsed = parse_env_file(
            "# local\nMONGODB_URI=\"mongodb://coach:secret-pass@127.0.0.1:27017\"\nMONGODB_DATABASE=lol_coaching\n",
        );
        assert!(parsed
            .uri
            .as_deref()
            .is_some_and(|uri| uri.contains("secret-pass")));
        assert_eq!(parsed.database.as_deref(), Some("lol_coaching"));
        let rendered = format!("{parsed:?}");
        assert!(!rendered.contains("secret-pass"));
    }

    #[test]
    fn loads_mongodb_settings_from_env_file() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile_dir();
        let path = dir.join(".env");
        fs::write(
            &path,
            "MONGODB_URI=mongodb://coach:secret-pass@127.0.0.1:27017\nMONGODB_DATABASE=lol_coaching\n",
        )
        .unwrap();

        let previous_env = env::var_os("LOL_ASSIST_ENV");
        let previous_uri = env::var_os("MONGODB_URI");
        let previous_db = env::var_os("MONGODB_DATABASE");
        unsafe {
            env::set_var("LOL_ASSIST_ENV", &path);
            env::remove_var("MONGODB_URI");
            env::remove_var("MONGODB_DATABASE");
        }

        let settings = mongo_settings();
        restore("LOL_ASSIST_ENV", previous_env);
        restore("MONGODB_URI", previous_uri);
        restore("MONGODB_DATABASE", previous_db);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);

        assert!(settings
            .uri
            .as_deref()
            .is_some_and(|uri| uri.contains("@127.0.0.1:27017")));
        assert_eq!(settings.database.as_deref(), Some("lol_coaching"));
        let rendered = format!("{settings:?}");
        assert!(!rendered.contains("secret-pass"));
    }

    #[test]
    fn loads_riot_api_key_from_env_file_without_logging_it() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile_dir();
        let path = dir.join(".env");
        fs::write(&path, "RIOT_API=rgapi-fixture-secret-key\n").unwrap();

        let previous_env = env::var_os("LOL_ASSIST_ENV");
        let previous_riot = env::var_os("RIOT_API");
        let previous_fallback = env::var_os("RIOT_API_KEY");
        unsafe {
            env::set_var("LOL_ASSIST_ENV", &path);
            env::remove_var("RIOT_API");
            env::remove_var("RIOT_API_KEY");
        }

        let key = riot_api_key();
        restore("LOL_ASSIST_ENV", previous_env);
        restore("RIOT_API", previous_riot);
        restore("RIOT_API_KEY", previous_fallback);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);

        assert_eq!(key.as_deref(), Some("rgapi-fixture-secret-key"));
    }

    #[test]
    fn process_environment_overrides_env_file() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile_dir();
        let path = dir.join(".env");
        fs::write(
            &path,
            "MONGODB_URI=mongodb://file-user:file-pass@127.0.0.1:27017\nMONGODB_DATABASE=from_file\n",
        )
        .unwrap();

        let previous_env = env::var_os("LOL_ASSIST_ENV");
        let previous_uri = env::var_os("MONGODB_URI");
        let previous_db = env::var_os("MONGODB_DATABASE");
        unsafe {
            env::set_var("LOL_ASSIST_ENV", &path);
            env::set_var("MONGODB_URI", "mongodb://env-user:env-pass@127.0.0.1:27017");
            env::set_var("MONGODB_DATABASE", "from_process");
        }

        let settings = mongo_settings();
        restore("LOL_ASSIST_ENV", previous_env);
        restore("MONGODB_URI", previous_uri);
        restore("MONGODB_DATABASE", previous_db);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);

        assert!(settings
            .uri
            .as_deref()
            .is_some_and(|uri| uri.contains("env-user") && !uri.contains("file-user")));
        assert_eq!(settings.database.as_deref(), Some("from_process"));
    }

    #[test]
    fn candidates_include_executable_dir_and_app_config_dir() {
        let _guard = ENV_LOCK.lock().unwrap();
        let previous_env = env::var_os("LOL_ASSIST_ENV");
        unsafe {
            env::remove_var("LOL_ASSIST_ENV");
        }
        let candidates = env_file_candidates();
        restore("LOL_ASSIST_ENV", previous_env);

        let exe_env = env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|dir| dir.join(".env")));
        assert!(exe_env.is_some_and(|path| candidates.contains(&path)));
        assert!(candidates.iter().any(|path| {
            path.file_name().is_some_and(|name| name == ".env")
                && path
                    .parent()
                    .and_then(|dir| dir.file_name())
                    .is_some_and(|name| name == "lol-assist")
        }));
    }

    #[test]
    fn redacts_connection_string_and_password() {
        let uri = "mongodb://coach:secret-pass@127.0.0.1:27017";
        let redacted = redact_mongo_text(&format!("failed for {uri}"), uri);
        assert!(!redacted.contains("secret-pass"));
        assert!(!redacted.contains(uri));
        assert!(redacted.contains("mongodb://[redacted]"));
        assert_eq!(redact_mongo_uri(uri), "mongodb://[redacted]");
    }

    fn tempfile_dir() -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "lol-assist-env-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn restore(name: &str, previous: Option<std::ffi::OsString>) {
        unsafe {
            match previous {
                Some(value) => env::set_var(name, value),
                None => env::remove_var(name),
            }
        }
    }
}
