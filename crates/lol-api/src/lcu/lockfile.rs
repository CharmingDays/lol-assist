use crate::error::{ApiError, Result};
use crate::secret::Secret;
use std::fs;
use std::path::{Path, PathBuf};

/// Connection details parsed from a League client lockfile or process command line.
/// The password is stored as a [`Secret`] and is never included in Debug output.
#[derive(Clone)]
pub struct LcuCredentials {
    pub port: u16,
    pub password: Secret,
    pub protocol: String,
    pub pid: Option<u32>,
    pub install_dir: Option<PathBuf>,
    pub source: DiscoverySource,
}

impl std::fmt::Debug for LcuCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LcuCredentials")
            .field("port", &self.port)
            .field("password", &self.password)
            .field("protocol", &self.protocol)
            .field("pid", &self.pid)
            .field("install_dir", &self.install_dir)
            .field("source", &self.source)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoverySource {
    ProcessCommandLine,
    Lockfile,
}

/// Parse lockfile text of the form `name:pid:port:password:protocol`.
/// The raw text is never included in the returned error.
pub fn parse_lockfile(contents: &str) -> Result<LcuCredentials> {
    let line = contents.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        return Err(ApiError::message("League client lockfile is empty"));
    }
    let parts: Vec<&str> = line.split(':').collect();
    if parts.len() < 5 {
        return Err(ApiError::message(
            "League client lockfile is present but could not be parsed",
        ));
    }
    let pid = parts[1].parse::<u32>().ok();
    let port = parts[2]
        .parse::<u16>()
        .map_err(|_| ApiError::message("League client lockfile has an invalid port"))?;
    let protocol = parts[parts.len() - 1].trim().to_ascii_lowercase();
    let password = parts[3..parts.len() - 1].join(":");
    if password.is_empty() {
        return Err(ApiError::message(
            "League client lockfile is present but could not be parsed",
        ));
    }
    if protocol != "https" && protocol != "http" {
        return Err(ApiError::message(
            "League client lockfile has an unsupported protocol",
        ));
    }
    Ok(LcuCredentials {
        port,
        password: Secret::new(password),
        protocol,
        pid,
        install_dir: None,
        source: DiscoverySource::Lockfile,
    })
}

pub fn read_lockfile(path: &Path) -> Result<LcuCredentials> {
    let contents = fs::read_to_string(path)
        .map_err(|_| ApiError::message("League client lockfile could not be read"))?;
    let mut creds = parse_lockfile(&contents)?;
    creds.install_dir = path.parent().map(Path::to_path_buf);
    Ok(creds)
}

pub fn candidate_lockfile_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if cfg!(windows) {
        paths.push(PathBuf::from(r"C:\Riot Games\League of Legends\lockfile"));
        paths.push(PathBuf::from(r"D:\Riot Games\League of Legends\lockfile"));
        if let Some(installs) = riot_client_install_dirs() {
            for dir in installs {
                paths.push(dir.join("lockfile"));
            }
        }
    } else if cfg!(target_os = "macos") {
        paths.push(PathBuf::from(
            "/Applications/League of Legends.app/Contents/LoL/lockfile",
        ));
    }
    for key in ["LOL_LEAGUE_DIR", "LOL_INSTALL_DIR"] {
        if let Ok(extra) = std::env::var(key) {
            let extra = extra.trim();
            if !extra.is_empty() {
                paths.insert(0, PathBuf::from(extra).join("lockfile"));
            }
        }
    }
    paths
}

pub fn explicit_lockfile_path() -> Option<PathBuf> {
    std::env::var("LOL_ASSIST_LCU_LOCKFILE")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn riot_client_install_dirs() -> Option<Vec<PathBuf>> {
    let path = if cfg!(windows) {
        PathBuf::from(r"C:\ProgramData\Riot Games\RiotClientInstalls.json")
    } else {
        return None;
    };
    let raw = fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let mut dirs = Vec::new();
    if let Some(map) = value.get("associated_client").and_then(|v| v.as_object()) {
        for key in map.keys() {
            let lower = key.to_ascii_lowercase();
            if lower.contains("league of legends") {
                dirs.push(PathBuf::from(key));
            }
        }
    }
    Some(dirs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_lockfile_without_echoing_it() {
        let creds = parse_lockfile("LeagueClient:4242:54321:fixture-token:https\n").unwrap();
        assert_eq!(creds.port, 54321);
        assert_eq!(creds.pid, Some(4242));
        assert_eq!(creds.protocol, "https");
        assert_eq!(creds.password.expose(), "fixture-token");
        let debug = format!("{creds:?}");
        assert!(!debug.contains("fixture-token"));
        assert!(!debug.contains("LeagueClient:4242"));
    }

    #[test]
    fn rejects_unreadable_lockfile_without_leaking_contents() {
        let err = parse_lockfile("not-a-lockfile-with-secret-password").unwrap_err();
        let text = err.to_string();
        assert!(!text.contains("secret-password"));
        assert!(!text.contains("not-a-lockfile"));
    }
}
