//! Last signed-in League profile, stored on this machine.
//!
//! The League client supplies the current summoner while it is running. That
//! identity is written here so a later launch can still show the last known
//! profile when the client is not detected. Secrets such as the LCU password,
//! Riot API key, and MongoDB connection string are never written.

use crate::config::dirs_config_dir;
use crate::lcu::LocalPlayer;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const PROFILE_FILE: &str = "last-profile.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedProfile {
    pub riot_id: String,
    pub region: String,
    #[serde(default)]
    pub puuid: String,
    #[serde(default)]
    pub profile_icon_id: Option<i64>,
}

impl SavedProfile {
    fn is_usable(&self) -> bool {
        let riot_id = self.riot_id.trim();
        !riot_id.is_empty() && riot_id != "Unknown" && !self.region.trim().is_empty()
    }
}

pub fn profile_path() -> Option<PathBuf> {
    if let Ok(path) = env::var("LOL_ASSIST_PROFILE") {
        let path = PathBuf::from(path);
        if !path.as_os_str().is_empty() {
            return Some(path);
        }
    }
    dirs_config_dir().map(|dir| dir.join("lol-assist").join(PROFILE_FILE))
}

pub fn load() -> Option<SavedProfile> {
    let path = profile_path()?;
    load_from(&path)
}

pub fn remember(player: &LocalPlayer) {
    let Some(path) = profile_path() else {
        return;
    };
    let _ = save_to(&path, player);
}

pub fn load_from(path: &Path) -> Option<SavedProfile> {
    let raw = fs::read_to_string(path).ok()?;
    let profile: SavedProfile = serde_json::from_str(&raw).ok()?;
    profile.is_usable().then_some(profile)
}

pub fn save_to(path: &Path, player: &LocalPlayer) -> std::io::Result<()> {
    let profile = SavedProfile {
        riot_id: player.riot_id.trim().to_string(),
        region: player.region.trim().to_string(),
        puuid: player.puuid.trim().to_string(),
        profile_icon_id: player.profile_icon_id.filter(|id| *id > 0),
    };
    if !profile.is_usable() || profile.puuid.is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_vec_pretty(&profile).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, body)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
pub(crate) static PROFILE_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn player() -> LocalPlayer {
        LocalPlayer {
            riot_id: "grow everyday#NA1".into(),
            region: "North America".into(),
            puuid: "puuid-local".into(),
            profile_icon_id: Some(29),
        }
    }

    fn temp_profile_path() -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "lol-assist-profile-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir.join(PROFILE_FILE)
    }

    #[test]
    fn saved_profile_round_trips_identity_without_secrets() {
        let path = temp_profile_path();
        save_to(&path, &player()).unwrap();
        let loaded = load_from(&path).expect("saved profile");
        assert_eq!(loaded.riot_id, "grow everyday#NA1");
        assert_eq!(loaded.region, "North America");
        assert_eq!(loaded.puuid, "puuid-local");
        assert_eq!(loaded.profile_icon_id, Some(29));

        let raw = fs::read_to_string(&path).unwrap();
        let json: Value = serde_json::from_str(&raw).unwrap();
        let object = json.as_object().unwrap();
        assert_eq!(object.len(), 4);
        assert!(object.contains_key("riotId"));
        assert!(object.contains_key("region"));
        assert!(object.contains_key("puuid"));
        assert!(object.contains_key("profileIconId"));
        let lowered = raw.to_ascii_lowercase();
        assert!(!lowered.contains("password"));
        assert!(!lowered.contains("riot_api"));
        assert!(!lowered.contains("mongodb"));
        assert!(!lowered.contains("token"));
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(path.parent().unwrap());
    }

    #[test]
    fn later_sign_in_replaces_the_saved_profile() {
        let path = temp_profile_path();
        save_to(&path, &player()).unwrap();
        save_to(
            &path,
            &LocalPlayer {
                riot_id: "Kowaii#NA1".into(),
                region: "North America".into(),
                puuid: "puuid-kowaii".into(),
                profile_icon_id: Some(7),
            },
        )
        .unwrap();
        let loaded = load_from(&path).unwrap();
        assert_eq!(loaded.riot_id, "Kowaii#NA1");
        assert_eq!(loaded.puuid, "puuid-kowaii");
        assert_eq!(loaded.profile_icon_id, Some(7));
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(path.parent().unwrap());
    }

    #[test]
    fn missing_or_placeholder_profile_is_ignored() {
        let path = temp_profile_path();
        assert!(load_from(&path).is_none());
        fs::write(&path, "{not json").unwrap();
        assert!(load_from(&path).is_none());
        save_to(
            &path,
            &LocalPlayer {
                riot_id: "Unknown".into(),
                region: "North America".into(),
                puuid: "puuid-local".into(),
                profile_icon_id: None,
            },
        )
        .unwrap();
        assert!(load_from(&path).is_none());
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(path.parent().unwrap());
    }

    #[test]
    fn default_profile_path_stays_in_the_app_config_directory() {
        let _guard = PROFILE_ENV.lock().unwrap();
        let previous = env::var_os("LOL_ASSIST_PROFILE");
        unsafe {
            env::remove_var("LOL_ASSIST_PROFILE");
        }
        let path = profile_path().expect("config directory");
        assert!(path.ends_with(Path::new("lol-assist").join(PROFILE_FILE)));
        match previous {
            Some(value) => unsafe { env::set_var("LOL_ASSIST_PROFILE", value) },
            None => unsafe { env::remove_var("LOL_ASSIST_PROFILE") },
        }
    }
}
