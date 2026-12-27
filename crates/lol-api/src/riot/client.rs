use crate::availability::Availability;
use crate::error::{ApiError, Result};
use crate::riot::models::*;
use crate::riot::rate_limit::{parse_retry_after, RateLimitConfig, RateLimiter};
use crate::riot::routing::{platform_from_env, Platform, RegionalRoute};
use crate::secret::Secret;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

const RIOT_PATH: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');
use reqwest::{Client, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

const MAX_RETRIES: usize = 4;

#[derive(Clone)]
pub struct RiotClient {
    http: Client,
    api_key: Secret,
    platform: Platform,
    regional: RegionalRoute,
    platform_base: String,
    regional_base: String,
    limiter: Arc<RateLimiter>,
}

impl RiotClient {
    pub fn from_env() -> Result<Self> {
        let key = api_key_from_env().ok_or(ApiError::RiotKeyMissing)?;
        Self::new(key, platform_from_env())
    }

    pub fn new(api_key: Secret, platform: Platform) -> Result<Self> {
        if api_key.is_empty() {
            return Err(ApiError::RiotKeyMissing);
        }
        let http = Client::builder()
            .timeout(Duration::from_secs(12))
            .https_only(true)
            .build()
            .map_err(|_| ApiError::Transport)?;
        let regional = platform.regional();
        Ok(Self {
            http,
            api_key,
            platform,
            regional,
            platform_base: format!("https://{}", platform.host()),
            regional_base: format!("https://{}", regional.host()),
            limiter: Arc::new(RateLimiter::new(RateLimitConfig::default())),
        })
    }

    pub fn with_bases(
        api_key: Secret,
        platform: Platform,
        platform_base: impl Into<String>,
        regional_base: impl Into<String>,
        limits: RateLimitConfig,
    ) -> Result<Self> {
        let mut client = Self::new(api_key, platform)?;
        client.platform_base = platform_base.into();
        client.regional_base = regional_base.into();
        client.limiter = Arc::new(RateLimiter::new(limits));
        client.http = Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| ApiError::Transport)?;
        Ok(client)
    }

    pub fn availability_from_env() -> Availability {
        match api_key_from_env() {
            Some(_) => Availability::Ready,
            None => Availability::unavailable(
                "missing_api_key",
                "Set RIOT_API, or RIOT_API_KEY if RIOT_API is empty, to call the Riot Games API.",
            ),
        }
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    pub fn regional(&self) -> RegionalRoute {
        self.regional
    }

    pub async fn account_by_riot_id(&self, game_name: &str, tag_line: &str) -> Result<AccountDto> {
        let path = format!(
            "/riot/account/v1/accounts/by-riot-id/{}/{}",
            encode(game_name),
            encode(tag_line)
        );
        self.get_regional(&path).await
    }

    pub async fn account_by_puuid(&self, puuid: &str) -> Result<AccountDto> {
        self.get_regional(&format!(
            "/riot/account/v1/accounts/by-puuid/{}",
            encode(puuid)
        ))
        .await
    }

    pub async fn summoner_by_puuid(&self, puuid: &str) -> Result<SummonerDto> {
        self.get_platform(&format!(
            "/lol/summoner/v4/summoners/by-puuid/{}",
            encode(puuid)
        ))
        .await
    }

    pub async fn summoner_by_id(&self, summoner_id: &str) -> Result<SummonerDto> {
        self.get_platform(&format!(
            "/lol/summoner/v4/summoners/{}",
            encode(summoner_id)
        ))
        .await
    }

    pub async fn league_entries_by_puuid(&self, puuid: &str) -> Result<Vec<LeagueEntryDto>> {
        self.get_platform(&format!(
            "/lol/league/v4/entries/by-puuid/{}",
            encode(puuid)
        ))
        .await
    }

    pub async fn league_entries_by_summoner(
        &self,
        summoner_id: &str,
    ) -> Result<Vec<LeagueEntryDto>> {
        self.get_platform(&format!(
            "/lol/league/v4/entries/by-summoner/{}",
            encode(summoner_id)
        ))
        .await
    }

    pub async fn challenger_league(&self, queue: &str) -> Result<LeagueListDto> {
        self.get_platform(&format!(
            "/lol/league/v4/challengerleagues/by-queue/{}",
            encode(queue)
        ))
        .await
    }

    pub async fn grandmaster_league(&self, queue: &str) -> Result<LeagueListDto> {
        self.get_platform(&format!(
            "/lol/league/v4/grandmasterleagues/by-queue/{}",
            encode(queue)
        ))
        .await
    }

    pub async fn master_league(&self, queue: &str) -> Result<LeagueListDto> {
        self.get_platform(&format!(
            "/lol/league/v4/masterleagues/by-queue/{}",
            encode(queue)
        ))
        .await
    }

    pub async fn league_entries(
        &self,
        queue: &str,
        tier: &str,
        division: &str,
        page: u32,
    ) -> Result<Vec<LeagueEntryDto>> {
        self.get_platform(&format!(
            "/lol/league/v4/entries/{}/{}/{}?page={}",
            encode(queue),
            encode(tier),
            encode(division),
            page.max(1)
        ))
        .await
    }

    pub async fn match_ids(&self, puuid: &str, query: &MatchQuery) -> Result<Vec<String>> {
        let mut path = format!(
            "/lol/match/v5/matches/by-puuid/{}/ids?start={}&count={}",
            encode(puuid),
            query.start,
            query.count.clamp(1, 100)
        );
        if let Some(queue) = query.queue {
            path.push_str(&format!("&queue={queue}"));
        }
        if let Some(match_type) = &query.match_type {
            path.push_str(&format!("&type={}", encode(match_type)));
        }
        self.get_regional(&path).await
    }

    pub async fn match_by_id(&self, match_id: &str) -> Result<MatchV5> {
        self.get_regional(&format!("/lol/match/v5/matches/{}", encode(match_id)))
            .await
    }

    pub async fn timeline_by_id(&self, match_id: &str) -> Result<TimelineV5> {
        self.get_regional(&format!(
            "/lol/match/v5/matches/{}/timeline",
            encode(match_id)
        ))
        .await
    }

    pub async fn matches_with_timelines(
        &self,
        puuid: &str,
        query: &MatchQuery,
        include_timelines: bool,
    ) -> Result<(Vec<MatchV5>, Vec<TimelineV5>)> {
        let ids = self.match_ids(puuid, query).await?;
        let mut matches = Vec::new();
        let mut timelines = Vec::new();
        for match_id in ids {
            matches.push(self.match_by_id(&match_id).await?);
            if include_timelines {
                timelines.push(self.timeline_by_id(&match_id).await?);
            }
        }
        Ok((matches, timelines))
    }

    pub async fn challenger_player_matches(
        &self,
        fetch: &ChallengerFetch,
    ) -> Result<ChallengerDataset> {
        let league = self.challenger_league(&fetch.queue).await?;
        let mut entries = league.entries.clone();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.league_points));
        let mut players = Vec::new();
        for entry in entries.into_iter().take(fetch.max_players) {
            let puuid = self.resolve_entry_puuid(&entry).await?;
            if puuid.is_empty() {
                continue;
            }
            let query = MatchQuery {
                start: 0,
                count: fetch.matches_per_player as u32,
                queue: fetch.ranked_queue_id,
                match_type: Some("ranked".into()),
            };
            let ids = self.match_ids(&puuid, &query).await?;
            let mut matches = Vec::new();
            let mut timelines = Vec::new();
            for match_id in &ids {
                matches.push(self.match_by_id(match_id).await?);
                if fetch.include_timelines {
                    timelines.push(self.timeline_by_id(match_id).await?);
                }
            }
            players.push(ChallengerPlayerMatches {
                puuid,
                summoner_id: entry.summoner_id,
                league_points: entry.league_points,
                match_ids: ids,
                matches,
                timelines,
            });
        }
        Ok(ChallengerDataset {
            platform_id: self.platform.id().into(),
            queue: fetch.queue.clone(),
            league,
            players,
        })
    }

    async fn resolve_entry_puuid(&self, entry: &LeagueEntryDto) -> Result<String> {
        if !entry.puuid.is_empty() {
            return Ok(entry.puuid.clone());
        }
        if !entry.summoner_id.is_empty() {
            let summoner = self.summoner_by_id(&entry.summoner_id).await?;
            return Ok(summoner.puuid);
        }
        Ok(String::new())
    }

    async fn get_regional<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.get(&self.regional_base, path).await
    }

    async fn get_platform<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.get(&self.platform_base, path).await
    }

    async fn get<T: DeserializeOwned>(&self, base: &str, path: &str) -> Result<T> {
        let value = self.get_json(base, path).await?;
        serde_json::from_value(value).map_err(|_| ApiError::Parse)
    }

    async fn get_json(&self, base: &str, path: &str) -> Result<Value> {
        let url = format!("{base}{path}");
        let mut attempt = 0;
        loop {
            self.limiter.acquire().await;
            let response = self
                .http
                .get(&url)
                .header("X-Riot-Token", self.api_key.expose())
                .header("Accept", "application/json")
                .send()
                .await
                .map_err(|_| ApiError::Transport)?;
            let status = response.status();
            if status == StatusCode::TOO_MANY_REQUESTS {
                let retry_after = parse_retry_after(
                    response
                        .headers()
                        .get("Retry-After")
                        .and_then(|value| value.to_str().ok()),
                );
                if attempt + 1 >= MAX_RETRIES {
                    return Err(ApiError::RateLimited {
                        retry_after_secs: retry_after,
                    });
                }
                attempt += 1;
                self.limiter.wait_retry_after(retry_after).await;
                continue;
            }
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(ApiError::Http {
                    status: status.as_u16(),
                    detail: "Riot API rejected the request".into(),
                });
            }
            if status == StatusCode::NOT_FOUND {
                return Err(ApiError::Http {
                    status: 404,
                    detail: "Riot API resource was not found".into(),
                });
            }
            if !status.is_success() {
                return Err(ApiError::Http {
                    status: status.as_u16(),
                    detail: "Riot API request failed".into(),
                });
            }
            return response.json::<Value>().await.map_err(|_| ApiError::Parse);
        }
    }
}

pub fn api_key_from_env() -> Option<Secret> {
    for name in ["RIOT_API", "RIOT_API_KEY"] {
        if let Ok(value) = std::env::var(name) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(Secret::new(trimmed));
            }
        }
    }
    None
}

fn encode(value: &str) -> String {
    utf8_percent_encode(value, RIOT_PATH).to_string()
}
