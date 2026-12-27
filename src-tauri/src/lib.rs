pub mod api;
mod champions;
mod coach;
mod compare;
pub mod config;
#[cfg(test)]
mod example;
mod format;
mod lcu;
mod minimap;
mod models;
pub mod mongo;
mod organize;
mod patch;
pub mod store;

use base64::Engine;
use champions::champion_id;
use config::AppConfig;
use lcu::{
    asset_retrying, discover_client, phase_is_in_game, phase_is_post_game, phase_retrying,
    player_retrying, snapshot_retrying, LcuClient,
};
use models::{
    ChartPoint, CsChart, Dashboard, DataStatus, GameRecord, GoldLeadChart, LastGameReview,
    PlayerIdentity, TrendsView, VersusView,
};
use std::sync::Mutex;
use tauri::State;

pub struct AppState {
    config: AppConfig,
    cache: Mutex<Option<SessionCache>>,
}

struct SessionCache {
    dashboard: Dashboard,
    player_games: Vec<GameRecord>,
    challenger_games: Vec<GameRecord>,
    lcu: Option<LcuClient>,
}

#[tauri::command]
async fn load_dashboard(state: State<'_, AppState>) -> Result<Dashboard, String> {
    let session = build_session(&state.config).await;
    let dashboard = session.dashboard.clone();
    *state.cache.lock().map_err(|err| err.to_string())? = Some(session);
    Ok(dashboard)
}

#[tauri::command]
async fn load_trends(range: u32, state: State<'_, AppState>) -> Result<TrendsView, String> {
    let cache = state.cache.lock().map_err(|err| err.to_string())?;
    let Some(session) = cache.as_ref() else {
        return Ok(empty_trends(range));
    };
    if session.player_games.is_empty() {
        return Ok(empty_trends(range));
    }
    Ok(coach::trends_view(
        &session.player_games,
        &session.challenger_games,
        range,
    ))
}

#[tauri::command]
async fn load_versus(
    champion: String,
    role: String,
    sample: String,
    state: State<'_, AppState>,
) -> Result<VersusView, String> {
    let cache = state.cache.lock().map_err(|err| err.to_string())?;
    let Some(session) = cache.as_ref() else {
        return Ok(empty_versus(&champion, &role, &sample));
    };
    if session.player_games.is_empty() {
        return Ok(empty_versus(&champion, &role, &sample));
    }
    Ok(coach::versus_view(
        &session.player_games,
        &session.challenger_games,
        &champion,
        &role,
        &sample,
    ))
}

#[tauri::command]
fn update_auth_token(state: State<'_, AppState>) -> Option<String> {
    state.config.update_token.clone()
}

#[tauri::command]
async fn client_phase(state: State<'_, AppState>) -> Result<String, String> {
    let client = {
        let cache = state.cache.lock().map_err(|err| err.to_string())?;
        cache.as_ref().and_then(|session| session.lcu.clone())
    };
    match phase_retrying(client).await {
        Ok(Some((fresh, phase))) => {
            if let Ok(mut cache) = state.cache.lock() {
                if let Some(session) = cache.as_mut() {
                    session.lcu = Some(fresh);
                }
            }
            Ok(phase)
        }
        Ok(None) => Ok("ClientNotRunning".into()),
        Err(err) => Err(err.to_string()),
    }
}

#[tauri::command]
async fn asset_data_url(
    kind: String,
    key: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let client = {
        let cache = state.cache.lock().map_err(|err| err.to_string())?;
        cache.as_ref().and_then(|session| session.lcu.clone())
    }
    .ok_or_else(|| "League client is not connected".to_string())?;

    let paths = asset_paths(&kind, &key);
    let mut client = client;
    for path in paths {
        if let Ok((fresh, bytes)) = asset_retrying(client.clone(), &path).await {
            client = fresh.clone();
            if let Ok(mut cache) = state.cache.lock() {
                if let Some(session) = cache.as_mut() {
                    session.lcu = Some(fresh);
                }
            }
            if bytes.is_empty() {
                continue;
            }
            let mime = if path.ends_with(".jpg") || path.ends_with(".jpeg") {
                "image/jpeg"
            } else {
                "image/png"
            };
            let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
            return Ok(format!("data:{mime};base64,{encoded}"));
        }
    }
    Err("League client asset was not found".into())
}

