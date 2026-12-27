export type Screen = "last" | "trends" | "versus";

export interface PlayerIdentity {
  riotId: string;
  region: string;
}

export interface DataStatus {
  source: string;
  sourceLabel: string;
  mongodbConfigured: boolean;
  mongodbConnected: boolean;
  challengerMatches: number;
  playerMatches: number;
  configPath: string | null;
  detail: string;
  loading: boolean;
}

export interface StatBar {
  key: string;
  label: string;
  value: number | null;
  display: string;
  available: boolean;
}

export interface StatGraph {
  max: number;
  bars: StatBar[];
  missingNote: string | null;
}

export interface StatCard {
  label: string;
  value: string;
  detail: string;
  comparison: string;
  tone: string;
  graph: StatGraph;
}

export interface Takeaway {
  kind: string;
  label: string;
  title: string;
  body: string;
}

export interface ChartPoint {
  minute: number;
  value: number;
}

export interface DeathMarker {
  minute: number;
  value: number;
}

export interface GoldLeadChart {
  points: ChartPoint[];
  deaths: DeathMarker[];
  yMax: number;
}

export interface MapMarker {
  kind: string;
  time: string;
  minute: number;
  mapX: number;
  mapY: number;
}

export interface KillDeathMap {
  markers: MapMarker[];
  unplotted: number;
}

export interface LastGameReview {
  result: string;
  won: boolean;
  champion: string;
  role: string;
  opponent: string;
  queue: string;
  duration: string;
  endedAgo: string;
  kda: string;
  items: number[];
  stats: StatCard[];
  comparisonNote: string | null;
  summaryTitle: string;
  summaryBody: string;
  takeaways: Takeaway[];
  goldLead: GoldLeadChart;
  killDeathMap: KillDeathMap;
}

export interface TrendCard {
  label: string;
  value: string;
  delta: string;
  tone: string;
  series: number[];
  challengerMid: number;
  challengerLabel: string;
}

export interface RecentGame {
  champion: string;
  result: string;
  won: boolean;
  kda: string;
  csPerMin: string;
  visionPerMin: string;
  goldPerMin: string;
  length: string;
  played: string;
}

export interface ChangeNote {
  tone: string;
  title: string;
  body: string;
}

export interface TrendsView {
  title: string;
  subtitle: string;
  range: number;
  cards: TrendCard[];
  games: RecentGame[];
  changes: ChangeNote[];
}

export interface CompareRow {
  label: string;
  you: string;
  challenger: string;
  difference: string;
  bar: number;
  ahead: boolean;
}

export interface CompareGroup {
  title: string;
  rows: CompareRow[];
}

export interface CsChart {
  you: ChartPoint[];
  challenger: ChartPoint[];
  youEnd: number;
  challengerEnd: number;
  yMax: number;
}

export interface StartNote {
  tone: string;
  title: string;
  body: string;
}

export interface VersusView {
  title: string;
  subtitle: string;
  summary: string;
  champion: string;
  role: string;
  sample: string;
  champions: string[];
  roles: string[];
  samples: string[];
  groups: CompareGroup[];
  csChart: CsChart;
  startNotes: StartNote[];
}

export interface Dashboard {
  player: PlayerIdentity;
  status: DataStatus;
  lastGame: LastGameReview;
  trends: TrendsView;
  versus: VersusView;
}
