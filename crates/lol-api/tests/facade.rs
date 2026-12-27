use lol_api::LolApi;

#[tokio::test]
async fn local_player_is_unavailable_without_client_or_key() {
    let api = LolApi::with_riot(None);
    let status = api.status().await;
    assert!(!status.lcu.is_ready());
    assert!(!status.riot.is_ready());
    let result = api.load_local_player(Some("Kowaii#NA1"), 5, false).await;
    assert_eq!(result.source, "unavailable");
    assert!(result.snapshot.is_none());
    let rendered = serde_json::to_string(&result).unwrap();
    assert!(!rendered.contains("RGAPI"));
}
