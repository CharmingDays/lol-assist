use lol_api::riot::{MatchQuery, Platform, RateLimitConfig, RiotApi, RiotClient};
use lol_api::Secret;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn wrapper(server: &MockServer) -> RiotApi {
    let client = RiotClient::with_bases(
        Secret::new("test-riot-key-not-real"),
        Platform::Na1,
        server.uri(),
        server.uri(),
        RateLimitConfig {
            per_second: 20,
            per_two_minutes: 100,
        },
    )
    .unwrap();
    RiotApi::from_client(client)
}

#[tokio::test]
async fn lookup_and_player_matches_use_the_wrapper() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(
            "/riot/account/v1/accounts/by-riot-id/FixturePlayer/NA1",
        ))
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
        .and(path("/lol/league/v4/entries/by-puuid/fixture-puuid-0001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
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

    let api = wrapper(&server);
    let lookup = api.lookup_riot_id("FixturePlayer#NA1").await.unwrap();
    assert_eq!(lookup.account.puuid, "fixture-puuid-0001");
    assert_eq!(lookup.summoner.summoner_level, 150);

    let bundle = api
        .player_matches(
            &lookup.account.puuid,
            &MatchQuery {
                start: 0,
                count: 1,
                queue: None,
                match_type: None,
            },
            true,
            true,
        )
        .await
        .unwrap();
    assert_eq!(bundle.match_ids, vec!["NA1_555000111"]);
    assert_eq!(bundle.matches[0]["metadata"]["matchId"], "NA1_555000111");
    assert_eq!(bundle.timelines[0]["metadata"]["matchId"], "NA1_555000111");
}
