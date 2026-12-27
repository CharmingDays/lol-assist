use lol_api::rank::{
    crawl_for_player, patch_from_game_version, LocalRank, MemoryRankStore, RankCrawlConfig,
    RankStore,
};
use lol_api::riot::{Platform, RateLimitConfig, RiotApi, RiotClient};
use lol_api::Secret;
use serde_json::json;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn api(server: &MockServer) -> RiotApi {
    api_with_limits(
        server,
        RateLimitConfig {
            per_second: 20,
            per_two_minutes: 100,
        },
    )
}

fn api_fast(server: &MockServer) -> RiotApi {
    api_with_limits(
        server,
        RateLimitConfig {
            per_second: 200,
            per_two_minutes: 1000,
        },
    )
}

fn api_with_limits(server: &MockServer, limits: RateLimitConfig) -> RiotApi {
    RiotApi::from_client(
        RiotClient::with_bases(
            Secret::new("test-riot-key-not-real"),
            Platform::Na1,
            server.uri(),
            server.uri(),
            limits,
        )
        .unwrap(),
    )
}

async fn mount_rank_fixtures(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/lol/league/v4/entries/by-puuid/local-puuid"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            "queueType": "RANKED_SOLO_5x5",
            "tier": "GOLD",
            "rank": "II",
            "leaguePoints": 40,
            "puuid": "local-puuid"
        }])))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/lol/league/v4/entries/RANKED_SOLO_5x5/GOLD/II"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "queueType": "RANKED_SOLO_5x5",
                "tier": "GOLD",
                "rank": "II",
                "leaguePoints": 80,
                "puuid": "peer-puuid",
                "summonerId": "peer-summoner"
            },
            {
                "queueType": "RANKED_SOLO_5x5",
                "tier": "GOLD",
                "rank": "II",
                "leaguePoints": 40,
                "puuid": "local-puuid",
                "summonerId": "local-summoner"
            }
        ])))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(
            r"^/lol/match/v5/matches/by-puuid/peer-puuid/ids",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!(["NA1_42"])))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/lol/match/v5/matches/NA1_42"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "metadata": { "matchId": "NA1_42" },
            "info": { "gameVersion": "15.24.123.1", "queueId": 420, "participants": [] }
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/lol/match/v5/matches/NA1_42/timeline"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "metadata": { "matchId": "NA1_42" },
            "info": { "frames": [] }
        })))
        .mount(server)
        .await;
}

#[tokio::test]
async fn crawls_same_rank_matches_and_stores_patch() {
    let server = MockServer::start().await;
    mount_rank_fixtures(&server).await;
    let store = MemoryRankStore::default();
    let report = crawl_for_player(
        &api(&server),
        &store,
        &RankCrawlConfig {
            max_players: 4,
            matches_per_player: 1,
            min_matches: 1,
            include_timelines: true,
            queue: "RANKED_SOLO_5x5".into(),
        },
        "local-puuid",
        "Local#NA1",
        Some(LocalRank {
            queue: "RANKED_SOLO_5x5".into(),
            tier: "GOLD".into(),
            division: "II".into(),
            league_points: 40,
        }),
    )
    .await
    .unwrap();

    assert_eq!(report.rank.label(), "GOLD II");
    assert_eq!(report.players_considered, 1);
    assert_eq!(report.matches_fetched, 1);
    assert_eq!(report.matches_reused, 0);
    assert_eq!(report.matches_collected, 1);
    assert!(report.enough);
    let stored = store.match_doc("NA1_42").await.unwrap().unwrap();
    assert_eq!(stored["gameVersion"], "15.24.123.1");
    assert_eq!(stored["patch"], "15.24");
    assert_eq!(
        patch_from_game_version(stored["gameVersion"].as_str().unwrap()).as_deref(),
        Some("15.24")
    );
    let meta = store.meta().unwrap();
    assert!(meta.get("currentPatch").is_some());
}

