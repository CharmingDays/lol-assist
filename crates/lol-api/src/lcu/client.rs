use crate::availability::Availability;
use crate::error::{ApiError, Result};
use crate::lcu::discover::discover;
use crate::lcu::lockfile::LcuCredentials;
use crate::lcu::models::*;
use crate::secret::Secret;
use async_trait::async_trait;
use reqwest::{Client, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const LCU_USER: &str = "riot";

#[async_trait]
pub trait LcuTransport: Send + Sync {
    async fn get_json(&self, path: &str) -> Result<Value>;
}

pub struct ReqwestLcuTransport {
    client: Client,
    base: String,
    password: Secret,
}

impl ReqwestLcuTransport {
    pub fn new(creds: &LcuCredentials) -> Result<Self> {
        let client = Client::builder()
            .danger_accept_invalid_certs(true)
            .timeout(Duration::from_secs(8))
            .https_only(creds.protocol == "https")
            .build()
            .map_err(|_| ApiError::Transport)?;
        Ok(Self {
            client,
            base: format!("{}://127.0.0.1:{}", creds.protocol, creds.port),
            password: creds.password.clone(),
        })
    }
}

#[async_trait]
impl LcuTransport for ReqwestLcuTransport {
    async fn get_json(&self, path: &str) -> Result<Value> {
        let url = format!("{}{}", self.base, path);
        let response = self
            .client
            .get(&url)
            .basic_auth(LCU_USER, Some(self.password.expose()))
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|_| ApiError::LcuUnavailable {
                detail: "League client did not accept a local API connection".into(),
            })?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(ApiError::Http {
                status: status.as_u16(),
                detail: "League client rejected local API authentication".into(),
            });
        }
        if !status.is_success() {
            return Err(ApiError::Http {
                status: status.as_u16(),
                detail: format!("League client request failed for {path}"),
            });
        }
        response.json::<Value>().await.map_err(|_| ApiError::Parse)
    }
}

#[derive(Clone)]
pub struct LcuClient {
    transport: Arc<dyn LcuTransport>,
}

impl LcuClient {
    pub fn from_transport(transport: Arc<dyn LcuTransport>) -> Self {
        Self { transport }
    }

    pub fn connect(creds: &LcuCredentials) -> Result<Self> {
        Ok(Self::from_transport(Arc::new(ReqwestLcuTransport::new(
            creds,
        )?)))
    }

    pub fn connect_running() -> Result<Self> {
        let creds = discover()?;
        Self::connect(&creds)
    }

