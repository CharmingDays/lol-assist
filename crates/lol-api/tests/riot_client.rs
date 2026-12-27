use lol_api::riot::{ChallengerFetch, MatchQuery, Platform, RateLimitConfig, RiotClient};
use lol_api::Secret;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use wiremock::matchers::{header, method, path, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn test_client(server: &MockServer) -> RiotClient {
    RiotClient::with_bases(
        Secret::new("test-riot-key-not-real"),
        Platform::Na1,
        server.uri(),
        server.uri(),
        RateLimitConfig {
            per_second: 20,
            per_two_minutes: 100,
        },
    )
    .unwrap()
}

#[tokio::test]
async fn reads_account_summoner_match_and_timeline() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(
            "/riot/account/v1/accounts/by-riot-id/FixturePlayer/NA1",
        ))
        .and(header("X-Riot-Token", "test-riot-key-not-real"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("account.json")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/lol/summoner/v4/summoners/by-puuid/fixture-puuid-0001",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("summoner.json")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/lol/match/v5/matches/by-puuid/fixture-puuid-0001/ids",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("match_ids.json")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/lol/match/v5/matches/NA1_555000111"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("match_v5.json")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/lol/match/v5/matches/NA1_555000111/timeline"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("timeline_v5.json")))
        .mount(&server)
        .await;

    let client = test_client(&server);
    let account = client
        .account_by_riot_id("FixturePlayer", "NA1")
        .await
        .unwrap();
    assert_eq!(account.puuid, "fixture-puuid-0001");
    let summoner = client.summoner_by_puuid(&account.puuid).await.unwrap();
    assert_eq!(summoner.summoner_level, 150);
    let (matches, timelines) = client
        .matches_with_timelines(
            &account.puuid,
            &MatchQuery {
                start: 0,
                count: 1,
                queue: None,
                match_type: None,
            },
            true,
        )
        .await
        .unwrap();
    assert_eq!(matches[0]["metadata"]["matchId"], "NA1_555000111");
    assert_eq!(timelines[0]["metadata"]["matchId"], "NA1_555000111");
}

struct RetryThenOk {
    hits: Arc<AtomicUsize>,
    body: Value,
}

impl Respond for RetryThenOk {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        let n = self.hits.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            ResponseTemplate::new(429).insert_header("Retry-After", "1")
        } else {
            ResponseTemplate::new(200).set_body_json(self.body.clone())
        }
    }
}

#[tokio::test]
async fn honors_429_and_retry_after() {
    let server = MockServer::start().await;
    let hits = Arc::new(AtomicUsize::new(0));
    Mock::given(method("GET"))
        .and(path(
            "/riot/account/v1/accounts/by-puuid/fixture-puuid-0001",
        ))
        .respond_with(RetryThenOk {
            hits: hits.clone(),
            body: fixture("account.json"),
        })
        .mount(&server)
        .await;

    let client = test_client(&server);
    let account = client.account_by_puuid("fixture-puuid-0001").await.unwrap();
    assert_eq!(account.game_name, "FixturePlayer");
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn loads_challenger_player_matches() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(
            "/lol/league/v4/challengerleagues/by-queue/RANKED_SOLO_5x5",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("challenger_league.json")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(
            r"^/lol/match/v5/matches/by-puuid/challenger-puuid-0001/ids",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("match_ids.json")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/lol/match/v5/matches/NA1_555000111"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("match_v5.json")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/lol/match/v5/matches/NA1_555000111/timeline"))
        .respond_with(ResponseTemplate::new(200).set_body_json(fixture("timeline_v5.json")))
        .mount(&server)
        .await;

    let client = test_client(&server);
    let dataset = client
        .challenger_player_matches(&ChallengerFetch {
            max_players: 1,
            matches_per_player: 1,
            include_timelines: true,
            ..ChallengerFetch::default()
        })
        .await
        .unwrap();
    assert_eq!(dataset.platform_id, "NA1");
    assert_eq!(dataset.players.len(), 1);
    assert_eq!(dataset.players[0].puuid, "challenger-puuid-0001");
    assert_eq!(dataset.players[0].matches.len(), 1);
    assert_eq!(dataset.players[0].timelines.len(), 1);
}

#[test]
fn missing_key_error_does_not_include_secrets() {
    let err = lol_api::ApiError::RiotKeyMissing;
    let text = format!("{err:?} {err}");
    assert!(!text.contains("RGAPI"));
    assert!(!text.to_lowercase().contains("password"));
    assert!(RiotClient::new(Secret::new(""), Platform::Na1).is_err());
}
