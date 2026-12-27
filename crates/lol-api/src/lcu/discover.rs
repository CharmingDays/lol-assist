use crate::availability::Availability;
use crate::error::{ApiError, Result};
use crate::lcu::lockfile::{
    candidate_lockfile_paths, explicit_lockfile_path, read_lockfile, LcuCredentials,
};
use crate::lcu::process::credentials_from_processes;
use std::path::Path;

/// Locate a running League client. Process command line is tried first, then lockfiles.
pub fn discover() -> Result<LcuCredentials> {
    if let Ok(creds) = credentials_from_processes() {
        return Ok(creds);
    }
    if let Ok(creds) = credentials_from_processes_install_lockfile() {
        return Ok(creds);
    }
    if let Some(path) = explicit_lockfile_path() {
        if path.is_file() {
            if let Ok(creds) = read_lockfile(&path) {
                return Ok(creds);
            }
        }
    }
    for path in candidate_lockfile_paths() {
        if path.is_file() {
            if let Ok(creds) = read_lockfile(&path) {
                return Ok(creds);
            }
        }
    }
    Err(ApiError::LcuUnavailable {
        detail:
            "League client is not running. Start League of Legends and sign in, then try again."
                .into(),
    })
}

fn credentials_from_processes_install_lockfile() -> Result<LcuCredentials> {
    let creds = credentials_from_processes()?;
    if let Some(dir) = creds.install_dir.as_ref() {
        let lockfile = dir.join("lockfile");
        if lockfile.is_file() {
            if let Ok(from_file) = read_lockfile(&lockfile) {
                return Ok(from_file);
            }
        }
    }
    Ok(creds)
}

pub fn discover_from_lockfile(path: &Path) -> Result<LcuCredentials> {
    read_lockfile(path)
}

pub fn availability_from_discover() -> Availability {
    match discover() {
        Ok(_) => Availability::Ready,
        Err(ApiError::LcuUnavailable { detail }) => {
            Availability::unavailable("client_not_running", detail)
        }
        Err(err) => Availability::unavailable("client_not_running", err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn missing_client_is_unavailable() {
        // This VM does not run the League client. Discovery must fail closed.
        let result = discover();
        assert!(result.is_err());
        let availability = availability_from_discover();
        assert!(!availability.is_ready());
    }

    #[test]
    fn reads_lockfile_from_disk_without_putting_contents_in_errors() {
        let dir = std::env::temp_dir().join("lol-api-lockfile-test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("lockfile");
        {
            let mut file = std::fs::File::create(&path).unwrap();
            writeln!(file, "LeagueClient:99:12345:fixture-token:https").unwrap();
        }
        let creds = discover_from_lockfile(&path).unwrap();
        assert_eq!(creds.port, 12345);
        let debug = format!("{creds:?}");
        assert!(!debug.contains("fixture-token"));
        let _ = std::fs::remove_file(&path);
    }
}
