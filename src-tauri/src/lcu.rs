use crate::champions::champion_key;
use crate::models::GameRecord;
use crate::mongo::records_from_match;
use anyhow::{anyhow, Context, Result};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use sysinfo::{ProcessesToUpdate, System};

const MATCH_LIMIT: u32 = crate::history::PLAYER_MATCH_LIMIT;
const MATCH_PAGE: u32 = 20;

#[derive(Clone)]
pub struct LcuCredentials {
    pub port: u16,
    pub protocol: String,
    password: String,
    pub source: String,
}

impl LcuCredentials {
    pub fn base_url(&self) -> String {
        format!("{}://127.0.0.1:{}", self.protocol, self.port)
    }

    fn authorization(&self) -> String {
        let raw = format!("riot:{}", self.password);
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(raw.as_bytes())
        )
    }
}

impl fmt::Debug for LcuCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LcuCredentials")
            .field("port", &self.port)
            .field("protocol", &self.protocol)
            .field("password", &"<redacted>")
            .field("source", &self.source)
            .finish()
    }
}

#[derive(Clone)]
pub struct LcuClient {
    http: reqwest::Client,
    credentials: LcuCredentials,
}

impl fmt::Debug for LcuClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LcuClient")
            .field("credentials", &self.credentials)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct LocalPlayer {
    pub riot_id: String,
    pub region: String,
    pub puuid: String,
    pub profile_icon_id: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct LcuSnapshot {
    pub player: LocalPlayer,
    pub phase: String,
    pub games: Vec<GameRecord>,
}

impl LcuClient {
    pub fn connect(credentials: LcuCredentials) -> Result<Self> {
        let http = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .timeout(Duration::from_secs(8))
            .build()
            .context("building the League client HTTP session")?;
        Ok(Self { http, credentials })
    }

    #[cfg(test)]
    pub fn port(&self) -> u16 {
        self.credentials.port
    }

    pub async fn current_player(&self) -> Result<LocalPlayer> {
        let summoner = self.get_json("/lol-summoner/v1/current-summoner").await?;
        let player = local_player_from_summoner(&summoner, self.region().await);
        if player.puuid.is_empty() || player.riot_id.is_empty() || player.riot_id == "Unknown" {
            return Err(anyhow!("League client did not return the signed-in player"));
        }
        Ok(player)
    }

    pub async fn snapshot(&self) -> Result<LcuSnapshot> {
        let player = self.current_player().await?;
        let phase = self
            .gameflow_phase()
            .await
            .unwrap_or_else(|_| "Unknown".into());
        let champions = self.champion_names().await.unwrap_or_default();
        let listed = self
            .load_recent_match_summaries(&player.puuid, MATCH_LIMIT)
            .await?;
        let mut games = Vec::new();
        for summary in listed.into_iter().take(MATCH_LIMIT as usize) {
            let game_id = json_u64(&summary, "gameId").unwrap_or(0);
            if game_id == 0 {
                continue;
            }
            let detail = match self
                .get_json(&format!("/lol-match-history/v1/games/{game_id}"))
                .await
            {
                Ok(detail) if participant_count(&detail) >= 2 => detail,
                _ => summary,
            };
            let timeline = self
                .get_json(&format!("/lol-match-history/v1/game-timelines/{game_id}"))
                .await
                .ok();
            if let Some(record) =
                record_from_lcu_game(&detail, timeline.as_ref(), &player, &champions)
            {
                games.push(record);
            }
        }
        games.sort_by(|a, b| b.ended_at_ms.cmp(&a.ended_at_ms));
        Ok(LcuSnapshot {
            player,
            phase,
            games,
        })
    }

    /// Load up to `limit` recent matches. The League client defaults to 20 games
    /// per match-history page, so this walks begIndex/endIndex until the limit
    /// is reached or a short page shows there are no older games.
    async fn load_recent_match_summaries(&self, puuid: &str, limit: u32) -> Result<Vec<Value>> {
        let mut listed = Vec::new();
        let mut seen = HashSet::new();
        let mut begin = 0u32;
        while (listed.len() as u32) < limit {
            let remaining = limit - listed.len() as u32;
            let page_len = remaining.min(MATCH_PAGE);
            // endIndex is inclusive on the League client. Asking one index past
            // the page still returns a full page if a build treats it as exclusive.
            let end = begin + page_len;
            let history = self
                .get_json(&format!(
                    "/lol-match-history/v1/products/lol/{puuid}/matches?begIndex={begin}&endIndex={end}"
                ))
                .await?;
            let page = games_from_history(&history);
            if page.is_empty() {
                break;
            }
            let mut added = 0u32;
            for summary in page {
                let game_id = json_u64(&summary, "gameId").unwrap_or(0);
                if game_id == 0 || !seen.insert(game_id) {
                    continue;
                }
                listed.push(summary);
                added += 1;
                if added >= page_len || listed.len() as u32 >= limit {
                    break;
                }
            }
            if added == 0 || added < page_len {
                break;
            }
            begin += page_len;
        }
        Ok(listed)
    }

    pub async fn gameflow_phase(&self) -> Result<String> {
        let value = self.get_json("/lol-gameflow/v1/gameflow-phase").await?;
        Ok(value
            .as_str()
            .map(|text| text.to_string())
            .unwrap_or_else(|| "Unknown".into()))
    }

    pub async fn asset_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let response = self
            .http
            .get(format!("{}{path}", self.credentials.base_url()))
            .header("Authorization", self.credentials.authorization())
            .header("Accept", "*/*")
            .send()
            .await
            .map_err(|err| anyhow!(sanitize_error(&err.to_string(), &self.credentials.password)))?;
        if !response.status().is_success() {
            return Err(anyhow!("League client asset request failed"));
        }
        Ok(response
            .bytes()
            .await
            .map_err(|_| anyhow!("League client asset response could not be read"))?
            .to_vec())
    }

    pub async fn known_region(&self) -> Option<String> {
        let region = self.region().await;
        if region == "Unknown region" {
            None
        } else {
            Some(region)
        }
    }

    async fn region(&self) -> String {
        if let Ok(value) = self.get_json("/riotclient/region-locale").await {
            if let Some(region) = value.get("region").and_then(|item| item.as_str()) {
                return region_label(region);
            }
        }
        "Unknown region".into()
    }

    async fn champion_names(&self) -> Result<HashMap<i32, String>> {
        let value = self
            .get_json("/lol-game-data/assets/v1/champion-summary.json")
            .await?;
        let mut map = HashMap::new();
        if let Some(rows) = value.as_array() {
            for row in rows {
                let id = row.get("id").and_then(|item| item.as_i64()).unwrap_or(0) as i32;
                let alias = row
                    .get("alias")
                    .and_then(|item| item.as_str())
                    .or_else(|| row.get("name").and_then(|item| item.as_str()));
                if id > 0 {
                    if let Some(alias) = alias {
                        map.insert(id, alias.to_string());
                    }
                }
            }
        }
        Ok(map)
    }

    async fn get_json(&self, path: &str) -> Result<Value> {
        let response = self
            .http
            .get(format!("{}{path}", self.credentials.base_url()))
            .header("Authorization", self.credentials.authorization())
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|err| anyhow!(sanitize_error(&err.to_string(), &self.credentials.password)))?;
        let status = response.status();
        if !status.is_success() {
            return Err(anyhow!("League client request failed ({status})"));
        }
        response
            .json::<Value>()
            .await
            .map_err(|_| anyhow!("League client returned data that could not be read"))
    }
}