async fn build_session(config: &AppConfig) -> SessionCache {
    let config_path = config
        .config_path
        .as_ref()
        .map(|path| path.display().to_string());

    let Some(credentials) = discover_client() else {
        return SessionCache {
            dashboard: unavailable_dashboard(
                config,
                "League client not running",
                "lcu-unavailable",
                "League client is not running. Open League of Legends on this PC and sign in. LoL Assist reads your finished games from the local client.",
                config_path,
                false,
                false,
                0,
                0,
            ),
            player_games: Vec::new(),
            challenger_games: Vec::new(),
            lcu: None,
        };
    };

    let client = match LcuClient::connect(credentials) {
        Ok(client) => client,
        Err(err) => {
            return SessionCache {
                dashboard: unavailable_dashboard(
                    config,
                    "League client unavailable",
                    "lcu-unavailable",
                    &format!("League client was found but could not be opened ({err})."),
                    config_path,
                    false,
                    false,
                    0,
                    0,
                ),
                player_games: Vec::new(),
                challenger_games: Vec::new(),
                lcu: None,
            };
        }
    };

    let (client, snapshot) = match snapshot_retrying(client).await {
        Ok(loaded) => loaded,
        Err(err) => {
            let mut dashboard = unavailable_dashboard(
                config,
                "League client unavailable",
                "lcu-unavailable",
                &format!(
                    "League client is running, but your games could not be read ({err}). Sign in to the client and try again."
                ),
                config_path,
                true,
                false,
                0,
                0,
            );
            let mut lcu = None;
            if let Some(credentials) = discover_client() {
                if let Ok(fresh) = LcuClient::connect(credentials) {
                    if let Ok((fresh, player)) = player_retrying(fresh.clone()).await {
                        dashboard = dashboard.with_player(PlayerIdentity {
                            riot_id: player.riot_id,
                            region: player.region,
                        });
                        lcu = Some(fresh);
                    } else if let Some(region) = fresh.known_region().await {
                        dashboard = dashboard.with_player(fallback_player(Some(region)));
                        lcu = Some(fresh);
                    }
                }
            }
            return SessionCache {
                dashboard,
                player_games: Vec::new(),
                challenger_games: Vec::new(),
                lcu,
            };
        }
    };

    let (challenger_games, mongodb_connected, mongo_detail) = load_challenger(config).await;
    let player = PlayerIdentity {
        riot_id: snapshot.player.riot_id.clone(),
        region: snapshot.player.region.clone(),
    };

    if snapshot.games.is_empty() {
        let mut detail = format!(
            "Signed in as {}. The League client has no finished games to review yet.",
            snapshot.player.riot_id
        );
        if phase_is_in_game(&snapshot.phase) {
            detail = format!(
                "Signed in as {}. A game is in progress. Coaching stays on finished games only.",
                snapshot.player.riot_id
            );
        }
        if let Some(mongo_detail) = mongo_detail {
            detail.push(' ');
            detail.push_str(&mongo_detail);
        }
        return SessionCache {
            dashboard: unavailable_dashboard(
                config,
                "Local player",
                "lcu-empty",
                &detail,
                config_path,
                true,
                mongodb_connected,
                challenger_games.len(),
                0,
            )
            .with_player(player),
            player_games: Vec::new(),
            challenger_games,
            lcu: Some(client),
        };
    }

    let last =
        coach::last_game_review(&snapshot.games, &challenger_games).unwrap_or_else(empty_last_game);
    let default_champion = snapshot
        .games
        .first()
        .map(|game| game.champion.clone())
        .unwrap_or_else(|| "Ahri".into());
    let default_role = snapshot
        .games
        .first()
        .map(|game| game.role.clone())
        .unwrap_or_else(|| "Mid lane".into());

    let mut detail = format!(
        "Loaded {} finished games for {} from the League client.",
        snapshot.games.len(),
        snapshot.player.riot_id
    );
    if phase_is_in_game(&snapshot.phase) && !phase_is_post_game(&snapshot.phase) {
        detail.push_str(" A game is in progress. This review stays on the last finished game.");
    } else if phase_is_post_game(&snapshot.phase) {
        detail.push_str(" The client is on the post-game screen.");
    }
    if let Some(mongo_detail) = mongo_detail {
        detail.push(' ');
        detail.push_str(&mongo_detail);
    } else {
        detail.push_str(&format!(
            " Challenger comparison uses {} stored participant records from {}.",
            challenger_games.len(),
            config.mongodb_database
        ));
    }

    let dashboard = Dashboard {
        player,
        status: DataStatus {
            source: "lcu".into(),
            source_label: "Local player".into(),
            mongodb_configured: config.mongodb_configured(),
            mongodb_connected,
            challenger_matches: challenger_games.len(),
            player_matches: snapshot.games.len(),
            config_path,
            detail,
        },
        last_game: last,
        trends: coach::trends_view(&snapshot.games, &challenger_games, 20),
        versus: coach::versus_view(
            &snapshot.games,
            &challenger_games,
            &default_champion,
            &default_role,
            "Last 9 games",
        ),
    };

    SessionCache {
        dashboard,
        player_games: snapshot.games,
        challenger_games,
        lcu: Some(client),
    }
}

