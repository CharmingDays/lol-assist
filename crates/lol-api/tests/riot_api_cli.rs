use std::process::Command;

fn riot_api() -> Command {
    Command::new(env!("CARGO_BIN_EXE_riot-api"))
}

#[test]
fn help_lists_agent_commands_and_never_asks_for_the_key() {
    let output = riot_api().arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("lookup --riot-id"));
    assert!(stdout.contains("player-matches"));
    assert!(stdout.contains("challenger-sample"));
    assert!(stdout.contains("RIOT_API"));
    assert!(!stdout.to_lowercase().contains("rgapi-"));
}

#[test]
fn status_reports_whether_a_key_is_configured_without_printing_it() {
    let output = riot_api().arg("status").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("\"ok\": true"));
    assert!(stdout.contains("keyConfigured"));
    assert!(!stdout.contains("RGAPI"));
    assert!(!stderr.contains("RGAPI"));
    if let Ok(key) = std::env::var("RIOT_API") {
        if !key.trim().is_empty() {
            assert!(!stdout.contains(key.trim()));
        }
    }
}

#[test]
fn missing_key_fails_without_printing_secrets() {
    if std::env::var("RIOT_API")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .is_some()
        || std::env::var("RIOT_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .is_some()
    {
        return;
    }
    let output = riot_api()
        .args(["lookup", "--riot-id", "Kowaii#NA1"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stderr.contains("Riot API key is not configured"));
    assert!(!stdout.contains("RGAPI"));
    assert!(!stderr.contains("RGAPI"));
}