/// Read the signed-in player and gameflow phase. Match history is not loaded here.
pub async fn identity_snapshot(client: &LcuClient) -> Result<(LocalPlayer, String)> {
    let player = client.current_player().await?;
    let phase = client
        .gameflow_phase()
        .await
        .unwrap_or_else(|_| "Unknown".into());
    Ok((player, phase))
}

/// Identify the signed-in player, and if that local request fails, rediscover the client and retry once.
pub async fn identity_retrying(client: LcuClient) -> Result<(LcuClient, LocalPlayer, String)> {
    match identity_snapshot(&client).await {
        Ok((player, phase)) => Ok((client, player, phase)),
        Err(first_error) => {
            let Some(credentials) = discover_client() else {
                return Err(first_error);
            };
            let fresh = match LcuClient::connect(credentials) {
                Ok(fresh) => fresh,
                Err(_) => return Err(first_error),
            };
            match identity_snapshot(&fresh).await {
                Ok((player, phase)) => Ok((fresh, player, phase)),
                Err(_) => Err(first_error),
            }
        }
    }
}

/// Load a snapshot, and if the local request fails, read the League client again and retry once.
pub async fn snapshot_retrying(client: LcuClient) -> Result<(LcuClient, LcuSnapshot)> {
    match client.snapshot().await {
        Ok(snapshot) => Ok((client, snapshot)),
        Err(first_error) => {
            let Some(credentials) = discover_client() else {
                return Err(first_error);
            };
            let fresh = match LcuClient::connect(credentials) {
                Ok(fresh) => fresh,
                Err(_) => return Err(first_error),
            };
            match fresh.snapshot().await {
                Ok(snapshot) => Ok((fresh, snapshot)),
                Err(_) => Err(first_error),
            }
        }
    }
}

