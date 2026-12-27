use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AccountDto {
    #[serde(default)]
    pub puuid: String,
    #[serde(default)]
    pub game_name: String,
    #[serde(default)]
    pub tag_line: String,
}

impl AccountDto {
    pub fn riot_id(&self) -> String {
        if self.game_name.is_empty() {
            String::new()
        } else if self.tag_line.is_empty() {
            self.game_name.clone()
        } else {
            format!("{}#{}", self.game_name, self.tag_line)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SummonerDto {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub account_id: String,
    #[serde(default)]
    pub puuid: String,
    #[serde(default)]
    pub profile_icon_id: i64,
    #[serde(default)]
    pub summoner_level: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LeagueEntryDto {
    #[serde(default)]
    pub league_id: String,
    #[serde(default)]
    pub summoner_id: String,
    #[serde(default)]
    pub puuid: String,
    #[serde(default)]
    pub queue_type: String,
    #[serde(default)]
    pub tier: String,
    #[serde(default)]
    pub rank: String,
    #[serde(default)]
    pub league_points: i64,
    #[serde(default)]
    pub wins: i64,
    #[serde(default)]
    pub losses: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LeagueListDto {
    #[serde(default)]
    pub league_id: String,
    #[serde(default)]
    pub tier: String,
    #[serde(default)]
    pub queue: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub entries: Vec<LeagueEntryDto>,
}

/// Match-V5 payload kept as JSON so the app can store or parse the same shape
/// already used by MongoDB documents (`metadata.matchId`, `info.participants`).
pub type MatchV5 = Value;
pub type TimelineV5 = Value;

#[derive(Debug, Clone)]
pub struct MatchQuery {
    pub start: u32,
    pub count: u32,
    pub queue: Option<u32>,
    pub match_type: Option<String>,
}

impl Default for MatchQuery {
    fn default() -> Self {
        Self {
            start: 0,
            count: 20,
            queue: None,
            match_type: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChallengerFetch {
    pub queue: String,
    pub max_players: usize,
    pub matches_per_player: usize,
    pub include_timelines: bool,
    pub ranked_queue_id: Option<u32>,
}

impl Default for ChallengerFetch {
    fn default() -> Self {
        Self {
            queue: "RANKED_SOLO_5x5".into(),
            max_players: 5,
            matches_per_player: 3,
            include_timelines: true,
            ranked_queue_id: Some(420),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChallengerPlayerMatches {
    pub puuid: String,
    pub summoner_id: String,
    pub league_points: i64,
    pub match_ids: Vec<String>,
    pub matches: Vec<MatchV5>,
    pub timelines: Vec<TimelineV5>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChallengerDataset {
    pub platform_id: String,
    pub queue: String,
    pub league: LeagueListDto,
    pub players: Vec<ChallengerPlayerMatches>,
}