async fn load_challenger(config: &AppConfig) -> (Vec<GameRecord>, bool, Option<String>) {
    if !config.mongodb_configured() {
        return (
            Vec::new(),
            false,
            Some("MongoDB is not configured, so Challenger comparison is unavailable.".into()),
        );
    }
    match mongo::load(config).await {
        Ok(loaded) if loaded.challenger_games.is_empty() => {
            let mut detail = format!(
                "Connected to MongoDB database {}, but no Challenger matches were found.",
                config.mongodb_database
            );
            detail.push_str(&comparison_note(&loaded));
            (loaded.challenger_games, true, Some(detail))
        }
        Ok(loaded) => {
            let detail = comparison_note(&loaded);
            let detail = if detail.trim().is_empty() {
                None
            } else {
                Some(detail.trim().to_string())
            };
            (loaded.challenger_games, true, detail)
        }
        Err(err) => (
            Vec::new(),
            false,
            Some(format!(
                "MongoDB could not be read ({err}). Your local games are still shown."
            )),
        ),
    }
}

fn unavailable_dashboard(
    config: &AppConfig,
    label: &str,
    source: &str,
    detail: &str,
    config_path: Option<String>,
    _client_connected: bool,
    mongodb_connected: bool,
    challenger_matches: usize,
    player_matches: usize,
) -> Dashboard {
    Dashboard {
        player: fallback_player(None),
        status: DataStatus {
            source: source.into(),
            source_label: label.into(),
            mongodb_configured: config.mongodb_configured(),
            mongodb_connected,
            challenger_matches,
            player_matches,
            config_path,
            detail: detail.into(),
        },
        last_game: empty_last_game(),
        trends: empty_trends(20),
        versus: empty_versus("Ahri", "Mid lane", "Last 9 games"),
    }
}

fn fallback_player(region: Option<String>) -> PlayerIdentity {
    PlayerIdentity {
        riot_id: "Summoner#NA1".into(),
        region: region
            .filter(|value| !value.is_empty() && value != "Unknown region")
            .unwrap_or_else(|| "North America".into()),
    }
}

trait WithPlayer {
    fn with_player(self, player: PlayerIdentity) -> Self;
}

impl WithPlayer for Dashboard {
    fn with_player(mut self, player: PlayerIdentity) -> Self {
        self.player = player;
        self
    }
}

fn empty_last_game() -> LastGameReview {
    LastGameReview {
        result: String::new(),
        won: false,
        champion: String::new(),
        role: String::new(),
        opponent: String::new(),
        queue: String::new(),
        duration: String::new(),
        ended_ago: String::new(),
        kda: String::new(),
        items: Vec::new(),
        stats: Vec::new(),
        comparison_note: None,
        summary_title: String::new(),
        summary_body: String::new(),
        takeaways: Vec::new(),
        gold_lead: GoldLeadChart {
            points: vec![ChartPoint {
                minute: 0.0,
                value: 0.0,
            }],
            deaths: Vec::new(),
            y_max: 1000.0,
        },
        kill_death_map: crate::models::KillDeathMap {
            markers: Vec::new(),
            unplotted: 0,
        },
    }
}

fn empty_trends(range: u32) -> TrendsView {
    TrendsView {
        title: format!("Your last {range} games"),
        subtitle: "No local player games are loaded.".into(),
        range,
        cards: Vec::new(),
        games: Vec::new(),
        changes: Vec::new(),
    }
}

fn empty_versus(champion: &str, role: &str, sample: &str) -> VersusView {
    VersusView {
        title: "Versus Challenger".into(),
        subtitle: "No local player games are loaded.".into(),
        summary: String::new(),
        champion: champion.into(),
        role: role.into(),
        sample: sample.into(),
        champions: Vec::new(),
        roles: vec![
            "Mid lane".into(),
            "Top".into(),
            "Jungle".into(),
            "Bot".into(),
            "Support".into(),
        ],
        samples: vec![
            "Last 5 games".into(),
            "Last 9 games".into(),
            "Last 20 games".into(),
        ],
        groups: Vec::new(),
        cs_chart: CsChart {
            you: Vec::new(),
            challenger: Vec::new(),
            you_end: 0.0,
            challenger_end: 0.0,
            y_max: 100.0,
        },
        start_notes: Vec::new(),
    }
}

