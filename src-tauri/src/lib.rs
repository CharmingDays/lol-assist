pub mod api;
mod champions;
mod coach;
mod compare;
pub mod config;
#[cfg(test)]
mod example;
mod format;
mod history;
mod lcu;
mod minimap;
mod models;
pub mod mongo;
mod organize;
mod patch;
mod profile;
pub mod store;

use base64::Engine;
use champions::champion_id;
use config::AppConfig;
use history::{
    fetch_plan, history_player, ids_newer_than, load_last_match_id, load_stored_history,
    lookup_stored_ids, merge_match_window, records_from_history, resolve_api_puuid,
    riot_client_for_region, riot_match_ids_until, save_history_progress, save_player_match,
    save_player_timeline, StoredHistory, PLAYER_MATCH_LIMIT,
};
use lcu::{
    asset_retrying, discover_client, identity_retrying, phase_is_in_game, phase_is_post_game,
    phase_retrying, player_retrying, LcuClient,
};
use models::{
    ChartPoint, CsChart, Dashboard, DataStatus, GameRecord, GoldLeadChart, LastGameReview,
    PlayerIdentity, TrendsView, VersusView,
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    config: AppConfig,
    cache: Mutex<Option<SessionCache>>,
    loading: AtomicBool,
}

struct SessionCache {
    dashboard: Dashboard,
    player_games: Vec<GameRecord>,
    challenger_games: Vec<GameRecord>,
    lcu: Option<LcuClient>,
}

#[tauri::command]
async fn load_dashboard(app: AppHandle, state: State<'_, AppState>) -> Result<Dashboard, String> {
    start_dashboard_load(app, &state, false)?;
    current_dashboard(&state)
}

#[tauri::command]
async fn refresh_dashboard(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Dashboard, String> {
    start_dashboard_load(app, &state, true)?;
    current_dashboard(&state)
}

fn start_dashboard_load(app: AppHandle, state: &AppState, force: bool) -> Result<(), String> {
    if !force {
        if let Ok(cache) = state.cache.lock() {
            if cache
                .as_ref()
                .map(|session| !session.dashboard.status.loading)
                .unwrap_or(false)
                && !state.loading.load(Ordering::SeqCst)
            {
                return Ok(());
            }
        }
    }
    if state
        .loading
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(());
    }
    let config = state.config.clone();
    tauri::async_runtime::spawn(async move {
        run_dashboard_load(app.clone(), config).await;
        if let Some(state) = app.try_state::<AppState>() {
            state.loading.store(false, Ordering::SeqCst);
        }
    });
    Ok(())
}

