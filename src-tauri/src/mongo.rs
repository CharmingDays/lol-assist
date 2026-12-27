use crate::config::AppConfig;
use crate::format::{queue_label, role_title};
use crate::models::{ChartPoint, GameRecord};
use anyhow::{Context, Result};
use futures::TryStreamExt;
use mongodb::bson::{doc, Bson, Document};
use mongodb::{Client, Collection};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

pub struct LoadedData {
    pub player_games: Vec<GameRecord>,
    pub challenger_games: Vec<GameRecord>,
}

pub async fn load(config: &AppConfig) -> Result<LoadedData> {
    let uri = config
        .mongodb_uri
        .as_ref()
        .context("MongoDB URI is not configured")?;
    let client = tokio::time::timeout(Duration::from_secs(4), Client::with_uri_str(uri))
        .await
        .context("MongoDB connection timed out")?
        .context("MongoDB connection failed")?;
    tokio::time::timeout(Duration::from_secs(4), client.list_database_names())
        .await
        .context("MongoDB ping timed out")?
        .context("MongoDB ping failed")?;

    let db = client.database(&config.mongodb_database);
    let names = db.list_collection_names().await.unwrap_or_default();

    let matches_name = pick_collection(
        &names,
        &config.matches_collection,
        &["matches", "match_details", "challenger_matches", "MatchDetails"],
    );
    let timelines_name = pick_collection(
        &names,
        &config.timelines_collection,
        &["timelines", "match_timelines", "MatchTimelines"],
    );
    let player_matches_name = pick_collection(
        &names,
        &config.player_matches_collection,
        &["player_matches", "user_matches", "my_matches"],
    );
    let player_timelines_name = pick_collection(
        &names,
        &config.player_timelines_collection,
        &["player_timelines", "user_timelines"],
    );

    let challenger_matches = read_docs(&db.collection::<Document>(&matches_name), 400).await?;
    let challenger_timelines = if names.iter().any(|name| name == &timelines_name) {
        read_docs(&db.collection::<Document>(&timelines_name), 400).await?
    } else {
        Vec::new()
    };
    let timeline_map = index_timelines(&challenger_timelines);

    let mut challenger_games = Vec::new();
    for doc in &challenger_matches {
        challenger_games.extend(records_from_match(doc, &timeline_map, None, None));
    }

    let mut player_games = Vec::new();
    if names.iter().any(|name| name == &player_matches_name) {
        let player_matches = read_docs(&db.collection::<Document>(&player_matches_name), 80).await?;
        let player_timelines = if names.iter().any(|name| name == &player_timelines_name) {
            read_docs(&db.collection::<Document>(&player_timelines_name), 80).await?
        } else {
            Vec::new()
        };
        let player_timeline_map = index_timelines(&player_timelines);
        for doc in &player_matches {
            player_games.extend(records_from_match(
                doc,
                &player_timeline_map,
                Some(&config.riot_id),
                config.puuid.as_deref(),
            ));
        }
    }

    if player_games.is_empty() {
        for doc in &challenger_matches {
            player_games.extend(records_from_match(
                doc,
                &timeline_map,
                Some(&config.riot_id),
                config.puuid.as_deref(),
            ));
        }
    }

    player_games.sort_by(|a, b| b.ended_at_ms.cmp(&a.ended_at_ms));
    challenger_games.sort_by(|a, b| b.ended_at_ms.cmp(&a.ended_at_ms));
    Ok(LoadedData {
        player_games,
        challenger_games,
    })
}

pub async fn load_challenger(config: &AppConfig) -> Result<Vec<GameRecord>> {
    Ok(load(config).await?.challenger_games)
}

async fn read_docs(collection: &Collection<Document>, limit: i64) -> Result<Vec<Value>> {
    let mut cursor = collection
        .find(doc! {})
        .sort(doc! { "info.gameEndTimestamp": -1, "gameEndTimestamp": -1 })
        .limit(limit)
        .await?;
    let mut out = Vec::new();
    while let Some(doc) = cursor.try_next().await? {
        out.push(bson_to_json(doc));
    }
    Ok(out)
}

fn pick_collection(existing: &[String], preferred: &str, alternatives: &[&str]) -> String {
    if existing.iter().any(|name| name == preferred) {
        return preferred.to_string();
    }
    for name in alternatives {
        if existing.iter().any(|existing| existing == name) {
            return (*name).to_string();
        }
    }
    preferred.to_string()
}

