use crate::compare::ComparisonMeta;
use crate::config::AppConfig;
use crate::format::{queue_label, role_title};
use crate::models::{ChartPoint, GameRecord, ParticipantLine};
use crate::store;
use anyhow::{Context, Result};
use mongodb::bson::{Bson, Document};
use mongodb::Client;
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

pub struct LoadedData {
    pub player_games: Vec<GameRecord>,
    pub challenger_games: Vec<GameRecord>,
    pub same_rank_games: Vec<GameRecord>,
    pub meta: ComparisonMeta,
}

pub async fn connect_for_organize(config: &AppConfig) -> Result<mongodb::Database> {
    connect(config).await
}

pub async fn connect(config: &AppConfig) -> Result<mongodb::Database> {
    let uri = config
        .mongodb_uri
        .as_ref()
        .context("MongoDB URI is not configured")?;
    let client = tokio::time::timeout(Duration::from_secs(4), Client::with_uri_str(uri))
        .await
        .map_err(|_| anyhow::anyhow!("MongoDB connection timed out"))?
        .map_err(|_| anyhow::anyhow!("MongoDB connection failed"))?;
    tokio::time::timeout(Duration::from_secs(4), client.list_database_names())
        .await
        .map_err(|_| anyhow::anyhow!("MongoDB ping timed out"))?
        .map_err(|_| anyhow::anyhow!("MongoDB ping failed"))?;
    Ok(client.database(&config.mongodb_database))
}

pub async fn load(config: &AppConfig) -> Result<LoadedData> {
    let db = connect(config).await?;
    let bundle = store::load_app_data(&db, config).await?;
    Ok(LoadedData {
        player_games: bundle.player_games,
        challenger_games: bundle.challenger_games,
        same_rank_games: bundle.same_rank_games,
        meta: bundle.meta,
    })
}

pub(crate) fn index_timelines(docs: &[Value]) -> HashMap<String, Value> {
    let mut map = HashMap::new();
    for doc in docs {
        let payload = crate::organize::timeline_payload(doc);
        if let Some(id) = match_id(&payload).or_else(|| match_id(doc)) {
            map.insert(id, payload);
        }
    }
    map
}

