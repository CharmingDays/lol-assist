use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerIdentity {
    pub riot_id: String,
    pub region: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataStatus {
    pub source: String,
    pub source_label: String,
    pub mongodb_configured: bool,
    pub mongodb_connected: bool,
    pub challenger_matches: usize,
    pub player_matches: usize,
    pub config_path: Option<String>,
    pub detail: String,
    #[serde(default)]
    pub loading: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatBar {
    pub key: String,
    pub label: String,
    pub value: Option<f64>,
    pub display: String,
    pub available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatGraph {
    pub max: f64,
    pub bars: Vec<StatBar>,
    pub missing_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatCard {
    pub label: String,
    pub value: String,
    pub detail: String,
    pub comparison: String,
    pub tone: String,
    pub graph: StatGraph,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Takeaway {
    pub kind: String,
    pub label: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartPoint {
    pub minute: f64,
    pub value: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeathMarker {
    pub minute: f64,
    pub value: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoldLeadChart {
    pub points: Vec<ChartPoint>,
    pub deaths: Vec<DeathMarker>,
    pub y_max: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapMarker {
    pub kind: String,
    pub time: String,
    pub minute: f64,
    pub map_x: f64,
    pub map_y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KillDeathMap {
    pub markers: Vec<MapMarker>,
    pub unplotted: usize,
}

#[derive(Debug, Clone)]
pub struct CombatEvent {
    pub minute: f64,
    pub x: Option<f64>,
    pub y: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastGameReview {
    pub result: String,
    pub won: bool,
    pub champion: String,
    pub role: String,
    pub opponent: String,
    pub queue: String,
    pub duration: String,
    pub ended_ago: String,
    pub kda: String,
    pub items: Vec<u32>,
    pub stats: Vec<StatCard>,
    pub comparison_note: Option<String>,
    pub summary_title: String,
    pub summary_body: String,
    pub takeaways: Vec<Takeaway>,
    pub gold_lead: GoldLeadChart,
    pub kill_death_map: KillDeathMap,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendCard {
    pub label: String,
    pub value: String,
    pub delta: String,
    pub tone: String,
    pub series: Vec<f64>,
    pub challenger_mid: f64,
    pub challenger_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentGame {
    pub champion: String,
    pub result: String,
    pub won: bool,
    pub kda: String,
    pub cs_per_min: String,
    pub vision_per_min: String,
    pub gold_per_min: String,
    pub length: String,
    pub played: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeNote {
    pub tone: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendsView {
    pub title: String,
    pub subtitle: String,
    pub range: u32,
    pub cards: Vec<TrendCard>,
    pub games: Vec<RecentGame>,
    pub changes: Vec<ChangeNote>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareRow {
    pub label: String,
    pub you: String,
    pub challenger: String,
    pub difference: String,
    pub bar: f64,
    pub ahead: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareGroup {
    pub title: String,
    pub rows: Vec<CompareRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CsChart {
    pub you: Vec<ChartPoint>,
    pub challenger: Vec<ChartPoint>,
    pub you_end: f64,
    pub challenger_end: f64,
    pub y_max: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartNote {
    pub tone: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersusView {
    pub title: String,
    pub subtitle: String,
    pub summary: String,
    pub champion: String,
    pub role: String,
    pub sample: String,
    pub champions: Vec<String>,
    pub roles: Vec<String>,
    pub samples: Vec<String>,
    pub groups: Vec<CompareGroup>,
    pub cs_chart: CsChart,
    pub start_notes: Vec<StartNote>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    pub player: PlayerIdentity,
    pub status: DataStatus,
    pub last_game: LastGameReview,
    pub trends: TrendsView,
    pub versus: VersusView,
}

#[derive(Debug, Clone, Default)]
pub struct ParticipantLine {
    pub champion: String,
    pub role: String,
    pub kills: i32,
    pub deaths: i32,
    pub assists: i32,
    pub cs: i32,
    pub gold: i32,
    pub vision: i32,
    pub kill_participation: f64,
}

#[derive(Debug, Clone)]
pub struct GameRecord {
    pub match_id: String,
    pub champion: String,
    pub opponent: String,
    pub role: String,
    pub queue: String,
    pub won: bool,
    pub kills: i32,
    pub deaths: i32,
    pub assists: i32,
    pub cs: i32,
    pub gold: i32,
    pub vision: i32,
    pub damage_share: f64,
    pub kill_participation: f64,
    pub control_wards: i32,
    pub cs_at_10: Option<i32>,
    pub duration_secs: i32,
    pub ended_at_ms: i64,
    pub items: Vec<u32>,
    pub gold_lead: Vec<ChartPoint>,
    pub death_minutes: Vec<f64>,
    pub cs_curve: Vec<ChartPoint>,
    pub wards_before_deaths: Vec<bool>,
    pub first_kill_minute: Option<f64>,
    pub dragon_fight: Option<String>,
    pub enemies: Vec<ParticipantLine>,
    pub kill_events: Vec<CombatEvent>,
    pub death_events: Vec<CombatEvent>,
}
