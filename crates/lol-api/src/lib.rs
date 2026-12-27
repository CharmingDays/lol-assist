//! Shared League of Legends API layer for lol-assist.
//!
//! The League Client (LCU) API reads the signed-in local player from the running
//! client. The official Riot Games API covers account lookup, Match-V5 matches
//! and timelines, league entries, and Challenger samples used by Versus
//! Challenger. Credentials stay in memory and are never written to logs.

pub mod availability;
pub mod envfile;
pub mod error;
pub mod lcu;
pub mod rank;
pub mod riot;
mod secret;

pub use availability::{Availability, Unavailable};
pub use envfile::{
    env_file_candidates, local_env_value, mongo_settings, redact_mongo_text, riot_api_key,
    MongoSettings,
};
pub use error::{ApiError, Result};
pub use lcu::{LcuClient, LcuCredentials, LocalPlayerSnapshot};
pub use rank::{
    run_local_rank_crawl, watch_local_rank_logins, RankCrawlConfig, RankCrawlReport,
    MIN_COMPARISON_MATCHES,
};
pub use riot::{ChallengerDataset, ChallengerFetch, PlayerLookup, RiotApi, RiotClient};
pub use secret::Secret;

use serde::{Deserialize, Serialize};

/// Combined entry point the desktop app can call.
#[derive(Clone)]
pub struct LolApi {
    riot: Option<RiotClient>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiStatus {
    pub lcu: Availability,
    pub riot: Availability,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPlayerResult {
    pub source: String,
    pub lcu: Availability,
    pub riot: Availability,
    pub snapshot: Option<LocalPlayerSnapshot>,
    pub riot_matches: Vec<riot::MatchV5>,
    pub riot_timelines: Vec<riot::TimelineV5>,
    pub identity_riot_id: Option<String>,
    pub identity_puuid: Option<String>,
}

impl LolApi {
    pub fn from_env() -> Self {
        Self {
            riot: RiotClient::from_env().ok(),
        }
    }

    pub fn with_riot(riot: Option<RiotClient>) -> Self {
        Self { riot }
    }

    pub fn riot(&self) -> Option<&RiotClient> {
        self.riot.as_ref()
    }

    pub async fn status(&self) -> ApiStatus {
        ApiStatus {
            lcu: LcuClient::probe().await,
            riot: match &self.riot {
                Some(_) => Availability::Ready,
                None => RiotClient::availability_from_env(),
            },
        }
    }

    /// Prefer the running League client for the signed-in player's own games.
    /// If the client is not running, fall back to Match-V5 when a Riot API key
    /// and Riot ID are available. Otherwise return a clear unavailable result.
    pub async fn load_local_player(
        &self,
        riot_id: Option<&str>,
        match_count: u32,
        include_details: bool,
    ) -> LocalPlayerResult {
        let lcu = LcuClient::probe().await;
        let riot_status = match &self.riot {
            Some(_) => Availability::Ready,
            None => RiotClient::availability_from_env(),
        };

        if lcu.is_ready() {
            if let Ok(client) = LcuClient::connect_running() {
                if let Ok(snapshot) = client
                    .local_player_snapshot(match_count, include_details)
                    .await
                {
                    return LocalPlayerResult {
                        source: "lcu".into(),
                        identity_riot_id: Some(snapshot.identity.riot_id.clone()),
                        identity_puuid: Some(snapshot.identity.puuid.clone()),
                        snapshot: Some(snapshot),
                        riot_matches: Vec::new(),
                        riot_timelines: Vec::new(),
                        lcu,
                        riot: riot_status,
                    };
                }
            }
        }

        if let (Some(riot), Some(riot_id)) = (&self.riot, riot_id) {
            if let Ok((game_name, tag_line)) = split_riot_id(riot_id) {
                if let Ok(account) = riot.account_by_riot_id(&game_name, &tag_line).await {
                    let query = riot::MatchQuery {
                        start: 0,
                        count: match_count.max(1),
                        queue: None,
                        match_type: None,
                    };
                    if let Ok((matches, timelines)) = riot
                        .matches_with_timelines(&account.puuid, &query, include_details)
                        .await
                    {
                        return LocalPlayerResult {
                            source: "riot".into(),
                            identity_riot_id: Some(account.riot_id()),
                            identity_puuid: Some(account.puuid),
                            snapshot: None,
                            riot_matches: matches,
                            riot_timelines: timelines,
                            lcu,
                            riot: riot_status,
                        };
                    }
                }
            }
        }

        LocalPlayerResult {
            source: "unavailable".into(),
            snapshot: None,
            riot_matches: Vec::new(),
            riot_timelines: Vec::new(),
            identity_riot_id: None,
            identity_puuid: None,
            lcu,
            riot: riot_status,
        }
    }

    pub async fn load_challenger_sample(
        &self,
        fetch: &ChallengerFetch,
    ) -> Result<ChallengerDataset> {
        let riot = self.riot.as_ref().ok_or(ApiError::RiotKeyMissing)?;
        riot.challenger_player_matches(fetch).await
    }
}

pub fn split_riot_id(riot_id: &str) -> Result<(String, String)> {
    match riot_id.split_once('#') {
        Some((name, tag)) if !name.trim().is_empty() && !tag.trim().is_empty() => {
            Ok((name.trim().to_string(), tag.trim().to_string()))
        }
        _ => Err(ApiError::message(
            "Riot ID must look like Name#TAG to look up an account",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_riot_id() {
        let (name, tag) = split_riot_id("Kowaii#NA1").unwrap();
        assert_eq!(name, "Kowaii");
        assert_eq!(tag, "NA1");
    }
}