pub(crate) fn records_from_match(
    doc: &Value,
    timelines: &HashMap<String, Value>,
    riot_id: Option<&str>,
    puuid: Option<&str>,
) -> Vec<GameRecord> {
    let payload = crate::organize::match_payload(doc);
    let info = match payload.get("info") {
        Some(info) => crate::organize::parse_json_value(info),
        None => payload.clone(),
    };
    let participants = crate::organize::participants(&payload);
    if participants.is_empty() {
        return Vec::new();
    }
    let match_id = match_id(doc).unwrap_or_default();
    let nested = crate::organize::nested_timeline(doc);
    let timeline = timelines.get(&match_id).or(nested.as_ref());
    let duration = json_i32(&info, &["gameDuration"]).unwrap_or(0);
    let duration_secs = if duration > 10000 {
        duration / 1000
    } else {
        duration
    };
    let ended = json_i64(&info, &["gameEndTimestamp", "gameCreation"]).unwrap_or(0);
    let queue_id = json_i32(&info, &["queueId"]).unwrap_or(0);
    let queue = queue_label(queue_id, "");

    let team_damage = team_damage_map(&participants);
    let team_kills = team_kills_map(&participants);

    struct Built {
        team_id: i32,
        keep: bool,
        line: ParticipantLine,
        record: GameRecord,
    }

    let mut built = Vec::new();
    for participant in &participants {
        let keep = if let Some(riot_id) = riot_id {
            participant_matches(participant, riot_id, puuid)
        } else {
            true
        };
        let champion = json_str(participant, &["championName"]).unwrap_or_else(|| "Unknown".into());
        let role = json_str(participant, &["teamPosition", "individualPosition", "role"])
            .unwrap_or_else(|| "MIDDLE".into());
        let team_id = json_i32(participant, &["teamId"]).unwrap_or(0);
        let opponent =
            opposing_laner(&participants, team_id, &role).unwrap_or_else(|| "opponent".into());
        let kills = json_i32(participant, &["kills"]).unwrap_or(0);
        let deaths = json_i32(participant, &["deaths"]).unwrap_or(0);
        let assists = json_i32(participant, &["assists"]).unwrap_or(0);
        let cs = json_i32(participant, &["totalMinionsKilled"]).unwrap_or(0)
            + json_i32(participant, &["neutralMinionsKilled"]).unwrap_or(0);
        let gold = json_i32(participant, &["goldEarned"]).unwrap_or(0);
        let vision = json_i32(participant, &["visionScore"]).unwrap_or(0);
        let damage = json_i32(participant, &["totalDamageDealtToChampions"]).unwrap_or(0) as f64;
        let team_dmg = *team_damage.get(&team_id).unwrap_or(&1.0);
        let kp = participant
            .pointer("/challenges/killParticipation")
            .and_then(|value| value.as_f64())
            .unwrap_or_else(|| {
                let kills_on_team = *team_kills.get(&team_id).unwrap_or(&1) as f64;
                if kills_on_team > 0.0 {
                    (kills + assists) as f64 / kills_on_team
                } else {
                    0.0
                }
            });
        let items = (0..6)
            .filter_map(|slot| json_i32(participant, &[&format!("item{slot}")]))
            .filter(|id| *id > 0)
            .map(|id| id as u32)
            .collect();
        let participant_id = json_i32(participant, &["participantId"]).unwrap_or(0);
        let opponent_id = opposing_laner_id(&participants, team_id, &role);
        let (
            gold_lead,
            death_minutes,
            cs_curve,
            cs_at_10,
            wards_before_deaths,
            first_kill,
            control_wards,
        ) = timeline_stats(timeline, participant_id, opponent_id);
        let (kill_events, death_events) =
            crate::minimap::combat_from_timeline(timeline, participant_id);

        let line = ParticipantLine {
            champion: champion.clone(),
            role: role_title(&role),
            kills,
            deaths,
            assists,
            cs,
            gold,
            vision,
            kill_participation: kp,
        };
        built.push(Built {
            team_id,
            keep,
            line,
            record: GameRecord {
                match_id: match_id.clone(),
                champion,
                opponent,
                role: role_title(&role),
                queue: queue.clone(),
                won: participant
                    .get("win")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false),
                kills,
                deaths,
                assists,
                cs,
                gold,
                vision,
                damage_share: if team_dmg > 0.0 {
                    damage / team_dmg
                } else {
                    0.0
                },
                kill_participation: kp,
                control_wards: control_wards.max(
                    json_i32(
                        participant,
                        &["detectorWardsPlaced", "visionWardsBoughtInGame"],
                    )
                    .unwrap_or(0),
                ),
                cs_at_10,
                duration_secs,
                ended_at_ms: ended,
                items,
                gold_lead,
                death_minutes,
                cs_curve,
                wards_before_deaths,
                first_kill_minute: first_kill,
                dragon_fight: None,
                enemies: Vec::new(),
                kill_events,
                death_events,
            },
        });
    }

    built
        .iter()
        .filter(|row| row.keep)
        .map(|row| {
            let mut record = row.record.clone();
            record.enemies = built
                .iter()
                .filter(|other| other.team_id != row.team_id)
                .map(|other| other.line.clone())
                .collect();
            record
        })
        .collect()
}