fn current_dashboard(state: &AppState) -> Result<Dashboard, String> {
    let cache = state.cache.lock().map_err(|err| err.to_string())?;
    Ok(cache
        .as_ref()
        .map(|session| session.dashboard.clone())
        .unwrap_or_else(|| loading_dashboard(&state.config)))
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

async fn run_dashboard_load(app: AppHandle, config: AppConfig) {
    if let Some(previous) = cached_session(&app) {
        if !previous.player_games.is_empty() {
            let mut dashboard = previous.dashboard.clone();
            dashboard.status.loading = true;
            dashboard.status.detail =
                "Checking for newer games. Already stored matches stay on screen.".into();
            publish(
                &app,
                SessionCache {
                    dashboard,
                    player_games: previous.player_games,
                    challenger_games: previous.challenger_games,
                    lcu: previous.lcu.or_else(|| cached_lcu(&app)),
                },
            );
        } else {
            let mut dashboard = loading_dashboard(&config);
            if !previous.dashboard.player.riot_id.is_empty() {
                dashboard = dashboard.with_player(previous.dashboard.player.clone());
            }
            publish(
                &app,
                SessionCache {
                    dashboard,
                    player_games: Vec::new(),
                    challenger_games: previous.challenger_games,
                    lcu: previous.lcu.or_else(|| cached_lcu(&app)),
                },
            );
        }
    } else {
        publish(
            &app,
            SessionCache {
                dashboard: loading_dashboard(&config),
                player_games: Vec::new(),
                challenger_games: Vec::new(),
                lcu: cached_lcu(&app),
            },
        );
    }

    let config_path = config
        .config_path
        .as_ref()
        .map(|path| path.display().to_string());

    let Some(credentials) = discover_client() else {
        publish(
            &app,
            SessionCache {
                dashboard: unavailable_dashboard(
                    &config,
                    "League client not running",
                    "lcu-unavailable",
                    "League client is not running. Open League of Legends on this PC and sign in. LoL Assist reads the signed-in summoner from the local client, then loads match history from the Riot Games API.",
                    config_path,
                    false,
                    false,
                    0,
                    0,
                ),
                player_games: Vec::new(),
                challenger_games: Vec::new(),
                lcu: None,
            },
        );
        return;
    };

    let client = match LcuClient::connect(credentials) {
        Ok(client) => client,
        Err(err) => {
            publish(
                &app,
                SessionCache {
                    dashboard: unavailable_dashboard(
                        &config,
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
                },
            );
            return;
        }
    };

    let (client, local_player, phase) = match identity_retrying(client).await {
        Ok(loaded) => loaded,
        Err(err) => {
            let mut dashboard = unavailable_dashboard(
                &config,
                "League client unavailable",
                "lcu-unavailable",
                &format!(
                    "League client is running, but the signed-in player could not be read ({err}). Sign in to the client and try again."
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
                        profile::remember(&player);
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
            publish(
                &app,
                SessionCache {
                    dashboard,
                    player_games: Vec::new(),
                    challenger_games: Vec::new(),
                    lcu,
                },
            );
            return;
        }
    };

    profile::remember(&local_player);
    let player = PlayerIdentity {
        riot_id: local_player.riot_id.clone(),
        region: local_player.region.clone(),
    };
    publish(
        &app,
        SessionCache {
            dashboard: loading_dashboard(&config).with_player(player.clone()),
            player_games: Vec::new(),
            challenger_games: cached_challenger(&app),
            lcu: Some(client.clone()),
        },
    );

    let mut challenger_games = cached_challenger(&app);
    let riot = match riot_client_for_region(&local_player.region) {
        Ok(client) => client,
        Err(err) => {
            publish_history_error(
                &app,
                &config,
                player,
                Vec::new(),
                &challenger_games,
                Some(client),
                &phase,
                config_path,
                &format!(
                    "Signed in as {}. Match history needs a Riot Games API key. {err}",
                    local_player.riot_id
                ),
            );
            return;
        }
    };

    let api_puuid = match resolve_api_puuid(&riot, &local_player.riot_id).await {
        Ok(puuid) => puuid,
        Err(err) => {
            publish_history_error(
                &app,
                &config,
                player,
                Vec::new(),
                &challenger_games,
                Some(client),
                &phase,
                config_path,
                &format!(
                    "Signed in as {}. The Riot account id for match history could not be resolved ({err}).",
                    local_player.riot_id
                ),
            );
            return;
        }
    };
    let history_player = history_player(&local_player, &api_puuid);

    let mut stored = match load_stored_history(&config, &history_player.puuid).await {
        Ok(history) => history,
        Err(_) => StoredHistory::default(),
    };
    let mut match_ids: Vec<String> = stored.matches.keys().cloned().collect();
    match_ids.sort_by(|a, b| {
        let ended = |id: &str| {
            stored
                .matches
                .get(id)
                .and_then(|doc| {
                    doc.pointer("/info/gameEndTimestamp")
                        .or_else(|| doc.pointer("/info/gameCreation"))
                        .and_then(|value| value.as_i64())
                })
                .unwrap_or(0)
        };
        ended(b).cmp(&ended(a))
    });
    match_ids.truncate(PLAYER_MATCH_LIMIT as usize);

    let mut games = records_from_history(&match_ids, &stored, &history_player);
    if !games.is_empty() {
        publish_progress(
            &app,
            &config,
            player.clone(),
            &games,
            &challenger_games,
            Some(client.clone()),
            true,
            config.mongodb_configured(),
            &phase,
            "Showing stored games while newer match history is checked.",
        );
    }

    let last_known = load_last_match_id(&config, &history_player.puuid)
        .await
        .ok()
        .flatten();
    let stored_ids = match_ids.clone();
    match riot_match_ids_until(&riot, &history_player.puuid, last_known.as_deref()).await {
        Ok(ids) => {
            let newer = ids_newer_than(&ids, last_known.as_deref());
            match_ids = merge_match_window(&newer, &stored_ids, PLAYER_MATCH_LIMIT as usize);
            if match_ids.is_empty() {
                match_ids = ids;
            }
        }
        Err(err) => {
            publish_history_error(
                &app,
                &config,
                player,
                games,
                &challenger_games,
                Some(client),
                &phase,
                config_path,
                &format!(
                    "Signed in as {}. Riot match history could not be read ({err}).",
                    local_player.riot_id
                ),
            );
            return;
        }
    }

    if let Ok(found) = lookup_stored_ids(&config, &match_ids).await {
        merge_history(&mut stored, found);
    }
    games = records_from_history(&match_ids, &stored, &history_player);
    if !games.is_empty() {
        publish_progress(
            &app,
            &config,
            player.clone(),
            &games,
            &challenger_games,
            Some(client.clone()),
            true,
            config.mongodb_configured(),
            &phase,
            "Loaded stored matches. Fetching any games that are not in the database yet.",
        );
    }

    let stored_matches: HashSet<String> = stored.matches.keys().cloned().collect();
    let stored_timelines: HashSet<String> = stored.timelines.keys().cloned().collect();
    let plan = fetch_plan(&match_ids, &stored_matches, &stored_timelines);
    let mut fetched = 0usize;
    let mut save_error: Option<String> = None;
    for need in plan {
        if need.need_match {
            match riot.match_by_id(&need.match_id).await {
                Ok(doc) => {
                    stored.matches.insert(need.match_id.clone(), doc.clone());
                    if let Err(err) = save_player_match(&config, &history_player, &doc).await {
                        save_error = Some(format!(
                            "A match was downloaded but could not be saved to MongoDB ({err})."
                        ));
                    }
                }
                Err(_) => continue,
            }
        }
        if need.need_timeline {
            if let Ok(doc) = riot.timeline_by_id(&need.match_id).await {
                stored.timelines.insert(need.match_id.clone(), doc.clone());
                if let Err(err) = save_player_timeline(&config, &doc).await {
                    save_error = Some(format!(
                        "A timeline was downloaded but could not be saved to MongoDB ({err})."
                    ));
                }
            }
        }
        fetched += 1;
        let stored_now: Vec<String> = match_ids
            .iter()
            .filter(|id| stored.matches.contains_key(*id))
            .cloned()
            .collect();
        let newest_stored = match_ids
            .iter()
            .find(|id| stored.matches.contains_key(*id))
            .cloned();
        if let Err(err) = save_history_progress(
            &config,
            &history_player.puuid,
            newest_stored.as_deref(),
            &stored_now,
        )
        .await
        {
            save_error = Some(format!(
                "Match progress could not be saved to MongoDB ({err})."
            ));
        }
        games = records_from_history(&match_ids, &stored, &history_player);
        let mut detail = format!(
            "Loaded {} of {} recent games after fetching {} missing matches. Already stored matches were reused.",
            games.len(),
            match_ids.len(),
            fetched
        );
        if let Some(save_error) = &save_error {
            detail.push(' ');
            detail.push_str(save_error);
        }
        publish_progress(
            &app,
            &config,
            player.clone(),
            &games,
            &challenger_games,
            Some(client.clone()),
            true,
            config.mongodb_configured() && save_error.is_none(),
            &phase,
            &detail,
        );
    }

    let (challenger, mongodb_connected, mongo_detail) = load_challenger(&config).await;
    challenger_games = challenger;
    games = records_from_history(&match_ids, &stored, &history_player);
    if let Some(newest) = match_ids.iter().find(|id| stored.matches.contains_key(*id)) {
        if let Err(err) = save_history_progress(
            &config,
            &history_player.puuid,
            Some(newest),
            &match_ids
                .iter()
                .filter(|id| stored.matches.contains_key(*id))
                .cloned()
                .collect::<Vec<_>>(),
        )
        .await
        {
            save_error = Some(format!(
                "The last known match id could not be saved to MongoDB ({err})."
            ));
        }
    }

    if games.is_empty() {
        let mut detail = format!(
            "Signed in as {}. The Riot Games API has no finished games to review yet.",
            local_player.riot_id
        );
        if phase_is_in_game(&phase) {
            detail = format!(
                "Signed in as {}. A game is in progress. Coaching stays on finished games only.",
                local_player.riot_id
            );
        }
        if let Some(mongo_detail) = mongo_detail {
            detail.push(' ');
            detail.push_str(&mongo_detail);
        }
        publish(
            &app,
            SessionCache {
                dashboard: unavailable_dashboard(
                    &config,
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
            },
        );
        return;
    }

    let mut detail = format!(
        "Loaded {} finished games for {} from the Riot Games API.",
        games.len(),
        local_player.riot_id
    );
    if phase_is_in_game(&phase) && !phase_is_post_game(&phase) {
        detail.push_str(" A game is in progress. This review stays on the last finished game.");
    } else if phase_is_post_game(&phase) {
        detail.push_str(" The client is on the post-game screen.");
    }
    if let Some(mongo_detail) = mongo_detail {
        detail.push(' ');
        detail.push_str(&mongo_detail);
    } else if mongodb_connected {
        detail.push_str(&format!(
            " Challenger comparison uses {} stored participant records from {}.",
            challenger_games.len(),
            config.mongodb_database
        ));
    }
    if let Some(save_error) = save_error {
        detail.push(' ');
        detail.push_str(&save_error);
    }
    publish_progress(
        &app,
        &config,
        player,
        &games,
        &challenger_games,
        Some(client),
        false,
        mongodb_connected,
        &phase,
        &detail,
    );
}

fn publish_history_error(
    app: &AppHandle,
    config: &AppConfig,
    player: PlayerIdentity,
    games: Vec<GameRecord>,
    challenger_games: &[GameRecord],
    lcu: Option<LcuClient>,
    phase: &str,
    config_path: Option<String>,
    detail: &str,
) {
    if games.is_empty() {
        publish(
            app,
            SessionCache {
                dashboard: unavailable_dashboard(
                    config,
                    "Local player",
                    "riot-unavailable",
                    detail,
                    config_path,
                    true,
                    false,
                    challenger_games.len(),
                    0,
                )
                .with_player(player),
                player_games: Vec::new(),
                challenger_games: challenger_games.to_vec(),
                lcu,
            },
        );
        return;
    }
    publish_progress(
        app,
        config,
        player,
        &games,
        challenger_games,
        lcu,
        false,
        config.mongodb_configured(),
        phase,
        &format!("Showing {} stored games. {detail}", games.len()),
    );
}

fn merge_history(stored: &mut StoredHistory, found: StoredHistory) {
    for (id, doc) in found.matches {
        stored.matches.entry(id).or_insert(doc);
    }
    for (id, doc) in found.timelines {
        stored.timelines.entry(id).or_insert(doc);
    }
}

fn publish_progress(
    app: &AppHandle,
    config: &AppConfig,
    player: PlayerIdentity,
    games: &[GameRecord],
    challenger_games: &[GameRecord],
    lcu: Option<LcuClient>,
    loading: bool,
    mongodb_connected: bool,
    _phase: &str,
    detail: &str,
) {
    let dashboard = dashboard_from_games(
        config,
        player,
        games,
        challenger_games,
        loading,
        mongodb_connected,
        detail,
    );
    publish(
        app,
        SessionCache {
            dashboard,
            player_games: games.to_vec(),
            challenger_games: challenger_games.to_vec(),
            lcu,
        },
    );
}

fn dashboard_from_games(
    config: &AppConfig,
    player: PlayerIdentity,
    games: &[GameRecord],
    challenger_games: &[GameRecord],
    loading: bool,
    mongodb_connected: bool,
    detail: &str,
) -> Dashboard {
    let last = coach::last_game_review(games, challenger_games).unwrap_or_else(empty_last_game);
    let default_champion = games
        .first()
        .map(|game| game.champion.clone())
        .unwrap_or_else(|| "Ahri".into());
    let default_role = games
        .first()
        .map(|game| game.role.clone())
        .unwrap_or_else(|| "Mid lane".into());
    Dashboard {
        player,
        status: DataStatus {
            source: "riot".into(),
            source_label: "Local player".into(),
            mongodb_configured: config.mongodb_configured(),
            mongodb_connected,
            challenger_matches: challenger_games.len(),
            player_matches: games.len(),
            config_path: config
                .config_path
                .as_ref()
                .map(|path| path.display().to_string()),
            detail: detail.into(),
            loading,
        },
        last_game: last,
        trends: coach::trends_view(games, challenger_games, 20),
        versus: coach::versus_view(
            games,
            challenger_games,
            &default_champion,
            &default_role,
            "Last 9 games",
        ),
    }
}

fn loading_dashboard(config: &AppConfig) -> Dashboard {
    let mut dashboard = unavailable_dashboard(
        config,
        "Local player",
        "loading",
        "Loading recent games from the Riot Games API.",
        config
            .config_path
            .as_ref()
            .map(|path| path.display().to_string()),
        false,
        false,
        0,
        0,
    );
    dashboard.status.loading = true;
    dashboard
}

fn publish(app: &AppHandle, session: SessionCache) {
    let dashboard = session.dashboard.clone();
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut cache) = state.cache.lock() {
            *cache = Some(session);
        }
    }
    let _ = app.emit("dashboard-updated", dashboard);
}

fn cached_session(app: &AppHandle) -> Option<SessionCache> {
    app.try_state::<AppState>().and_then(|state| {
        state.cache.lock().ok().and_then(|cache| {
            cache.as_ref().map(|session| SessionCache {
                dashboard: session.dashboard.clone(),
                player_games: session.player_games.clone(),
                challenger_games: session.challenger_games.clone(),
                lcu: session.lcu.clone(),
            })
        })
    })
}

fn cached_lcu(app: &AppHandle) -> Option<LcuClient> {
    app.try_state::<AppState>().and_then(|state| {
        state
            .cache
            .lock()
            .ok()
            .and_then(|cache| cache.as_ref().and_then(|session| session.lcu.clone()))
    })
}

fn cached_challenger(app: &AppHandle) -> Vec<GameRecord> {
    app.try_state::<AppState>()
        .and_then(|state| {
            state.cache.lock().ok().and_then(|cache| {
                cache
                    .as_ref()
                    .map(|session| session.challenger_games.clone())
            })
        })
        .unwrap_or_default()
}

async fn load_challenger(config: &AppConfig) -> (Vec<GameRecord>, bool, Option<String>) {
    if !config.mongodb_configured() {
        return (
            Vec::new(),
            false,
            Some("MongoDB is not configured, so Challenger comparison is unavailable.".into()),
        );
    }
    match tokio::time::timeout(Duration::from_secs(10), mongo::load(config)).await {
        Ok(Ok(loaded)) if loaded.challenger_games.is_empty() => {
            let mut detail = format!(
                "Connected to MongoDB database {}, but no Challenger matches were found.",
                config.mongodb_database
            );
            detail.push_str(&comparison_note(&loaded));
            (loaded.challenger_games, true, Some(detail))
        }
        Ok(Ok(loaded)) => {
            let detail = comparison_note(&loaded);
            let detail = if detail.trim().is_empty() {
                None
            } else {
                Some(detail.trim().to_string())
            };
            (loaded.challenger_games, true, detail)
        }
        Ok(Err(err)) => (
            Vec::new(),
            false,
            Some(format!(
                "MongoDB could not be read ({err}). Your local games are still shown."
            )),
        ),
        Err(_) => (
            Vec::new(),
            false,
            Some("MongoDB read timed out. Your local games are still shown.".into()),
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
            loading: false,
        },
        last_game: empty_last_game(),
        trends: empty_trends(20),
        versus: empty_versus("Ahri", "Mid lane", "Last 9 games"),
    }
}

fn fallback_player(region: Option<String>) -> PlayerIdentity {
    let live_region = region.filter(|value| !value.is_empty() && value != "Unknown region");
    if let Some(saved) = profile::load() {
        return PlayerIdentity {
            riot_id: saved.riot_id,
            region: live_region.unwrap_or(saved.region),
        };
    }
    PlayerIdentity {
        riot_id: "Summoner#NA1".into(),
        region: live_region.unwrap_or_else(|| "North America".into()),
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
    let range = if range == 10 { 10 } else { 20 };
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
            loading: AtomicBool::new(false),
        })
        .invoke_handler(tauri::generate_handler![
            load_dashboard,
            refresh_dashboard,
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

    struct IsolatedProfile {
        _guard: std::sync::MutexGuard<'static, ()>,
        previous: Option<std::ffi::OsString>,
        path: std::path::PathBuf,
    }

    impl IsolatedProfile {
        fn missing() -> Self {
            let guard = profile::PROFILE_ENV.lock().unwrap();
            let previous = std::env::var_os("LOL_ASSIST_PROFILE");
            let path = std::env::temp_dir().join(format!(
                "lol-assist-missing-profile-{}-{}.json",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let _ = std::fs::remove_file(&path);
            unsafe {
                std::env::set_var("LOL_ASSIST_PROFILE", &path);
            }
            Self {
                _guard: guard,
                previous,
                path,
            }
        }

        fn with_saved(player: &lcu::LocalPlayer) -> Self {
            let isolated = Self::missing();
            profile::save_to(&isolated.path, player).unwrap();
            isolated
        }
    }

    impl Drop for IsolatedProfile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
            match &self.previous {
                Some(value) => unsafe {
                    std::env::set_var("LOL_ASSIST_PROFILE", value);
                },
                None => unsafe {
                    std::env::remove_var("LOL_ASSIST_PROFILE");
                },
            }
        }
    }

    fn saved_player() -> lcu::LocalPlayer {
        lcu::LocalPlayer {
            riot_id: "grow everyday#NA1".into(),
            region: "North America".into(),
            puuid: "puuid-local".into(),
            profile_icon_id: Some(29),
        }
    }

    #[test]
    fn unavailable_dashboard_does_not_use_example_source() {
        let _profile = IsolatedProfile::missing();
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
        assert!(!dashboard.status.loading);
    }

    #[test]
    fn loading_dashboard_opens_without_waiting_for_match_history() {
        let _profile = IsolatedProfile::missing();
        let config = AppConfig::default();
        let dashboard = loading_dashboard(&config);
        assert_eq!(dashboard.status.source, "loading");
        assert!(dashboard.status.loading);
        assert_eq!(dashboard.player.riot_id, "Summoner#NA1");
        assert_eq!(dashboard.player.region, "North America");
        assert!(dashboard.last_game.kda.is_empty());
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
            profile_icon_id: None,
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
        let _profile = IsolatedProfile::missing();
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
        let _profile = IsolatedProfile::missing();
        let player = fallback_player(Some("EU West".into()));
        assert_eq!(player.riot_id, "Summoner#NA1");
        assert_eq!(player.region, "EU West");
    }

    #[test]
    fn missing_client_uses_the_last_saved_profile() {
        let _profile = IsolatedProfile::with_saved(&saved_player());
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
        assert_eq!(dashboard.player.riot_id, "grow everyday#NA1");
        assert_eq!(dashboard.player.region, "North America");
        assert_eq!(dashboard.status.source, "lcu-unavailable");
    }

    #[test]
    fn loading_dashboard_uses_the_last_saved_profile() {
        let _profile = IsolatedProfile::with_saved(&saved_player());
        let dashboard = loading_dashboard(&AppConfig::default());
        assert_eq!(dashboard.player.riot_id, "grow everyday#NA1");
        assert_eq!(dashboard.player.region, "North America");
        assert!(dashboard.status.loading);
    }

    #[test]
    fn saved_profile_keeps_a_live_region_when_identity_cannot_be_read() {
        let _profile = IsolatedProfile::with_saved(&saved_player());
        let player = fallback_player(Some("EU West".into()));
        assert_eq!(player.riot_id, "grow everyday#NA1");
        assert_eq!(player.region, "EU West");
    }

    #[test]
    fn riot_error_dashboard_keeps_the_signed_in_name() {
        let _profile = IsolatedProfile::missing();
        let config = AppConfig::default();
        let player = PlayerIdentity {
            riot_id: "grow everyday#NA1".into(),
            region: "North America".into(),
        };
        let dashboard = unavailable_dashboard(
            &config,
            "Local player",
            "riot-unavailable",
            "Signed in as grow everyday#NA1. Riot match history could not be read.",
            None,
            true,
            false,
            0,
            0,
        )
        .with_player(player);
        assert_eq!(dashboard.player.riot_id, "grow everyday#NA1");
        assert_eq!(dashboard.status.source, "riot-unavailable");
        assert!(!dashboard.status.loading);
    }

    #[test]
    fn forced_refresh_keeps_the_signed_in_player_while_loading() {
        let _profile = IsolatedProfile::missing();
        let config = AppConfig::default();
        let dashboard = loading_dashboard(&config).with_player(PlayerIdentity {
            riot_id: "grow everyday#NA1".into(),
            region: "North America".into(),
        });
        assert_eq!(dashboard.player.riot_id, "grow everyday#NA1");
        assert_eq!(dashboard.status.source, "loading");
        assert!(dashboard.status.loading);
    }
}
