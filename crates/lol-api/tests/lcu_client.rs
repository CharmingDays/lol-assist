use async_trait::async_trait;
use lol_api::error::{ApiError, Result};
use lol_api::lcu::{LcuClient, LcuTransport};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct FixtureTransport {
    routes: HashMap<String, Value>,
}

impl FixtureTransport {
    fn load() -> Self {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut routes = HashMap::new();
        routes.insert(
            "/lol-summoner/v1/current-summoner".into(),
            read_json(&dir, "current_summoner.json"),
        );
        routes.insert(
            "/riotclient/region-locale".into(),
            read_json(&dir, "region_locale.json"),
        );
        routes.insert(
            "/lol-match-history/v1/products/lol/current-summoner/matches?begIndex=0&endIndex=1"
                .into(),
            read_json(&dir, "match_history.json"),
        );
        routes.insert(
            "/lol-match-history/v1/products/lol/fixture-puuid-0001/matches?begIndex=0&endIndex=1"
                .into(),
            read_json(&dir, "match_history.json"),
        );
        routes.insert(
            "/lol-match-history/v1/games/555000111".into(),
            read_json(&dir, "game.json"),
        );
        routes.insert(
            "/lol-match-history/v1/game-timelines/555000111".into(),
            read_json(&dir, "timeline.json"),
        );
        routes.insert(
            "/lol-game-data/assets/v1/champion-summary.json".into(),
            read_json(&dir, "champion_summary.json"),
        );
        Self { routes }
    }
}

fn read_json(dir: &Path, name: &str) -> Value {
    let raw = fs::read_to_string(dir.join(name)).unwrap();
    serde_json::from_str(&raw).unwrap()
}

#[async_trait]
impl LcuTransport for FixtureTransport {
    async fn get_json(&self, path: &str) -> Result<Value> {
        self.routes
            .get(path)
            .cloned()
            .ok_or_else(|| ApiError::Http {
                status: 404,
                detail: format!("missing fixture for {path}"),
            })
    }
}

#[tokio::test]
async fn reads_local_player_identity_history_details_and_timeline() {
    let client = LcuClient::from_transport(Arc::new(FixtureTransport::load()));
    let snapshot = client.local_player_snapshot(1, true).await.unwrap();
    assert_eq!(snapshot.identity.riot_id, "FixturePlayer#NA1");
    assert_eq!(snapshot.identity.puuid, "fixture-puuid-0001");
    assert_eq!(snapshot.identity.region, "NA");
    assert_eq!(snapshot.matches.len(), 1);
    assert_eq!(snapshot.matches[0].champion_name.as_deref(), Some("Ahri"));
    assert_eq!(snapshot.matches[0].match_id, "NA1_555000111");
    assert!(snapshot.matches[0].win);
    assert_eq!(snapshot.details.len(), 1);
    assert_eq!(snapshot.details[0].game.game_id, 555000111);
    let timeline = snapshot.details[0].timeline.as_ref().unwrap();
    assert_eq!(timeline.frames.len(), 2);
}

#[tokio::test]
async fn probe_without_league_client_is_unavailable() {
    let availability = LcuClient::probe().await;
    assert!(!availability.is_ready());
    match availability {
        lol_api::Availability::Unavailable(unavailable) => {
            assert_eq!(unavailable.reason, "client_not_running");
            assert!(unavailable.detail.to_lowercase().contains("league client"));
            assert!(!unavailable.detail.contains("fixture-token"));
        }
        lol_api::Availability::Ready => panic!("League client should not be running on this VM"),
    }
}