fn timeline_stats(
    timeline: Option<&Value>,
    participant_id: i32,
    opponent_id: Option<i32>,
) -> (
    Vec<ChartPoint>,
    Vec<f64>,
    Vec<ChartPoint>,
    Option<i32>,
    Vec<bool>,
    Option<f64>,
    i32,
) {
    let Some(timeline) = timeline else {
        return (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            None,
            0,
        );
    };
    let timeline = crate::organize::timeline_payload(timeline);
    let info = match timeline.get("info") {
        Some(info) => crate::organize::parse_json_value(info),
        None => timeline.clone(),
    };
    let frames = info
        .get("frames")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    let mut gold_lead = Vec::new();
    let mut cs_curve = Vec::new();
    let mut cs_at_10 = None;
    for frame in &frames {
        let minute = json_i64(frame, &["timestamp"]).unwrap_or(0) as f64 / 60000.0;
        let frames_map = frame
            .get("participantFrames")
            .cloned()
            .unwrap_or(Value::Null);
        let me = participant_frame(&frames_map, participant_id);
        let opp = opponent_id.and_then(|id| participant_frame(&frames_map, id));
        let my_gold = me
            .as_ref()
            .and_then(|row| json_f64(row, &["totalGold"]))
            .unwrap_or(0.0);
        let opp_gold = opp
            .as_ref()
            .and_then(|row| json_f64(row, &["totalGold"]))
            .unwrap_or(my_gold);
        let cs = me
            .as_ref()
            .map(|row| {
                json_f64(row, &["minionsKilled"]).unwrap_or(0.0)
                    + json_f64(row, &["jungleMinionsKilled"]).unwrap_or(0.0)
            })
            .unwrap_or(0.0);
        gold_lead.push(ChartPoint {
            minute,
            value: my_gold - opp_gold,
        });
        cs_curve.push(ChartPoint { minute, value: cs });
        if cs_at_10.is_none() && minute >= 10.0 {
            cs_at_10 = Some(cs.round() as i32);
        }
    }

    let mut deaths = Vec::new();
    let mut ward_times = Vec::new();
    let mut first_kill = None;
    let mut control_wards = 0;
    for frame in &frames {
        if let Some(events) = frame.get("events").and_then(|value| value.as_array()) {
            for event in events {
                let kind = json_str(event, &["type"]).unwrap_or_default();
                let minute = json_i64(event, &["timestamp"]).unwrap_or(0) as f64 / 60000.0;
                if kind == "CHAMPION_KILL" {
                    let victim = json_i32(event, &["victimId"]).unwrap_or(0);
                    let killer = json_i32(event, &["killerId"]).unwrap_or(0);
                    if victim == participant_id {
                        deaths.push(minute);
                    }
                    if killer == participant_id && first_kill.is_none() {
                        first_kill = Some(minute);
                    }
                }
                if kind == "WARD_PLACED"
                    && json_i32(event, &["creatorId"]).unwrap_or(0) == participant_id
                {
                    ward_times.push(minute);
                    if json_str(event, &["wardType"]).unwrap_or_default() == "CONTROL_WARD" {
                        control_wards += 1;
                    }
                }
            }
        }
    }
    let wards_before_deaths = deaths
        .iter()
        .map(|death| {
            ward_times
                .iter()
                .any(|ward| *ward >= death - 2.0 && *ward <= *death)
        })
        .collect();
    (
        gold_lead,
        deaths,
        cs_curve,
        cs_at_10,
        wards_before_deaths,
        first_kill,
        control_wards,
    )
}

fn participant_frame(frames: &Value, participant_id: i32) -> Option<Value> {
    frames.get(participant_id.to_string()).cloned()
}

fn participant_matches(participant: &Value, riot_id: &str, puuid: Option<&str>) -> bool {
    if let Some(puuid) = puuid {
        if json_str(participant, &["puuid"]).as_deref() == Some(puuid) {
            return true;
        }
    }
    let (name, tag) = split_riot_id(riot_id);
    let game_name = json_str(participant, &["riotIdGameName", "summonerName"]).unwrap_or_default();
    let tag_line = json_str(participant, &["riotIdTagline"]).unwrap_or_default();
    if !tag.is_empty() {
        game_name.eq_ignore_ascii_case(&name) && tag_line.eq_ignore_ascii_case(&tag)
    } else {
        game_name.eq_ignore_ascii_case(&name)
    }
}

fn split_riot_id(riot_id: &str) -> (String, String) {
    if let Some((name, tag)) = riot_id.split_once('#') {
        (name.to_string(), tag.to_string())
    } else {
        (riot_id.to_string(), String::new())
    }
}

fn opposing_laner(participants: &[Value], team_id: i32, role: &str) -> Option<String> {
    participants.iter().find_map(|participant| {
        let other_team = json_i32(participant, &["teamId"]).unwrap_or(0);
        let other_role =
            json_str(participant, &["teamPosition", "individualPosition"]).unwrap_or_default();
        if other_team != team_id && role_title(&other_role) == role_title(role) {
            json_str(participant, &["championName"])
        } else {
            None
        }
    })
}