fn asset_paths(kind: &str, key: &str) -> Vec<String> {
    match kind {
        "champion" => {
            let id = champion_id(key).unwrap_or(0);
            if id <= 0 {
                Vec::new()
            } else {
                vec![format!("/lol-game-data/assets/v1/champion-icons/{id}.png")]
            }
        }
        "splash" => {
            let id = champion_id(key).unwrap_or(0);
            if id <= 0 {
                Vec::new()
            } else {
                vec![
                    format!("/lol-game-data/assets/v1/champion-splashes/{id}/{id}000.jpg"),
                    format!(
                        "/lol-game-data/assets/v1/champion-splashes/uncentered/{id}/{id}000.jpg"
                    ),
                ]
            }
        }
        "item" => {
            let id = key.parse::<u32>().unwrap_or(0);
            if id == 0 {
                Vec::new()
            } else {
                vec![
                    format!("/lol-game-data/assets/v1/item-icons/{id}.png"),
                    format!("/lol-game-data/assets/v1/items/icons2d/{id}.png"),
                ]
            }
        }
        _ => Vec::new(),
    }
}

fn comparison_note(loaded: &mongo::LoadedData) -> String {
    let mut parts = Vec::new();
    if let Some(patch) = &loaded.meta.current_patch {
        parts.push(format!(" Current patch {patch}."));
    }
    if loaded.meta.organized {
        parts.push(" Comparison rows come from organized participant games.".into());
    }
    if !loaded.same_rank_games.is_empty() {
        parts.push(format!(
            " Same-rank sample: {} games.",
            loaded.same_rank_games.len()
        ));
    }
    if loaded
        .meta
        .challenger_window
        .as_ref()
        .map(|window| window.stale)
        .unwrap_or(false)
    {
        parts.push(" Challenger sample is older than the current patch.".into());
    }
    parts.concat()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let config = AppConfig::load();
    tauri::Builder::default()
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            #[cfg(desktop)]
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;
            Ok(())
        })
        .manage(AppState {
            config,
            cache: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            load_dashboard,
            load_trends,
            load_versus,
            update_auth_token,
            client_phase,
            asset_data_url
        ])
        .run(tauri::generate_context!())
        .expect("error while running LoL Assist");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_dashboard_does_not_use_example_source() {
        let config = AppConfig::default();
        let dashboard = unavailable_dashboard(
            &config,
            "League client not running",
            "lcu-unavailable",
            "League client is not running.",
            None,
            false,
            false,
            0,
            0,
        );
        assert_eq!(dashboard.status.source, "lcu-unavailable");
        assert_ne!(dashboard.status.source_label, "Example data");
        assert!(dashboard.last_game.kda.is_empty());
        assert!(dashboard.trends.games.is_empty());
        assert_ne!(dashboard.player.riot_id, "Kowaii#NA1");
        assert_eq!(dashboard.player.riot_id, "Summoner#NA1");
        assert_eq!(dashboard.player.region, "North America");
        assert!(dashboard.last_game.kill_death_map.markers.is_empty());
    }

    #[test]
    fn last_game_review_plots_fixture_kill_and_death_positions() {
        let game = serde_json::from_str::<serde_json::Value>(
            &std::fs::read_to_string(
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/lcu/game.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let timeline = serde_json::from_str::<serde_json::Value>(
            &std::fs::read_to_string(
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("fixtures/lcu/timeline.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let player = lcu::LocalPlayer {
            riot_id: "Kowaii#NA1".into(),
            region: "North America".into(),
            puuid: "puuid-kowaii".into(),
        };
        let record = lcu::record_from_lcu_game(
            &game,
            Some(&timeline),
            &player,
            &std::collections::HashMap::new(),
        )
        .unwrap();
        let review = coach::last_game_review(&[record], &[]).unwrap();
        assert_eq!(review.kill_death_map.markers.len(), 4);
        assert_eq!(review.kill_death_map.unplotted, 0);
        assert_eq!(
            review
                .kill_death_map
                .markers
                .iter()
                .filter(|marker| marker.kind == "kill")
                .count(),
            1
        );
        assert_eq!(
            review
                .kill_death_map
                .markers
                .iter()
                .filter(|marker| marker.kind == "death")
                .count(),
            3
        );
        let first = &review.kill_death_map.markers[0];
        let (map_x, map_y) = minimap::map_to_minimap(7005.0, 6937.0);
        assert!((first.map_x - map_x).abs() < 0.001);
        assert!((first.map_y - map_y).abs() < 0.001);
    }

    #[test]
    fn connected_unavailable_dashboard_does_not_use_demo_player() {
        let config = AppConfig::default();
        let dashboard = unavailable_dashboard(
            &config,
            "League client unavailable",
            "lcu-unavailable",
            "League client is running, but your games could not be read.",
            None,
            true,
            false,
            0,
            0,
        );
        assert_ne!(dashboard.player.riot_id, config.riot_id);
        assert_eq!(dashboard.player.riot_id, "Summoner#NA1");
        assert_eq!(dashboard.player.region, "North America");
    }

    #[test]
    fn fallback_player_keeps_a_known_region() {
        let player = fallback_player(Some("EU West".into()));
        assert_eq!(player.riot_id, "Summoner#NA1");
        assert_eq!(player.region, "EU West");
    }
}
