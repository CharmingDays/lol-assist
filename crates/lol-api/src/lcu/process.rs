use crate::error::{ApiError, Result};
use crate::lcu::lockfile::{DiscoverySource, LcuCredentials};
use crate::secret::Secret;
use std::path::PathBuf;
use sysinfo::{ProcessesToUpdate, System};

const UX_NAMES: &[&str] = &["LeagueClientUx.exe", "LeagueClientUx", "leagueclientux"];

pub fn credentials_from_processes() -> Result<LcuCredentials> {
    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::All, true);
    for process in system.processes().values() {
        let name = process.name().to_string_lossy();
        if !UX_NAMES
            .iter()
            .any(|candidate| name.eq_ignore_ascii_case(candidate))
        {
            continue;
        }
        let cmd: Vec<String> = process
            .cmd()
            .iter()
            .map(|part| part.to_string_lossy().into_owned())
            .collect();
        if let Ok(creds) = parse_command_line(&cmd) {
            return Ok(creds);
        }
        let joined = cmd.join(" ");
        if let Ok(creds) = parse_command_line_text(&joined) {
            return Ok(creds);
        }
    }
    Err(ApiError::LcuUnavailable {
        detail: "League client process was not found".into(),
    })
}

pub fn parse_command_line(args: &[String]) -> Result<LcuCredentials> {
    parse_command_line_text(&args.join(" "))
}

pub fn parse_command_line_text(command_line: &str) -> Result<LcuCredentials> {
    let port = capture_flag(command_line, "--app-port=")
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| ApiError::message("League client command line is missing the app port"))?;
    let token = capture_flag(command_line, "--remoting-auth-token=").ok_or_else(|| {
        ApiError::message("League client command line is missing the remoting token")
    })?;
    if token.is_empty() {
        return Err(ApiError::message(
            "League client command line is missing the remoting token",
        ));
    }
    let install_dir = capture_flag(command_line, "--install-directory=").map(PathBuf::from);
    Ok(LcuCredentials {
        port,
        password: Secret::new(token),
        protocol: "https".into(),
        pid: None,
        install_dir,
        source: DiscoverySource::ProcessCommandLine,
    })
}

fn capture_flag(command_line: &str, flag: &str) -> Option<String> {
    let start = command_line.find(flag)? + flag.len();
    let rest = &command_line[start..];
    let value = if let Some(stripped) = rest.strip_prefix('"') {
        stripped.split('"').next().unwrap_or("").to_string()
    } else {
        rest.split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches('"')
            .to_string()
    };
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ux_command_line_and_redacts_token() {
        let line = r#""C:\Riot Games\League of Legends\LeagueClientUx.exe" --app-port=54321 --remoting-auth-token=fixture-token --install-directory="C:\Riot Games\League of Legends""#;
        let creds = parse_command_line_text(line).unwrap();
        assert_eq!(creds.port, 54321);
        assert_eq!(creds.password.expose(), "fixture-token");
        assert_eq!(
            creds.install_dir.as_deref(),
            Some(std::path::Path::new(r"C:\Riot Games\League of Legends"))
        );
        let debug = format!("{creds:?}");
        assert!(!debug.contains("fixture-token"));
        assert!(!line.is_empty());
    }

    #[test]
    fn missing_token_error_does_not_echo_command_line() {
        let line = "LeagueClientUx.exe --app-port=54321 --install-directory=C:\\LoL";
        let err = parse_command_line_text(line).unwrap_err();
        let text = err.to_string();
        assert!(!text.contains(line));
        assert!(!text.contains("54321 --install"));
    }
}