fn opposing_laner_id(participants: &[Value], team_id: i32, role: &str) -> Option<i32> {
    participants.iter().find_map(|participant| {
        let other_team = json_i32(participant, &["teamId"]).unwrap_or(0);
        let other_role =
            json_str(participant, &["teamPosition", "individualPosition"]).unwrap_or_default();
        if other_team != team_id && role_title(&other_role) == role_title(role) {
            json_i32(participant, &["participantId"])
        } else {
            None
        }
    })
}

fn team_damage_map(participants: &[Value]) -> HashMap<i32, f64> {
    let mut map = HashMap::new();
    for participant in participants {
        let team = json_i32(participant, &["teamId"]).unwrap_or(0);
        let damage = json_i32(participant, &["totalDamageDealtToChampions"]).unwrap_or(0) as f64;
        *map.entry(team).or_insert(0.0) += damage;
    }
    map
}

fn team_kills_map(participants: &[Value]) -> HashMap<i32, i32> {
    let mut map = HashMap::new();
    for participant in participants {
        let team = json_i32(participant, &["teamId"]).unwrap_or(0);
        let kills = json_i32(participant, &["kills"]).unwrap_or(0);
        *map.entry(team).or_insert(0) += kills;
    }
    map
}

fn match_id(doc: &Value) -> Option<String> {
    crate::organize::match_id(doc)
}

fn json_str(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(found) = value.get(*key) {
            if let Some(text) = found.as_str() {
                return Some(text.to_string());
            }
            if let Some(num) = found.as_i64() {
                return Some(num.to_string());
            }
        }
    }
    None
}

fn json_i32(value: &Value, keys: &[&str]) -> Option<i32> {
    json_i64(value, keys).map(|num| num as i32)
}

fn json_i64(value: &Value, keys: &[&str]) -> Option<i64> {
    for key in keys {
        if let Some(found) = value.get(*key) {
            if let Some(num) = found.as_i64() {
                return Some(num);
            }
            if let Some(num) = found.as_f64() {
                return Some(num as i64);
            }
            if let Some(text) = found.as_str() {
                if let Ok(num) = text.parse::<i64>() {
                    return Some(num);
                }
            }
        }
    }
    None
}

fn json_f64(value: &Value, keys: &[&str]) -> Option<f64> {
    for key in keys {
        if let Some(found) = value.get(*key) {
            if let Some(num) = found.as_f64() {
                return Some(num);
            }
            if let Some(num) = found.as_i64() {
                return Some(num as f64);
            }
        }
    }
    None
}