    pub async fn probe() -> Availability {
        match Self::connect_running() {
            Ok(client) => match client.current_summoner().await {
                Ok(_) => Availability::Ready,
                Err(ApiError::LcuUnavailable { detail }) => {
                    Availability::unavailable("client_not_running", detail)
                }
                Err(err) => Availability::unavailable("lcu_request_failed", err.to_string()),
            },
            Err(ApiError::LcuUnavailable { detail }) => {
                Availability::unavailable("client_not_running", detail)
            }
            Err(err) => Availability::unavailable("client_not_running", err.to_string()),
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let value = self.transport.get_json(path).await?;
        serde_json::from_value(value).map_err(|_| ApiError::Parse)
    }

    pub async fn current_summoner(&self) -> Result<CurrentSummoner> {
        self.get("/lol-summoner/v1/current-summoner").await
    }

    pub async fn region_locale(&self) -> Result<RegionLocale> {
        self.get("/riotclient/region-locale").await
    }

    pub async fn match_history(&self, begin: u32, end: u32) -> Result<MatchHistory> {
        let path = format!(
            "/lol-match-history/v1/products/lol/current-summoner/matches?begIndex={begin}&endIndex={end}"
        );
        self.get(&path).await
    }

    pub async fn match_history_for_puuid(
        &self,
        puuid: &str,
        begin: u32,
        end: u32,
    ) -> Result<MatchHistory> {
        let path = format!(
            "/lol-match-history/v1/products/lol/{puuid}/matches?begIndex={begin}&endIndex={end}"
        );
        self.get(&path).await
    }

    /// The League client returns 20 games per match-history page by default.
    /// Walk the index window until `limit` games are collected.
    async fn recent_match_history(&self, puuid: &str, limit: u32) -> Result<MatchHistory> {
        const PAGE: u32 = 20;
        let mut combined = MatchHistory::default();
        let mut seen = std::collections::HashSet::new();
        let mut begin = 0u32;
        while (combined.games.games.len() as u32) < limit {
            let remaining = limit - combined.games.games.len() as u32;
            let page_len = remaining.min(PAGE);
            let end = begin + page_len;
            let history = if puuid.is_empty() {
                self.match_history(begin, end).await?
            } else {
                match self.match_history_for_puuid(puuid, begin, end).await {
                    Ok(history) => history,
                    Err(_) => self.match_history(begin, end).await?,
                }
            };
            if combined.platform_id.is_empty() {
                combined.platform_id = history.platform_id.clone();
                combined.account_id = history.account_id;
            }
            if history.games.games.is_empty() {
                break;
            }
            let mut added = 0u32;
            for game in history.games.games {
                if game.game_id == 0 || !seen.insert(game.game_id) {
                    continue;
                }
                combined.games.games.push(game);
                added += 1;
                if added >= page_len || combined.games.games.len() as u32 >= limit {
                    break;
                }
            }
            combined.games.game_count = combined.games.games.len() as i64;
            if added == 0 || added < page_len {
                break;
            }
            begin += page_len;
        }
        Ok(combined)
    }

    pub async fn game(&self, game_id: u64) -> Result<LcuGame> {
        self.get(&format!("/lol-match-history/v1/games/{game_id}"))
            .await
    }

    pub async fn timeline(&self, game_id: u64) -> Result<LcuTimeline> {
        self.get(&format!("/lol-match-history/v1/game-timelines/{game_id}"))
            .await
    }

    pub async fn champion_summary(&self) -> Result<Vec<ChampionSummary>> {
        self.get("/lol-game-data/assets/v1/champion-summary.json")
            .await
    }

    pub async fn gameflow_phase(&self) -> Result<String> {
        self.get("/lol-gameflow/v1/gameflow-phase").await
    }

    pub async fn current_ranked_stats(&self) -> Result<Value> {
        self.transport
            .get_json("/lol-ranked/v1/current-ranked-stats")
            .await
    }

    pub async fn local_identity(&self) -> Result<LocalPlayerIdentity> {
        let summoner = self.current_summoner().await?;
        let locale = self.region_locale().await.unwrap_or_default();
        Ok(LocalPlayerIdentity {
            riot_id: summoner.riot_id(),
            game_name: summoner.game_name,
            tag_line: summoner.tag_line,
            puuid: summoner.puuid,
            summoner_id: summoner.summoner_id,
            account_id: summoner.account_id,
            summoner_level: summoner.summoner_level,
            region: locale.region,
            platform_id: String::new(),
        })
    }

    pub async fn local_player_snapshot(
        &self,
        match_count: u32,
        include_details: bool,
    ) -> Result<LocalPlayerSnapshot> {
        let mut identity = self.local_identity().await?;
        let history = self
            .recent_match_history(&identity.puuid, match_count.max(1))
            .await?;
        if identity.platform_id.is_empty() {
            identity.platform_id = history.platform_id.clone();
        }
        let champions = self
            .champion_summary()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|row| (row.id, row.name))
            .collect::<HashMap<_, _>>();

        let mut matches = Vec::new();
        let mut details = Vec::new();
        for game in history.games.games.iter().take(match_count as usize) {
            if let Some(summary) = summarize_game(game, &identity.puuid, &champions) {
                matches.push(summary);
            }
            if include_details {
                let detail_game = match self.game(game.game_id).await {
                    Ok(full) => full,
                    Err(_) => game.clone(),
                };
                let timeline = self.timeline(game.game_id).await.ok();
                details.push(LocalGameDetail {
                    game: detail_game,
                    timeline,
                });
            }
        }
        Ok(LocalPlayerSnapshot {
            identity,
            matches,
            details,
        })
    }
}

pub fn riot_match_id(platform_id: &str, game_id: u64) -> String {
    if platform_id.is_empty() {
        game_id.to_string()
    } else {
        format!("{platform_id}_{game_id}")
    }
}

fn summarize_game(
    game: &LcuGame,
    puuid: &str,
    champions: &HashMap<i64, String>,
) -> Option<LocalMatchSummary> {
    let participant_id = game.participant_identities.iter().find_map(|identity| {
        if !puuid.is_empty() && identity.player.puuid == puuid {
            Some(identity.participant_id)
        } else {
            None
        }
    });
    let participant = participant_id
        .and_then(|id| {
            game.participants
                .iter()
                .find(|participant| participant.participant_id == id)
        })
        .or_else(|| game.participants.first())?;
    Some(LocalMatchSummary {
        game_id: game.game_id,
        match_id: riot_match_id(&game.platform_id, game.game_id),
        queue_id: game.queue_id,
        champion_id: participant.champion_id,
        champion_name: champions.get(&participant.champion_id).cloned(),
        win: participant.stats.win,
        kills: participant.stats.kills,
        deaths: participant.stats.deaths,
        assists: participant.stats.assists,
        game_creation: game.game_creation,
        game_duration: game.game_duration,
        lane: participant.timeline.lane.clone(),
        role: participant.timeline.role.clone(),
    })
}