/// Read the signed-in player, and if that local request fails, rediscover the client and retry once.
pub async fn player_retrying(client: LcuClient) -> Result<(LcuClient, LocalPlayer)> {
    match client.current_player().await {
        Ok(player) => Ok((client, player)),
        Err(first_error) => {
            let Some(credentials) = discover_client() else {
                return Err(first_error);
            };
            let fresh = match LcuClient::connect(credentials) {
                Ok(fresh) => fresh,
                Err(_) => return Err(first_error),
            };
            match fresh.current_player().await {
                Ok(player) => Ok((fresh, player)),
                Err(_) => Err(first_error),
            }
        }
    }
}

/// Ask the cached client for the gameflow phase. If that local request fails, rediscover and retry.
pub async fn phase_retrying(cached: Option<LcuClient>) -> Result<Option<(LcuClient, String)>> {
    if let Some(client) = cached {
        if let Ok(phase) = client.gameflow_phase().await {
            return Ok(Some((client, phase)));
        }
    }
    let Some(credentials) = discover_client() else {
        return Ok(None);
    };
    let client = LcuClient::connect(credentials)?;
    let phase = client.gameflow_phase().await?;
    Ok(Some((client, phase)))
}

pub async fn asset_retrying(cached: LcuClient, path: &str) -> Result<(LcuClient, Vec<u8>)> {
    match cached.asset_bytes(path).await {
        Ok(bytes) => Ok((cached, bytes)),
        Err(first_error) => {
            let Some(credentials) = discover_client() else {
                return Err(first_error);
            };
            let fresh = match LcuClient::connect(credentials) {
                Ok(fresh) => fresh,
                Err(_) => return Err(first_error),
            };
            match fresh.asset_bytes(path).await {
                Ok(bytes) => Ok((fresh, bytes)),
                Err(_) => Err(first_error),
            }
        }
    }
}

pub fn discover_client() -> Option<LcuCredentials> {
    if let Ok(path) = env::var("LOL_ASSIST_LCU_LOCKFILE") {
        if let Some(credentials) = read_lockfile(Path::new(&path)) {
            return Some(credentials);
        }
    }
    for path in lockfile_candidates() {
        if let Some(credentials) = read_lockfile(&path) {
            return Some(credentials);
        }
    }
    credentials_from_processes()
}

pub fn parse_lockfile(contents: &str) -> Option<LcuCredentials> {
    let parts: Vec<&str> = contents.trim().split(':').collect();
    if parts.len() < 5 {
        return None;
    }
    let port = parts[2].parse().ok()?;
    let password = parts[3].trim();
    let protocol = parts[4].trim().to_ascii_lowercase();
    if password.is_empty() || !(protocol == "https" || protocol == "http") {
        return None;
    }
    Some(LcuCredentials {
        port,
        protocol,
        password: password.to_string(),
        source: "lockfile".into(),
    })
}

pub fn parse_process_command_line(command_line: &str) -> Option<LcuCredentials> {
    let port = arg_value(command_line, "app-port")?.parse().ok()?;
    let password = arg_value(command_line, "remoting-auth-token")?;
    if password.is_empty() {
        return None;
    }
    Some(LcuCredentials {
        port,
        protocol: "https".into(),
        password,
        source: "process".into(),
    })
}

pub fn record_from_lcu_game(
    game: &Value,
    timeline: Option<&Value>,
    player: &LocalPlayer,
    champions: &HashMap<i32, String>,
) -> Option<GameRecord> {
    let normalized = normalize_lcu_game(game, champions);
    let match_id = normalized
        .pointer("/metadata/matchId")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string();
    let mut timeline_map = HashMap::new();
    if let Some(timeline) = timeline {
        timeline_map.insert(match_id, timeline.clone());
    }
    let mut records = records_from_match(
        &normalized,
        &timeline_map,
        Some(&player.riot_id),
        Some(&player.puuid),
    );
    records.pop()
}

pub fn normalize_lcu_game(game: &Value, champions: &HashMap<i32, String>) -> Value {
    if game.get("info").is_some() && game.pointer("/info/participants").is_some() {
        return game.clone();
    }
    let game_id = json_u64(game, "gameId").unwrap_or(0);
    let platform = game
        .get("platformId")
        .and_then(|value| value.as_str())
        .unwrap_or("NA1");
    let identities = identity_map(game);
    let mut participants = Vec::new();
    if let Some(rows) = game.get("participants").and_then(|value| value.as_array()) {
        for row in rows {
            participants.push(normalize_participant(row, &identities, champions));
        }
    }
    let duration = game
        .get("gameDuration")
        .and_then(|value| value.as_i64())
        .unwrap_or(0);
    let created = game
        .get("gameCreation")
        .and_then(|value| value.as_i64())
        .unwrap_or(0);
    let ended = if created > 0 {
        created + duration.saturating_mul(1000)
    } else {
        0
    };
    json!({
        "metadata": { "matchId": format!("{platform}_{game_id}") },
        "info": {
            "gameDuration": duration,
            "gameCreation": created,
            "gameEndTimestamp": ended,
            "queueId": game.get("queueId").cloned().unwrap_or(json!(0)),
            "participants": participants,
        }
    })
}