pub(crate) fn bson_to_json(doc: Document) -> Value {
    let bson = Bson::Document(doc);
    bson.into_relaxed_extjson()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn connection_errors_redact_credentials() {
        let uri = "not-a-mongo-uri://coach:secret-pass@127.0.0.1:27017";
        let config = AppConfig {
            mongodb_uri: Some(uri.into()),
            ..AppConfig::default()
        };
        let err = connect(&config).await.expect_err("invalid URI should fail");
        let text = format!("{err:#}");
        assert!(!text.contains("secret-pass"));
        assert!(!text.contains(uri));
        assert!(!text.contains("mongodb://coach"));
    }

    fn nested_kaisa_doc() -> Value {
        serde_json::json!({
            "match": {
                "metadata": { "matchId": "NA1_KAISA" },
                "info": {
                    "gameVersion": "15.24.1.1",
                    "gameDuration": 1800,
                    "gameEndTimestamp": 2_000,
                    "queueId": 420,
                    "participants": [
                        {
                            "puuid": "chall-1",
                            "riotIdGameName": "ChallOne",
                            "riotIdTagline": "NA1",
                            "participantId": 1,
                            "teamId": 100,
                            "championName": "Kaisa",
                            "teamPosition": "BOTTOM",
                            "win": true,
                            "kills": 8,
                            "deaths": 2,
                            "assists": 6,
                            "totalMinionsKilled": 240,
                            "neutralMinionsKilled": 12,
                            "goldEarned": 14000,
                            "visionScore": 22,
                            "totalDamageDealtToChampions": 28000,
                            "detectorWardsPlaced": 3,
                            "challenges": { "killParticipation": 0.61 }
                        },
                        {
                            "puuid": "opp",
                            "participantId": 6,
                            "teamId": 200,
                            "championName": "Jinx",
                            "teamPosition": "BOTTOM",
                            "win": false,
                            "kills": 2,
                            "deaths": 8,
                            "assists": 3,
                            "totalMinionsKilled": 190,
                            "neutralMinionsKilled": 4,
                            "goldEarned": 11000,
                            "visionScore": 12,
                            "totalDamageDealtToChampions": 16000
                        }
                    ]
                }
            },
            "timeline": {
                "metadata": { "matchId": "NA1_KAISA" },
                "info": {
                    "frames": [
                        {
                            "timestamp": 0,
                            "participantFrames": {
                                "1": { "totalGold": 500, "minionsKilled": 0, "jungleMinionsKilled": 0 },
                                "6": { "totalGold": 500, "minionsKilled": 0, "jungleMinionsKilled": 0 }
                            },
                            "events": []
                        },
                        {
                            "timestamp": 600000,
                            "participantFrames": {
                                "1": { "totalGold": 4300, "minionsKilled": 82, "jungleMinionsKilled": 2 },
                                "6": { "totalGold": 3600, "minionsKilled": 70, "jungleMinionsKilled": 1 }
                            },
                            "events": []
                        }
                    ]
                }
            }
        })
    }

    #[test]
    fn nested_collector_documents_produce_kaisa_bot_records() {
        let doc = nested_kaisa_doc();
        let mut timelines = HashMap::new();
        if let Some(timeline) = crate::organize::nested_timeline(&doc) {
            timelines.insert("NA1_KAISA".into(), timeline);
        }
        let records = records_from_match(&doc, &timelines, None, None);
        let kaisa = records
            .iter()
            .find(|game| game.champion == "Kaisa")
            .expect("Kaisa participant");
        assert_eq!(kaisa.role, "Bot");
        assert_eq!(kaisa.cs, 252);
        assert_eq!(kaisa.cs_at_10, Some(84));
        assert!(kaisa.cs_curve.iter().any(|point| point.value > 0.0));
        assert_eq!(kaisa.opponent, "Jinx");
        assert_eq!(kaisa.enemies.len(), 1);
        assert_eq!(kaisa.enemies[0].champion, "Jinx");
    }

    #[test]
    fn nested_match_documents_keep_enemy_team_stats() {
        let doc = serde_json::json!({
            "data": {
                "metadata": { "matchId": "NA1_NEST" },
                "info": {
                    "gameDuration": 1800,
                    "gameEndTimestamp": 1000,
                    "queueId": 420,
                    "participants": [
                        {
                            "puuid": "me",
                            "riotIdGameName": "Kowaii",
                            "riotIdTagline": "NA1",
                            "participantId": 1,
                            "teamId": 100,
                            "championName": "Kaisa",
                            "teamPosition": "BOTTOM",
                            "win": true,
                            "kills": 5,
                            "deaths": 5,
                            "assists": 11,
                            "totalMinionsKilled": 239,
                            "neutralMinionsKilled": 0,
                            "goldEarned": 14254,
                            "visionScore": 28,
                            "totalDamageDealtToChampions": 22000
                        },
                        {
                            "puuid": "opp",
                            "participantId": 6,
                            "teamId": 200,
                            "championName": "Tristana",
                            "teamPosition": "BOTTOM",
                            "win": false,
                            "kills": 4,
                            "deaths": 6,
                            "assists": 7,
                            "totalMinionsKilled": 210,
                            "neutralMinionsKilled": 0,
                            "goldEarned": 12800,
                            "visionScore": 18,
                            "totalDamageDealtToChampions": 18000
                        }
                    ]
                }
            }
        });
        let records = records_from_match(&doc, &HashMap::new(), Some("Kowaii#NA1"), Some("me"));
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].champion, "Kaisa");
        assert_eq!(records[0].opponent, "Tristana");
        assert_eq!(records[0].enemies.len(), 1);
        assert_eq!(records[0].enemies[0].champion, "Tristana");
        assert_eq!(records[0].enemies[0].cs, 210);
        assert_eq!(records[0].enemies[0].gold, 12800);
    }
}
