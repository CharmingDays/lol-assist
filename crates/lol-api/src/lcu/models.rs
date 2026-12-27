use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurrentSummoner {
    #[serde(default)]
    pub account_id: i64,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub game_name: String,
    #[serde(default)]
    pub tag_line: String,
    #[serde(default)]
    pub puuid: String,
    #[serde(default)]
    pub summoner_id: i64,
    #[serde(default)]
    pub summoner_level: i64,
    #[serde(default)]
    pub profile_icon_id: i64,
}

impl CurrentSummoner {
    pub fn riot_id(&self) -> String {
        if !self.game_name.is_empty() && !self.tag_line.is_empty() {
            format!("{}#{}", self.game_name, self.tag_line)
        } else if !self.display_name.is_empty() {
            self.display_name.clone()
        } else {
            self.game_name.clone()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RegionLocale {
    #[serde(default)]
    pub locale: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub web_language: String,
    #[serde(default)]
    pub web_region: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MatchHistory {
    #[serde(default)]
    pub account_id: i64,
    #[serde(default)]
    pub platform_id: String,
    #[serde(default)]
    pub games: MatchHistoryGames,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MatchHistoryGames {
    #[serde(default)]
    pub game_count: i64,
    #[serde(default)]
    pub game_index_begin: i64,
    #[serde(default)]
    pub game_index_end: i64,
    #[serde(default)]
    pub games: Vec<LcuGame>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LcuGame {
    #[serde(default)]
    pub game_id: u64,
    #[serde(default)]
    pub game_creation: i64,
    #[serde(default)]
    pub game_duration: i64,
    #[serde(default)]
    pub game_mode: String,
    #[serde(default)]
    pub game_type: String,
    #[serde(default)]
    pub map_id: i64,
    #[serde(default)]
    pub queue_id: i64,
    #[serde(default)]
    pub platform_id: String,
    #[serde(default)]
    pub participants: Vec<LcuParticipant>,
    #[serde(default)]
    pub participant_identities: Vec<LcuParticipantIdentity>,
    #[serde(default)]
    pub teams: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LcuParticipant {
    #[serde(default)]
    pub participant_id: i64,
    #[serde(default)]
    pub team_id: i64,
    #[serde(default)]
    pub champion_id: i64,
    #[serde(default)]
    pub spell1_id: i64,
    #[serde(default)]
    pub spell2_id: i64,
    #[serde(default)]
    pub stats: LcuParticipantStats,
    #[serde(default)]
    pub timeline: LcuParticipantTimeline,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LcuParticipantStats {
    #[serde(default)]
    pub win: bool,
    #[serde(default)]
    pub kills: i64,
    #[serde(default)]
    pub deaths: i64,
    #[serde(default)]
    pub assists: i64,
    #[serde(default)]
    pub gold_earned: i64,
    #[serde(default)]
    pub total_minions_killed: i64,
    #[serde(default)]
    pub neutral_minions_killed: i64,
    #[serde(default)]
    pub vision_score: i64,
    #[serde(default)]
    pub total_damage_dealt_to_champions: i64,
    #[serde(default)]
    pub vision_wards_bought_in_game: i64,
    #[serde(default)]
    pub item0: i64,
    #[serde(default)]
    pub item1: i64,
    #[serde(default)]
    pub item2: i64,
    #[serde(default)]
    pub item3: i64,
    #[serde(default)]
    pub item4: i64,
    #[serde(default)]
    pub item5: i64,
    #[serde(default)]
    pub item6: i64,
    #[serde(default)]
    pub champ_level: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LcuParticipantTimeline {
    #[serde(default)]
    pub lane: String,
    #[serde(default)]
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LcuParticipantIdentity {
    #[serde(default)]
    pub participant_id: i64,
    #[serde(default)]
    pub player: LcuPlayer,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LcuPlayer {
    #[serde(default)]
    pub puuid: String,
    #[serde(default)]
    pub game_name: String,
    #[serde(default)]
    pub tag_line: String,
    #[serde(default)]
    pub summoner_name: String,
    #[serde(default)]
    pub platform_id: String,
    #[serde(default)]
    pub account_id: i64,
    #[serde(default)]
    pub summoner_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LcuTimeline {
    #[serde(default)]
    pub frame_interval: i64,
    #[serde(default)]
    pub frames: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChampionSummary {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub alias: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPlayerIdentity {
    pub riot_id: String,
    pub game_name: String,
    pub tag_line: String,
    pub puuid: String,
    pub summoner_id: i64,
    pub account_id: i64,
    pub summoner_level: i64,
    pub region: String,
    pub platform_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalMatchSummary {
    pub game_id: u64,
    pub match_id: String,
    pub queue_id: i64,
    pub champion_id: i64,
    pub champion_name: Option<String>,
    pub win: bool,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub game_creation: i64,
    pub game_duration: i64,
    pub lane: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalGameDetail {
    pub game: LcuGame,
    pub timeline: Option<LcuTimeline>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPlayerSnapshot {
    pub identity: LocalPlayerIdentity,
    pub matches: Vec<LocalMatchSummary>,
    pub details: Vec<LocalGameDetail>,
}