pub fn phase_is_in_game(phase: &str) -> bool {
    matches!(
        phase,
        "GameStart" | "InProgress" | "Reconnect" | "WaitingForStats" | "PreEndOfGame"
    )
}

pub fn phase_is_post_game(phase: &str) -> bool {
    matches!(phase, "EndOfGame" | "WaitingForStats" | "PreEndOfGame")
}

fn local_player_from_summoner(summoner: &Value, region: String) -> LocalPlayer {
    let game_name = summoner
        .get("gameName")
        .and_then(|value| value.as_str())
        .filter(|value| !value.is_empty())
        .or_else(|| summoner.get("displayName").and_then(|value| value.as_str()))
        .unwrap_or("Unknown");
    let tag = summoner
        .get("tagLine")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let riot_id = if tag.is_empty() {
        game_name.to_string()
    } else {
        format!("{game_name}#{tag}")
    };
    LocalPlayer {
        riot_id,
        region,
        puuid: summoner
            .get("puuid")
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .to_string(),
        profile_icon_id: summoner
            .get("profileIconId")
            .and_then(|value| value.as_i64())
            .filter(|id| *id > 0),
    }
}

fn normalize_participant(
    row: &Value,
    identities: &HashMap<i32, Value>,
    champions: &HashMap<i32, String>,
) -> Value {
    let stats = row.get("stats").unwrap_or(row);
    let participant_id = row
        .get("participantId")
        .and_then(|value| value.as_i64())
        .unwrap_or(0) as i32;
    let identity = identities.get(&participant_id);
    let player = identity
        .and_then(|value| value.get("player"))
        .unwrap_or(&Value::Null);
    let champion_id = row
        .get("championId")
        .and_then(|value| value.as_i64())
        .or_else(|| stats.get("championId").and_then(|value| value.as_i64()))
        .unwrap_or(0) as i32;
    let champion = champions
        .get(&champion_id)
        .cloned()
        .or_else(|| champion_key(champion_id).map(|name| name.to_string()))
        .or_else(|| {
            row.get("championName")
                .and_then(|value| value.as_str())
                .map(|name| name.to_string())
        })
        .unwrap_or_else(|| format!("Champion{champion_id}"));
    let lane = row
        .pointer("/timeline/lane")
        .and_then(|value| value.as_str())
        .or_else(|| row.get("teamPosition").and_then(|value| value.as_str()))
        .unwrap_or("");
    let role = row
        .pointer("/timeline/role")
        .and_then(|value| value.as_str())
        .or_else(|| row.get("role").and_then(|value| value.as_str()))
        .unwrap_or("");
    let mut participant = json!({
        "participantId": participant_id,
        "teamId": row.get("teamId").cloned().unwrap_or(json!(0)),
        "championId": champion_id,
        "championName": champion,
        "teamPosition": lcu_role(lane, role),
        "puuid": player.get("puuid").cloned().unwrap_or(json!("")),
        "riotIdGameName": player.get("gameName").cloned().or_else(|| player.get("summonerName").cloned()).unwrap_or(json!("")),
        "riotIdTagline": player.get("tagLine").cloned().unwrap_or(json!("")),
        "summonerName": player.get("summonerName").cloned().unwrap_or(json!("")),
        "win": stats.get("win").cloned().unwrap_or(json!(false)),
        "kills": stats.get("kills").cloned().unwrap_or(json!(0)),
        "deaths": stats.get("deaths").cloned().unwrap_or(json!(0)),
        "assists": stats.get("assists").cloned().unwrap_or(json!(0)),
        "totalMinionsKilled": stats.get("totalMinionsKilled").cloned().unwrap_or(json!(0)),
        "neutralMinionsKilled": stats.get("neutralMinionsKilled").cloned().unwrap_or(json!(0)),
        "goldEarned": stats.get("goldEarned").cloned().unwrap_or(json!(0)),
        "visionScore": stats.get("visionScore").cloned().unwrap_or(json!(0)),
        "totalDamageDealtToChampions": stats.get("totalDamageDealtToChampions").cloned().unwrap_or(json!(0)),
        "detectorWardsPlaced": stats.get("detectorWardsPlaced").cloned().unwrap_or(json!(0)),
        "visionWardsBoughtInGame": stats.get("visionWardsBoughtInGame").cloned().unwrap_or(json!(0)),
    });
    if let Some(obj) = participant.as_object_mut() {
        for slot in 0..7 {
            let key = format!("item{slot}");
            obj.insert(key.clone(), stats.get(&key).cloned().unwrap_or(json!(0)));
        }
    }
    participant
}