#[tokio::test]
async fn reuses_stored_matches_without_fetching_again() {
    let server = MockServer::start().await;
    mount_rank_fixtures(&server).await;
    let store = MemoryRankStore::default();
    let config = RankCrawlConfig {
        max_players: 4,
        matches_per_player: 1,
        min_matches: 1,
        include_timelines: true,
        queue: "RANKED_SOLO_5x5".into(),
    };
    let riot = api(&server);
    crawl_for_player(&riot, &store, &config, "local-puuid", "Local#NA1", None)
        .await
        .unwrap();
    let second = crawl_for_player(&riot, &store, &config, "local-puuid", "Local#NA1", None)
        .await
        .unwrap();
    assert_eq!(second.matches_fetched, 0);
    assert_eq!(second.matches_reused, 1);
    assert_eq!(second.timelines_reused, 1);
    assert_eq!(store.match_count(), 1);
}

#[tokio::test]
async fn collects_fifty_same_rank_matches() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/lol/league/v4/entries/by-puuid/local-puuid"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            "queueType": "RANKED_SOLO_5x5",
            "tier": "GOLD",
            "rank": "II",
            "leaguePoints": 40,
            "puuid": "local-puuid"
        }])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/lol/league/v4/entries/RANKED_SOLO_5x5/GOLD/II"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            "queueType": "RANKED_SOLO_5x5",
            "tier": "GOLD",
            "rank": "II",
            "leaguePoints": 80,
            "puuid": "peer-puuid",
            "summonerId": "peer-summoner"
        }])))
        .mount(&server)
        .await;
    let ids: Vec<String> = (1..=50).map(|n| format!("NA1_{n}")).collect();
    Mock::given(method("GET"))
        .and(path_regex(
            r"^/lol/match/v5/matches/by-puuid/peer-puuid/ids",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!(ids)))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/lol/match/v5/matches/NA1_[0-9]+$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "metadata": { "matchId": "NA1_1" },
            "info": { "gameVersion": "15.24.123.1", "queueId": 420, "participants": [] }
        })))
        .mount(&server)
        .await;

    let store = MemoryRankStore::default();
    let report = crawl_for_player(
        &api_fast(&server),
        &store,
        &RankCrawlConfig {
            max_players: 4,
            matches_per_player: 50,
            min_matches: 50,
            include_timelines: false,
            queue: "RANKED_SOLO_5x5".into(),
        },
        "local-puuid",
        "Local#NA1",
        None,
    )
    .await
    .unwrap();
    assert_eq!(report.matches_collected, 50);
    assert_eq!(report.shortfall, 0);
    assert!(report.enough);
    assert_eq!(store.match_count(), 50);
    let stored = store.match_doc("NA1_1").await.unwrap().unwrap();
    assert_eq!(stored["patch"], "15.24");
}

#[tokio::test]
async fn reports_shortfall_when_fewer_than_fifty_matches_exist() {
    let server = MockServer::start().await;
    mount_rank_fixtures(&server).await;
    let store = MemoryRankStore::default();
    let report = crawl_for_player(
        &api(&server),
        &store,
        &RankCrawlConfig {
            max_players: 4,
            matches_per_player: 1,
            min_matches: 50,
            include_timelines: true,
            queue: "RANKED_SOLO_5x5".into(),
        },
        "local-puuid",
        "Local#NA1",
        None,
    )
    .await
    .unwrap();
    assert_eq!(report.matches_collected, 1);
    assert_eq!(report.target_matches, 50);
    assert_eq!(report.shortfall, 49);
    assert!(!report.enough);
}

#[test]
fn local_rank_data_help_mentions_watch_and_hides_secrets() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_local-rank-data"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("local rank data"));
    assert!(stdout.contains("watch"));
    assert!(stdout.contains("lol_coaching"));
    assert!(stdout.contains("50"));
    assert!(!stdout.contains("RGAPI"));
}