pub(crate) fn index_timelines(docs: &[Value]) -> HashMap<String, Value> {
    let mut map = HashMap::new();
    for doc in docs {
        if let Some(id) = match_id(doc) {
            map.insert(id, doc.clone());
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
    let info = doc.get("info").unwrap_or(doc);
    let participants = info
        .get("participants")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    if participants.is_empty() {
        return Vec::new();
    }
    let match_id = match_id(doc).unwrap_or_default();
    let timeline = timelines.get(&match_id);
    let duration = json_i32(info, &["gameDuration"]).unwrap_or(0);
    let duration_secs = if duration > 10000 { duration / 1000 } else { duration };
    let ended = json_i64(info, &["gameEndTimestamp", "gameCreation"]).unwrap_or(0);
    let queue_id = json_i32(info, &["queueId"]).unwrap_or(0);
    let queue = queue_label(queue_id, "");

    let team_damage = team_damage_map(&participants);
    let team_kills = team_kills_map(&participants);

    let mut records = Vec::new();
    for participant in &participants {
        if let Some(riot_id) = riot_id {
            if !participant_matches(participant, riot_id, puuid) {
                continue;
            }
        } else if !is_mid(participant) && riot_id.is_none() {
            // Challenger baseline uses every stored participant for the selected champion later.
        }
        let champion = json_str(participant, &["championName"]).unwrap_or_else(|| "Unknown".into());
        let role = json_str(participant, &["teamPosition", "individualPosition", "role"])
            .unwrap_or_else(|| "MIDDLE".into());
        let team_id = json_i32(participant, &["teamId"]).unwrap_or(0);
        let opponent = opposing_laner(&participants, team_id, &role).unwrap_or_else(|| "opponent".into());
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
        let (gold_lead, death_minutes, cs_curve, cs_at_10, wards_before_deaths, first_kill, control_wards) =
            timeline_stats(timeline, participant_id, opponent_id);

        records.push(GameRecord {
            match_id: match_id.clone(),
            champion,
            opponent,
            role: role_title(&role),
            queue: queue.clone(),
            won: participant.get("win").and_then(|value| value.as_bool()).unwrap_or(false),
            kills,
            deaths,
            assists,
            cs,
            gold,
            vision,
            damage_share: if team_dmg > 0.0 { damage / team_dmg } else { 0.0 },
            kill_participation: kp,
            control_wards: control_wards.max(json_i32(participant, &["detectorWardsPlaced", "visionWardsBoughtInGame"]).unwrap_or(0)),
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
        });
    }
    records
}

fn timeline_stats(
    timeline: Option<&Value>,
    participant_id: i32,
    opponent_id: Option<i32>,
) -> (Vec<ChartPoint>, Vec<f64>, Vec<ChartPoint>, Option<i32>, Vec<bool>, Option<f64>, i32) {
    let Some(timeline) = timeline else {
        return (Vec::new(), Vec::new(), Vec::new(), None, Vec::new(), None, 0);
    };
    let info = timeline.get("info").unwrap_or(timeline);
    let frames = info.get("frames").and_then(|value| value.as_array()).cloned().unwrap_or_default();
    let mut gold_lead = Vec::new();
    let mut cs_curve = Vec::new();
    let mut cs_at_10 = None;
    for frame in &frames {
        let minute = json_i64(frame, &["timestamp"]).unwrap_or(0) as f64 / 60000.0;
        let frames_map = frame.get("participantFrames").cloned().unwrap_or(Value::Null);
        let me = participant_frame(&frames_map, participant_id);
        let opp = opponent_id.and_then(|id| participant_frame(&frames_map, id));
        let my_gold = me.as_ref().and_then(|row| json_f64(row, &["totalGold"])).unwrap_or(0.0);
        let opp_gold = opp.as_ref().and_then(|row| json_f64(row, &["totalGold"])).unwrap_or(my_gold);
        let cs = me
            .as_ref()
            .map(|row| json_f64(row, &["minionsKilled"]).unwrap_or(0.0) + json_f64(row, &["jungleMinionsKilled"]).unwrap_or(0.0))
            .unwrap_or(0.0);
        gold_lead.push(ChartPoint { minute, value: my_gold - opp_gold });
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
                if kind == "WARD_PLACED" && json_i32(event, &["creatorId"]).unwrap_or(0) == participant_id {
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
        .map(|death| ward_times.iter().any(|ward| *ward >= death - 2.0 && *ward <= *death))
        .collect();
    (gold_lead, deaths, cs_curve, cs_at_10, wards_before_deaths, first_kill, control_wards)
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

fn is_mid(participant: &Value) -> bool {
    matches!(
        json_str(participant, &["teamPosition", "individualPosition"]).unwrap_or_default().to_uppercase().as_str(),
        "MIDDLE" | "MID"
    )
}

fn opposing_laner(participants: &[Value], team_id: i32, role: &str) -> Option<String> {
    participants.iter().find_map(|participant| {
        let other_team = json_i32(participant, &["teamId"]).unwrap_or(0);
        let other_role = json_str(participant, &["teamPosition", "individualPosition"]).unwrap_or_default();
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
        let other_role = json_str(participant, &["teamPosition", "individualPosition"]).unwrap_or_default();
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
    doc.pointer("/metadata/matchId")
        .and_then(|value| value.as_str())
        .map(|value| value.to_string())
        .or_else(|| json_str(doc, &["matchId", "match_id", "_id"]))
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

fn bson_to_json(doc: Document) -> Value {
    let bson = Bson::Document(doc);
    bson.into_relaxed_extjson()
}