fn identity_map(game: &Value) -> HashMap<i32, Value> {
    let mut map = HashMap::new();
    if let Some(rows) = game
        .get("participantIdentities")
        .and_then(|value| value.as_array())
    {
        for row in rows {
            if let Some(id) = row.get("participantId").and_then(|value| value.as_i64()) {
                map.insert(id as i32, row.clone());
            }
        }
    }
    map
}

fn lcu_role(lane: &str, role: &str) -> String {
    let lane = lane.to_ascii_uppercase();
    let role = role.to_ascii_uppercase();
    match lane.as_str() {
        "MIDDLE" | "MID" => "MIDDLE".into(),
        "TOP" => "TOP".into(),
        "JUNGLE" => "JUNGLE".into(),
        "BOTTOM" | "BOT" if role.contains("SUPPORT") => "UTILITY".into(),
        "BOTTOM" | "BOT" => "BOTTOM".into(),
        _ if role.contains("SUPPORT") => "UTILITY".into(),
        _ if role == "DUO_CARRY" => "BOTTOM".into(),
        _ if !lane.is_empty() && lane != "NONE" => lane,
        _ => "MIDDLE".into(),
    }
}

fn games_from_history(history: &Value) -> Vec<Value> {
    if let Some(games) = history
        .pointer("/games/games")
        .and_then(|value| value.as_array())
    {
        return games.clone();
    }
    if let Some(games) = history.get("games").and_then(|value| value.as_array()) {
        return games.clone();
    }
    Vec::new()
}

fn participant_count(game: &Value) -> usize {
    game.get("participants")
        .and_then(|value| value.as_array())
        .map(|rows| rows.len())
        .or_else(|| {
            game.pointer("/info/participants")
                .and_then(|value| value.as_array())
                .map(|rows| rows.len())
        })
        .unwrap_or(0)
}

fn read_lockfile(path: &Path) -> Option<LcuCredentials> {
    let contents = fs::read_to_string(path).ok()?;
    let mut credentials = parse_lockfile(&contents)?;
    credentials.source = format!("lockfile {}", path.display());
    Some(credentials)
}

fn lockfile_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(dir) = env::var("LOL_LEAGUE_DIR") {
        paths.push(PathBuf::from(dir).join("lockfile"));
    }
    if cfg!(windows) {
        paths.push(PathBuf::from(r"C:\Riot Games\League of Legends\lockfile"));
        paths.push(PathBuf::from(r"D:\Riot Games\League of Legends\lockfile"));
        if let Ok(local) = env::var("LOCALAPPDATA") {
            paths.push(PathBuf::from(local).join(r"Riot Games\League of Legends\lockfile"));
        }
    } else {
        if let Ok(home) = env::var("HOME") {
            paths.push(PathBuf::from(&home).join("Riot Games/League of Legends/lockfile"));
            paths.push(
                PathBuf::from(home).join(".wine/drive_c/Riot Games/League of Legends/lockfile"),
            );
        }
    }
    paths
}

fn credentials_from_processes() -> Option<LcuCredentials> {
    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::All, true);
    for process in system.processes().values() {
        let name = process.name().to_string_lossy();
        if !name.eq_ignore_ascii_case("LeagueClientUx.exe")
            && !name.eq_ignore_ascii_case("LeagueClientUx")
            && !name.eq_ignore_ascii_case("LeagueClient.exe")
            && !name.eq_ignore_ascii_case("LeagueClient")
        {
            continue;
        }
        let command = process
            .cmd()
            .iter()
            .map(|part| part.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(mut credentials) = parse_process_command_line(&command) {
            credentials.source = "process".into();
            return Some(credentials);
        }
        if let Some(dir) = arg_value(&command, "install-directory") {
            if let Some(credentials) = read_lockfile(&PathBuf::from(dir).join("lockfile")) {
                return Some(credentials);
            }
        }
    }
    None
}

