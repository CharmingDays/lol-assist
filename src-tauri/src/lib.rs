mod coach;
mod compare;
pub mod config;
mod example;
mod format;
mod models;
pub mod mongo;
mod organize;
mod patch;
pub mod store;

use config::AppConfig;
use models::{Dashboard, PlayerIdentity, TrendsView, VersusView};
use std::sync::Mutex;
use tauri::State;

pub struct AppState {
    config: AppConfig,
    cache: Mutex<Option<Dashboard>>,
}

#[tauri::command]
async fn load_dashboard(state: State<'_, AppState>) -> Result<Dashboard, String> {
    let dashboard = build_dashboard(&state.config).await;
    *state.cache.lock().map_err(|err| err.to_string())? = Some(dashboard.clone());
    Ok(dashboard)
}

#[tauri::command]
async fn load_trends(range: u32, state: State<'_, AppState>) -> Result<TrendsView, String> {
    if state.config.mongodb_configured() {
        if let Ok(loaded) = mongo::load(&state.config).await {
            if !loaded.player_games.is_empty() {
                return Ok(coach::trends_view(
                    &loaded.player_games,
                    &loaded.challenger_games,
                    range,
                ));
            }
        }
    }
    Ok(example::trends(range))
}

#[tauri::command]
fn update_auth_token(state: State<'_, AppState>) -> Option<String> {
    state.config.update_token.clone()
}

#[tauri::command]
async fn load_versus(
    champion: String,
    role: String,
    sample: String,
    state: State<'_, AppState>,
) -> Result<VersusView, String> {
    if state.config.mongodb_configured() {
        if let Ok(loaded) = mongo::load(&state.config).await {
            if !loaded.player_games.is_empty() && !loaded.challenger_games.is_empty() {
                return Ok(coach::versus_view(
                    &loaded.player_games,
                    &loaded.challenger_games,
                    &champion,
                    &role,
                    &sample,
                ));
            }
        }
    }
    Ok(example::versus(&champion, &role, &sample))
}

async fn build_dashboard(config: &AppConfig) -> Dashboard {
    let mut dashboard = example::dashboard(&config.riot_id, &config.region);
    dashboard.player = PlayerIdentity {
        riot_id: config.riot_id.clone(),
        region: config.region.clone(),
    };
    dashboard.status.config_path = config
        .config_path
        .as_ref()
        .map(|path| path.display().to_string());
    dashboard.status.mongodb_configured = config.mongodb_configured();

    if !config.mongodb_configured() {
        return dashboard;
    }

    match mongo::load(config).await {
        Ok(loaded) => {
            dashboard.status.mongodb_connected = true;
            dashboard.status.challenger_matches = loaded.challenger_games.len();
            dashboard.status.player_matches = loaded.player_games.len();
            if loaded.player_games.is_empty() {
                dashboard.status.source = "mixed".into();
                dashboard.status.source_label = "Example player data".into();
                dashboard.status.detail = format!(
                    "Connected to MongoDB database {}. Challenger records loaded: {}. Your match history is not stored yet, so the three screens still use labeled example player games.{}",
                    config.mongodb_database,
                    loaded.challenger_games.len(),
                    comparison_note(&loaded)
                );
            } else {
                dashboard.status.source = "mongodb".into();
                dashboard.status.source_label = "Stored match data".into();
                dashboard.status.detail = format!(
                    "Loaded {} of your games and {} Challenger participant records from {}.{}",
                    loaded.player_games.len(),
                    loaded.challenger_games.len(),
                    config.mongodb_database,
                    comparison_note(&loaded)
                );
                if let Some(last) =
                    coach::last_game_review(&loaded.player_games, &loaded.challenger_games)
                {
                    dashboard.last_game = last;
                }
                dashboard.trends =
                    coach::trends_view(&loaded.player_games, &loaded.challenger_games, 20);
                dashboard.versus = coach::versus_view(
                    &loaded.player_games,
                    &loaded.challenger_games,
                    "Ahri",
                    "Mid lane",
                    "Last 9 games",
                );
            }
        }
        Err(err) => {
            dashboard.status.mongodb_connected = false;
            dashboard.status.source = "example".into();
            dashboard.status.source_label = "Example data".into();
            dashboard.status.detail = format!(
                "MongoDB is configured but could not be read ({}). Showing labeled example data so the screens still open.",
                err
            );
        }
    }
    dashboard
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
            update_auth_token
        ])
        .run(tauri::generate_context!())
        .expect("error while running LoL Coaching");
}
