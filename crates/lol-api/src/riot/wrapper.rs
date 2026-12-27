use crate::availability::Availability;
use crate::error::{ApiError, Result};
use crate::riot::client::RiotClient;
use crate::riot::models::*;
use crate::riot::routing::Platform;
use crate::split_riot_id;
use serde::{Deserialize, Serialize};

/// Agent-facing Riot Games League of Legends API wrapper.
///
/// Other coding agents should call this type, or the `riot-api` CLI, instead of
/// talking to `*.api.riotgames.com` directly. The wrapper reads the key from
/// the environment, enforces rate limits, and never prints the key.
#[derive(Clone)]
pub struct RiotApi {
    client: RiotClient,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerLookup {
    pub riot_id: String,
    pub account: AccountDto,
    pub summoner: SummonerDto,
    pub league: Vec<LeagueEntryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerMatchBundle {
    pub riot_id: Option<String>,
    pub puuid: String,
    pub match_ids: Vec<String>,
    pub matches: Vec<MatchV5>,
    pub timelines: Vec<TimelineV5>,
}

impl RiotApi {
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            client: RiotClient::from_env()?,
        })
    }

    pub fn from_env_for_region(region: &str) -> Result<Self> {
        let key = crate::riot::api_key_from_env().ok_or(ApiError::RiotKeyMissing)?;
        Ok(Self {
            client: RiotClient::new(key, Platform::parse(region)?)?,
        })
    }

    pub fn from_client(client: RiotClient) -> Self {
        Self { client }
    }

    pub fn availability() -> Availability {
        RiotClient::availability_from_env()
    }

    pub fn client(&self) -> &RiotClient {
        &self.client
    }

    pub fn platform_id(&self) -> &'static str {
        self.client.platform().id()
    }

    pub async fn account_by_riot_id(&self, game_name: &str, tag_line: &str) -> Result<AccountDto> {
        self.client.account_by_riot_id(game_name, tag_line).await
    }

    pub async fn account_by_puuid(&self, puuid: &str) -> Result<AccountDto> {
        self.client.account_by_puuid(puuid).await
    }

    pub async fn summoner_by_puuid(&self, puuid: &str) -> Result<SummonerDto> {
        self.client.summoner_by_puuid(puuid).await
    }

    pub async fn summoner_by_id(&self, summoner_id: &str) -> Result<SummonerDto> {
        self.client.summoner_by_id(summoner_id).await
    }

    pub async fn league_by_puuid(&self, puuid: &str) -> Result<Vec<LeagueEntryDto>> {
        self.client.league_entries_by_puuid(puuid).await
    }

    pub async fn league_by_summoner(&self, summoner_id: &str) -> Result<Vec<LeagueEntryDto>> {
        self.client.league_entries_by_summoner(summoner_id).await
    }

    pub async fn challenger_league(&self, queue: &str) -> Result<LeagueListDto> {
        self.client.challenger_league(queue).await
    }

    pub async fn grandmaster_league(&self, queue: &str) -> Result<LeagueListDto> {
        self.client.grandmaster_league(queue).await
    }

    pub async fn master_league(&self, queue: &str) -> Result<LeagueListDto> {
        self.client.master_league(queue).await
    }

    pub async fn league_entries(
        &self,
        queue: &str,
        tier: &str,
        division: &str,
        page: u32,
    ) -> Result<Vec<LeagueEntryDto>> {
        self.client
            .league_entries(queue, tier, division, page)
            .await
    }

    pub async fn apex_league(&self, queue: &str, tier: &str) -> Result<LeagueListDto> {
        match tier.to_ascii_uppercase().as_str() {
            "CHALLENGER" => self.challenger_league(queue).await,
            "GRANDMASTER" => self.grandmaster_league(queue).await,
            "MASTER" => self.master_league(queue).await,
            other => Err(ApiError::message(format!("{other} is not an apex tier"))),
        }
    }

    pub async fn match_ids(&self, puuid: &str, query: &MatchQuery) -> Result<Vec<String>> {
        self.client.match_ids(puuid, query).await
    }

    pub async fn match_by_id(&self, match_id: &str) -> Result<MatchV5> {
        self.client.match_by_id(match_id).await
    }

    pub async fn timeline_by_id(&self, match_id: &str) -> Result<TimelineV5> {
        self.client.timeline_by_id(match_id).await
    }

    pub async fn lookup_riot_id(&self, riot_id: &str) -> Result<PlayerLookup> {
        let (game_name, tag_line) = split_riot_id(riot_id)?;
        let account = self.account_by_riot_id(&game_name, &tag_line).await?;
        let summoner = self.summoner_by_puuid(&account.puuid).await?;
        let league = self
            .league_by_puuid(&account.puuid)
            .await
            .unwrap_or_default();
        Ok(PlayerLookup {
            riot_id: account.riot_id(),
            account,
            summoner,
            league,
        })
    }

    pub async fn player_matches(
        &self,
        puuid: &str,
        query: &MatchQuery,
        include_details: bool,
        include_timelines: bool,
    ) -> Result<PlayerMatchBundle> {
        let match_ids = self.match_ids(puuid, query).await?;
        let mut matches = Vec::new();
        let mut timelines = Vec::new();
        if include_details || include_timelines {
            for match_id in &match_ids {
                if include_details {
                    matches.push(self.match_by_id(match_id).await?);
                }
                if include_timelines {
                    timelines.push(self.timeline_by_id(match_id).await?);
                }
            }
        }
        Ok(PlayerMatchBundle {
            riot_id: None,
            puuid: puuid.to_string(),
            match_ids,
            matches,
            timelines,
        })
    }

    pub async fn player_matches_by_riot_id(
        &self,
        riot_id: &str,
        query: &MatchQuery,
        include_details: bool,
        include_timelines: bool,
    ) -> Result<PlayerMatchBundle> {
        let lookup = self.lookup_riot_id(riot_id).await?;
        let mut bundle = self
            .player_matches(
                &lookup.account.puuid,
                query,
                include_details,
                include_timelines,
            )
            .await?;
        bundle.riot_id = Some(lookup.riot_id);
        Ok(bundle)
    }

    pub async fn challenger_sample(&self, fetch: &ChallengerFetch) -> Result<ChallengerDataset> {
        self.client.challenger_player_matches(fetch).await
    }
}