fn arg_value(command_line: &str, key: &str) -> Option<String> {
    let needle = format!("--{key}=");
    let start = command_line.find(&needle)? + needle.len();
    let rest = &command_line[start..];
    let value = if let Some(stripped) = rest.strip_prefix('"') {
        stripped.split('"').next().unwrap_or("").to_string()
    } else {
        rest.split_whitespace().next().unwrap_or("").to_string()
    };
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

fn region_label(region: &str) -> String {
    match region.to_ascii_uppercase().as_str() {
        "NA" | "NA1" => "North America".into(),
        "EUW" | "EUW1" => "EU West".into(),
        "EUNE" | "EUN1" => "EU Nordic & East".into(),
        "KR" => "Korea".into(),
        "BR" | "BR1" => "Brazil".into(),
        "LAN" | "LA1" => "LAN".into(),
        "LAS" | "LA2" => "LAS".into(),
        "OCE" | "OC1" => "Oceania".into(),
        "TR" | "TR1" => "Turkey".into(),
        "RU" => "Russia".into(),
        "JP" | "JP1" => "Japan".into(),
        other => other.to_string(),
    }
}

fn json_u64(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(|item| {
        item.as_u64()
            .or_else(|| item.as_i64().map(|num| num as u64))
            .or_else(|| item.as_str().and_then(|text| text.parse().ok()))
    })
}

fn sanitize_error(message: &str, password: &str) -> String {
    if password.is_empty() {
        return "League client request failed".into();
    }
    message.replace(password, "<redacted>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn fixture(name: &str) -> Value {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/lcu")
            .join(name);
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn lockfile_parser_reads_port_and_hides_password_in_debug() {
        let credentials = parse_lockfile("LeagueClient:4242:53111:fixture-secret:https").unwrap();
        assert_eq!(credentials.port, 53111);
        assert_eq!(credentials.protocol, "https");
        let debug = format!("{credentials:?}");
        assert!(!debug.contains("fixture-secret"));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn process_command_line_reads_port_and_token() {
        let line = r#""C:\Riot Games\League of Legends\LeagueClientUx.exe" --app-port=51234 --install-directory="C:\Riot Games\League of Legends" --remoting-auth-token=fixture-secret --region=NA"#;
        let credentials = parse_process_command_line(line).unwrap();
        assert_eq!(credentials.port, 51234);
        assert_eq!(credentials.source, "process");
        assert!(!format!("{credentials:?}").contains("fixture-secret"));
    }

    #[test]
    fn converts_recorded_lcu_game_into_the_local_player_record() {
        let game = fixture("game.json");
        let timeline = fixture("timeline.json");
        let player = LocalPlayer {
            riot_id: "Kowaii#NA1".into(),
            region: "North America".into(),
            puuid: "puuid-kowaii".into(),
            profile_icon_id: None,
        };
        let record =
            record_from_lcu_game(&game, Some(&timeline), &player, &HashMap::new()).unwrap();
        assert_eq!(record.champion, "Ahri");
        assert_eq!(record.opponent, "Syndra");
        assert_eq!(record.role, "Mid lane");
        assert_eq!(record.kills, 8);
        assert_eq!(record.deaths, 3);
        assert_eq!(record.assists, 11);
        assert_eq!(record.cs, 241);
        assert!(record.won);
        assert_eq!(record.cs_at_10, Some(78));
        assert_eq!(record.death_minutes.len(), 3);
        assert_eq!(record.enemies.len(), 1);
        assert_eq!(record.enemies[0].champion, "Syndra");
        assert_eq!(record.enemies[0].cs, 210);
        assert_eq!(record.kill_events.len(), 1);
        assert_eq!(record.death_events.len(), 3);
        assert_eq!(record.kill_events[0].x, Some(7005.0));
        assert_eq!(record.death_events[0].y, Some(7460.0));
    }

    #[test]
    fn missing_lockfile_does_not_parse() {
        assert!(parse_lockfile("").is_none());
        assert!(read_lockfile(Path::new("/tmp/lol-assist-missing-lockfile")).is_none());
    }

    #[tokio::test]
    async fn failed_request_rediscovers_the_current_lockfile_and_retries() {
        let _guard = LOCKFILE_ENV.lock().unwrap();
        let dead_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let dead_port = dead_listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in dead_listener.incoming() {
                drop(stream);
            }
        });
        let dead_client = LcuClient::connect(LcuCredentials {
            port: dead_port,
            protocol: "http".into(),
            password: "fixture-secret".into(),
            source: "test".into(),
        })
        .unwrap();
        let failed = dead_client.snapshot().await.unwrap_err().to_string();
        assert!(failed.contains(&dead_port.to_string()));
        assert!(!failed.contains("fixture-secret"));

        let live = TcpListener::bind("127.0.0.1:0").unwrap();
        let live_port = live.local_addr().unwrap().port();
        thread::spawn(move || serve_fixtures(live));
        let lockfile = std::env::temp_dir().join(format!(
            "lol-assist-lockfile-{}-{}",
            std::process::id(),
            live_port
        ));
        fs::write(
            &lockfile,
            format!("LeagueClient:1:{live_port}:fixture-secret:http"),
        )
        .unwrap();
        unsafe {
            env::set_var("LOL_ASSIST_LCU_LOCKFILE", &lockfile);
        }

        let retry_client = LcuClient::connect(LcuCredentials {
            port: dead_port,
            protocol: "http".into(),
            password: "fixture-secret".into(),
            source: "test".into(),
        })
        .unwrap();
        let (fresh, snapshot) = snapshot_retrying(retry_client).await.unwrap();
        assert_eq!(fresh.port(), live_port);
        assert_eq!(snapshot.player.riot_id, "Kowaii#NA1");
        assert_eq!(snapshot.games.len(), 1);

        let dead_again = LcuClient::connect(LcuCredentials {
            port: dead_port,
            protocol: "http".into(),
            password: "fixture-secret".into(),
            source: "test".into(),
        })
        .unwrap();
        let (fresh, phase) = phase_retrying(Some(dead_again)).await.unwrap().unwrap();
        assert_eq!(fresh.port(), live_port);
        assert_eq!(phase, "None");

        unsafe {
            env::remove_var("LOL_ASSIST_LCU_LOCKFILE");
        }
        let _ = fs::remove_file(lockfile);
    }

    static LOCKFILE_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[tokio::test]
    async fn identity_snapshot_reads_the_signed_in_player_without_match_history() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || serve_identity_without_history(listener));
        let client = LcuClient::connect(LcuCredentials {
            port,
            protocol: "http".into(),
            password: "fixture-secret".into(),
            source: "test".into(),
        })
        .unwrap();
        let (player, phase) = identity_snapshot(&client).await.unwrap();
        assert_eq!(player.riot_id, "grow everyday#NA1");
        assert_eq!(player.region, "North America");
        assert_eq!(phase, "Unknown");
        assert!(client.snapshot().await.is_err());
    }

    #[tokio::test]
    async fn signed_in_player_is_read_when_match_history_fails() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || serve_identity_without_history(listener));
        let client = LcuClient::connect(LcuCredentials {
            port,
            protocol: "http".into(),
            password: "fixture-secret".into(),
            source: "test".into(),
        })
        .unwrap();
        let player = client.current_player().await.unwrap();
        assert_eq!(player.riot_id, "grow everyday#NA1");
        assert_eq!(player.region, "North America");
        assert_eq!(
            client.known_region().await.as_deref(),
            Some("North America")
        );
        assert!(client.snapshot().await.is_err());
    }

    #[tokio::test]
    async fn mock_client_loads_signed_in_player_games() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || serve_fixtures(listener));
        let client = LcuClient::connect(LcuCredentials {
            port,
            protocol: "http".into(),
            password: "fixture-secret".into(),
            source: "test".into(),
        })
        .unwrap();
        let snapshot = client.snapshot().await.unwrap();
        assert_eq!(snapshot.player.riot_id, "Kowaii#NA1");
        assert_eq!(snapshot.player.puuid, "puuid-kowaii");
        assert_eq!(snapshot.player.profile_icon_id, Some(29));
        assert_eq!(snapshot.games.len(), 1);
        assert_eq!(snapshot.games[0].champion, "Ahri");
        assert_eq!(snapshot.games[0].kda_tuple(), (8, 3, 11));
    }

    #[tokio::test]
    async fn snapshot_loads_twenty_games_when_history_is_paged() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || serve_paged_history(listener, 50));
        let client = LcuClient::connect(LcuCredentials {
            port,
            protocol: "http".into(),
            password: "fixture-secret".into(),
            source: "test".into(),
        })
        .unwrap();
        let snapshot = client.snapshot().await.unwrap();
        assert_eq!(snapshot.games.len(), 20);

        let last10 = crate::coach::trends_view(&snapshot.games, &[], 10);
        let last20 = crate::coach::trends_view(&snapshot.games, &[], 20);
        let requested50 = crate::coach::trends_view(&snapshot.games, &[], 50);
        assert_eq!(last10.games.len(), 10);
        assert_eq!(last20.games.len(), 20);
        assert_eq!(requested50.range, 20);
        assert_eq!(requested50.games.len(), 20);
        assert_ne!(last10.subtitle, last20.subtitle);
        assert_ne!(last10.cards[0].value, last20.cards[0].value);
    }

    impl GameRecord {
        fn kda_tuple(&self) -> (i32, i32, i32) {
            (self.kills, self.deaths, self.assists)
        }
    }

    fn serve_fixtures(listener: TcpListener) {
        for _ in 0..12 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]);
            if !request.contains("Basic ") {
                let _ = stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n");
                continue;
            }
            let body = if request.contains("/lol-summoner/v1/current-summoner") {
                fs::read_to_string(fixture_path("current-summoner.json")).unwrap()
            } else if request.contains("/riotclient/region-locale") {
                r#"{"region":"NA","locale":"en_US"}"#.into()
            } else if request.contains("/lol-gameflow/v1/gameflow-phase") {
                "\"None\"".into()
            } else if request.contains("/lol-game-data/assets/v1/champion-summary.json") {
                fs::read_to_string(fixture_path("champion-summary.json")).unwrap()
            } else if request.contains("/matches?") {
                fs::read_to_string(fixture_path("match-history.json")).unwrap()
            } else if request.contains("/game-timelines/") {
                fs::read_to_string(fixture_path("timeline.json")).unwrap()
            } else if request.contains("/lol-match-history/v1/games/") {
                fs::read_to_string(fixture_path("game.json")).unwrap()
            } else {
                "{}".into()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    }

    fn serve_paged_history(listener: TcpListener, total: usize) {
        for _ in 0..240 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]);
            if !request.contains("Basic ") {
                let _ = stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n");
                continue;
            }
            let body = if request.contains("/lol-summoner/v1/current-summoner") {
                fs::read_to_string(fixture_path("current-summoner.json")).unwrap()
            } else if request.contains("/riotclient/region-locale") {
                r#"{"region":"NA","locale":"en_US"}"#.into()
            } else if request.contains("/lol-gameflow/v1/gameflow-phase") {
                "\"None\"".into()
            } else if request.contains("/lol-game-data/assets/v1/champion-summary.json") {
                fs::read_to_string(fixture_path("champion-summary.json")).unwrap()
            } else if request.contains("/matches?") {
                paged_history_body(&request, total)
            } else if request.contains("/game-timelines/") {
                fs::read_to_string(fixture_path("timeline.json")).unwrap()
            } else if request.contains("/lol-match-history/v1/games/") {
                paged_game_body(&request)
            } else {
                "{}".into()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    }

    fn paged_history_body(request: &str, total: usize) -> String {
        let begin = query_u32(request, "begIndex") as usize;
        // The League client commonly returns at most 20 games per page.
        let end = (begin + 20).min(total);
        let games: Vec<Value> = (begin..end)
            .map(|index| paged_game_summary(index))
            .collect();
        json!({
            "accountId": 1001,
            "games": {
                "gameCount": games.len(),
                "gameIndexBegin": begin,
                "gameIndexEnd": end,
                "games": games,
            }
        })
        .to_string()
    }

    fn paged_game_summary(index: usize) -> Value {
        let mut game = fixture("game.json");
        let game_id = 1000 + index as u64;
        game["gameId"] = json!(game_id);
        game["gameCreation"] = json!(1_798_340_000_000i64 - (index as i64) * 3_600_000);
        if index >= 10 {
            game["participants"][0]["stats"]["win"] = json!(false);
            game["participants"][0]["stats"]["kills"] = json!(2);
            game["participants"][0]["stats"]["deaths"] = json!(8);
            game["participants"][0]["stats"]["totalMinionsKilled"] = json!(120);
            game["participants"][0]["stats"]["goldEarned"] = json!(9000);
            game["participants"][0]["stats"]["visionScore"] = json!(8);
        }
        game
    }

    fn paged_game_body(request: &str) -> String {
        let game_id = request
            .split("/lol-match-history/v1/games/")
            .nth(1)
            .and_then(|rest| rest.split(|ch: char| !ch.is_ascii_digit()).next())
            .and_then(|text| text.parse::<u64>().ok())
            .unwrap_or(1000);
        let index = game_id.saturating_sub(1000) as usize;
        paged_game_summary(index).to_string()
    }

    fn query_u32(request: &str, key: &str) -> u32 {
        let needle = format!("{key}=");
        request
            .split(&needle)
            .nth(1)
            .and_then(|rest| rest.split(|ch: char| !ch.is_ascii_digit()).next())
            .and_then(|text| text.parse().ok())
            .unwrap_or(0)
    }

    fn serve_identity_without_history(listener: TcpListener) {
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]);
            if request.contains("/lol-summoner/v1/current-summoner") {
                let body = r#"{"gameName":"grow everyday","tagLine":"NA1","puuid":"puuid-local"}"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            } else if request.contains("/riotclient/region-locale") {
                let body = r#"{"region":"NA","locale":"en_US"}"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            } else {
                let _ = stream.write_all(
                    b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        }
    }

    fn fixture_path(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/lcu")
            .join(name)
    }
}
