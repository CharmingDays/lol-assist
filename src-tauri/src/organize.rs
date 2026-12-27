use crate::models::GameRecord;
use crate::patch::parse_patch;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    Match,
    Timeline,
    Link,
    Player,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct TrackedPlayer {
    pub puuid: String,
    pub riot_id: String,
    pub rank_tier: Option<String>,
    pub rank_division: Option<String>,
    pub cohort: String,
}

#[derive(Debug, Clone)]
pub struct MatchLink {
    pub match_id: String,
    pub puuid: String,
}

#[derive(Debug, Clone)]
pub struct ParticipantGame {
    pub match_id: String,
    pub puuid: String,
    pub riot_id: String,
    pub cohort: String,
    pub rank_tier: Option<String>,
    pub rank_division: Option<String>,
    pub patch: String,
    pub game_version: String,
    pub queue_id: i32,
    pub record: GameRecord,
}

#[derive(Debug, Clone, Default)]
pub struct DedupResult {
    pub kept: Vec<Value>,
    pub duplicate_ids: Vec<String>,
    pub missing_id: usize,
}

pub fn classify_doc(doc: &Value) -> DocKind {
    if looks_like_timeline(doc) {
        return DocKind::Timeline;
    }
    if looks_like_match(doc) {
        return DocKind::Match;
    }
    if looks_like_link(doc) {
        return DocKind::Link;
    }
    if looks_like_player(doc) {
        return DocKind::Player;
    }
    DocKind::Unknown
}

pub fn looks_like_match(doc: &Value) -> bool {
    let info = doc.get("info").unwrap_or(doc);
    info.get("participants")
        .and_then(|value| value.as_array())
        .map(|rows| !rows.is_empty())
        .unwrap_or(false)
}

pub fn looks_like_timeline(doc: &Value) -> bool {
    let info = doc.get("info").unwrap_or(doc);
    info.get("frames")
        .and_then(|value| value.as_array())
        .map(|rows| !rows.is_empty())
        .unwrap_or(false)
}

pub fn looks_like_link(doc: &Value) -> bool {
    match_id(doc).is_some()
        && puuid(doc).is_some()
        && !looks_like_match(doc)
        && !looks_like_timeline(doc)
}

pub fn looks_like_player(doc: &Value) -> bool {
    puuid(doc).is_some() && match_id(doc).is_none() && !looks_like_match(doc)
}

pub fn match_id(doc: &Value) -> Option<String> {
    doc.pointer("/metadata/matchId")
        .and_then(|value| value.as_str())
        .map(str::to_string)
        .or_else(|| json_str(doc, &["matchId", "match_id"]))
        .or_else(|| {
            json_i64(doc, &["gameId"]).map(|game_id| {
                let platform = json_str(doc, &["platformId"]).unwrap_or_else(|| "NA1".into());
                format!("{platform}_{game_id}")
            })
        })
        .or_else(|| {
            doc.get("_id").and_then(|value| {
                value
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| value.as_i64().map(|num| num.to_string()))
            })
        })
}

pub fn game_version(doc: &Value) -> Option<String> {
    let info = doc.get("info").unwrap_or(doc);
    json_str(info, &["gameVersion"])
        .or_else(|| json_str(doc, &["gameVersion", "game_version", "patch"]))
}

pub fn patch_of(doc: &Value) -> Option<String> {
    json_str(doc, &["patch"])
        .and_then(|value| parse_patch(&value).or(Some(value)))
        .or_else(|| game_version(doc).and_then(|version| parse_patch(&version)))
}

pub fn puuid(doc: &Value) -> Option<String> {
    json_str(doc, &["puuid", "playerPuuid", "player_puuid"]).or_else(|| {
        doc.pointer("/player/puuid")
            .and_then(|value| value.as_str())
            .map(str::to_string)
    })
}

pub fn riot_id_of_player(doc: &Value) -> String {
    if let Some(riot_id) = json_str(doc, &["riotId", "riot_id"]) {
        return riot_id;
    }
    let name = json_str(doc, &["gameName", "riotIdGameName", "summonerName"]).unwrap_or_default();
    let tag = json_str(doc, &["tagLine", "riotIdTagline"]).unwrap_or_default();
    if name.is_empty() {
        String::new()
    } else if tag.is_empty() {
        name
    } else {
        format!("{name}#{tag}")
    }
}

pub fn rank_tier(doc: &Value) -> Option<String> {
    json_str(doc, &["rankTier", "tier", "rank"]).and_then(|value| {
        let upper = value.to_uppercase();
        if matches!(upper.as_str(), "I" | "II" | "III" | "IV") {
            None
        } else {
            Some(upper)
        }
    })
}

pub fn rank_division(doc: &Value) -> Option<String> {
    json_str(doc, &["rankDivision", "rank", "division"]).and_then(|value| {
        let upper = value.to_uppercase();
        if matches!(upper.as_str(), "I" | "II" | "III" | "IV") {
            Some(upper)
        } else {
            None
        }
    })
}

pub fn cohort_of(doc: &Value, fallback: &str) -> String {
    json_str(doc, &["cohort", "source", "sample"])
        .map(|value| normalize_cohort(&value))
        .unwrap_or_else(|| fallback.to_string())
}

pub fn normalize_cohort(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "challenger" | "chall" => "challenger".into(),
        "peer" | "same_rank" | "same-rank" | "rank" => "peer".into(),
        "local" | "player" | "self" => "local".into(),
        other if other.is_empty() => "unknown".into(),
        other => other.to_string(),
    }
}

pub fn tracked_player(doc: &Value, default_cohort: &str) -> Option<TrackedPlayer> {
    let puuid = puuid(doc)?;
    let rank_tier = rank_tier(doc);
    let cohort = if rank_tier.as_deref() == Some("CHALLENGER") {
        "challenger".into()
    } else {
        cohort_of(doc, default_cohort)
    };
    Some(TrackedPlayer {
        puuid,
        riot_id: riot_id_of_player(doc),
        rank_tier,
        rank_division: rank_division(doc),
        cohort,
    })
}

pub fn match_link(doc: &Value) -> Option<MatchLink> {
    Some(MatchLink {
        match_id: match_id(doc)?,
        puuid: puuid(doc)?,
    })
}

pub fn completeness(doc: &Value) -> i32 {
    let mut score = 0;
    if looks_like_match(doc) {
        score += 4;
    }
    if looks_like_timeline(doc) {
        score += 4;
    }
    if game_version(doc).is_some() {
        score += 2;
    }
    if patch_of(doc).is_some() {
        score += 1;
    }
    let info = doc.get("info").unwrap_or(doc);
    if json_i64(info, &["gameEndTimestamp", "gameCreation"]).unwrap_or(0) > 0 {
        score += 1;
    }
    score
}

pub fn dedup_by_match_id(docs: Vec<Value>) -> DedupResult {
    let mut best: HashMap<String, Value> = HashMap::new();
    let mut duplicate_ids = Vec::new();
    let mut missing_id = 0;
    for doc in docs {
        let Some(id) = match_id(&doc) else {
            missing_id += 1;
            continue;
        };
        match best.get(&id) {
            Some(existing) if completeness(existing) > completeness(&doc) => {
                duplicate_ids.push(id);
            }
            Some(_) => {
                duplicate_ids.push(id.clone());
                best.insert(id, doc);
            }
            None => {
                best.insert(id, doc);
            }
        }
    }
    let mut kept: Vec<Value> = best.into_values().collect();
    kept.sort_by(|a, b| match_id(a).cmp(&match_id(b)));
    duplicate_ids.sort();
    duplicate_ids.dedup();
    DedupResult {
        kept,
        duplicate_ids,
        missing_id,
    }
}

#[allow(dead_code)]
pub fn participant_puuids(doc: &Value) -> Vec<String> {
    participants(doc)
        .iter()
        .filter_map(participant_puuid)
        .collect()
}

pub fn participant_puuid(participant: &Value) -> Option<String> {
    json_str(participant, &["puuid"]).or_else(|| {
        participant
            .pointer("/player/puuid")
            .and_then(|value| value.as_str())
            .map(str::to_string)
    })
}

pub fn participant_riot_id(participant: &Value) -> String {
    let name =
        json_str(participant, &["riotIdGameName", "summonerName", "gameName"]).unwrap_or_default();
    let tag = json_str(participant, &["riotIdTagline", "tagLine"]).unwrap_or_default();
    if name.is_empty() {
        String::new()
    } else if tag.is_empty() {
        name
    } else {
        format!("{name}#{tag}")
    }
}

pub fn participants(doc: &Value) -> Vec<Value> {
    let info = doc.get("info").unwrap_or(doc);
    if let Some(rows) = info.get("participants").and_then(|value| value.as_array()) {
        if rows.iter().any(|row| row.get("stats").is_some()) {
            return merge_lcu_identities(doc, rows);
        }
        return rows.clone();
    }
    Vec::new()
}

fn merge_lcu_identities(doc: &Value, participants: &[Value]) -> Vec<Value> {
    let identities = doc
        .get("participantIdentities")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    participants
        .iter()
        .map(|participant| {
            let mut merged = participant.clone();
            let stats = participant.get("stats").cloned().unwrap_or(Value::Null);
            if let Some(obj) = merged.as_object_mut() {
                if let Some(stats_obj) = stats.as_object() {
                    for (key, value) in stats_obj {
                        obj.entry(key.clone()).or_insert(value.clone());
                    }
                }
                if let Some(lane) = participant.pointer("/timeline/lane").cloned() {
                    obj.entry("teamPosition").or_insert(lane);
                }
            }
            let participant_id = json_i64(participant, &["participantId"]).unwrap_or(0);
            if let Some(identity) = identities
                .iter()
                .find(|row| json_i64(row, &["participantId"]).unwrap_or(-1) == participant_id)
            {
                if let Some(obj) = merged.as_object_mut() {
                    if let Some(puuid) = identity.pointer("/player/puuid").cloned() {
                        obj.entry("puuid").or_insert(puuid);
                    }
                    if let Some(name) = identity.pointer("/player/gameName").cloned() {
                        obj.entry("riotIdGameName").or_insert(name);
                    }
                    if let Some(tag) = identity.pointer("/player/tagLine").cloned() {
                        obj.entry("riotIdTagline").or_insert(tag);
                    }
                }
            }
            merged
        })
        .collect()
}

pub fn allowed_puuids(
    match_id: &str,
    links: &[MatchLink],
    players: &[TrackedPlayer],
) -> Option<HashSet<String>> {
    let linked: HashSet<String> = links
        .iter()
        .filter(|link| link.match_id == match_id)
        .map(|link| link.puuid.clone())
        .collect();
    if !linked.is_empty() {
        return Some(linked);
    }
    if !players.is_empty() {
        return Some(players.iter().map(|player| player.puuid.clone()).collect());
    }
    None
}

pub fn player_index(players: &[TrackedPlayer]) -> HashMap<String, TrackedPlayer> {
    players
        .iter()
        .cloned()
        .map(|player| (player.puuid.clone(), player))
        .collect()
}

pub fn json_str(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(found) = value.get(*key) {
            if let Some(text) = found.as_str() {
                if !text.is_empty() {
                    return Some(text.to_string());
                }
            }
            if let Some(num) = found.as_i64() {
                return Some(num.to_string());
            }
        }
    }
    None
}

pub fn json_i64(value: &Value, keys: &[&str]) -> Option<i64> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn match_doc(id: &str, version: &str, extra_cs: i32) -> Value {
        json!({
            "metadata": { "matchId": id },
            "info": {
                "gameVersion": version,
                "gameDuration": 1800,
                "gameEndTimestamp": 1000,
                "queueId": 420,
                "participants": [
                    { "puuid": "p1", "championName": "Ahri", "teamPosition": "MIDDLE", "totalMinionsKilled": extra_cs }
                ]
            }
        })
    }

    #[test]
    fn classifies_match_timeline_link_and_player() {
        assert_eq!(
            classify_doc(&match_doc("NA1_1", "15.24.1", 10)),
            DocKind::Match
        );
        assert_eq!(
            classify_doc(
                &json!({"metadata": {"matchId": "NA1_1"}, "info": {"frames": [{"timestamp": 0}]}})
            ),
            DocKind::Timeline
        );
        assert_eq!(
            classify_doc(&json!({"matchId": "NA1_1", "puuid": "p1"})),
            DocKind::Link
        );
        assert_eq!(
            classify_doc(&json!({"puuid": "p1", "tier": "CHALLENGER"})),
            DocKind::Player
        );
    }

    #[test]
    fn dedup_keeps_the_more_complete_match() {
        let thin = json!({ "metadata": { "matchId": "NA1_1" }, "info": { "participants": [{ "puuid": "p1" }] } });
        let full = match_doc("NA1_1", "15.24.1.1", 80);
        let other = match_doc("NA1_2", "15.23.1.1", 70);
        let result = dedup_by_match_id(vec![thin, full.clone(), other]);
        assert_eq!(result.kept.len(), 2);
        assert_eq!(result.duplicate_ids, vec!["NA1_1"]);
        let kept = result
            .kept
            .iter()
            .find(|doc| match_id(doc).as_deref() == Some("NA1_1"))
            .unwrap();
        assert_eq!(game_version(kept).as_deref(), Some("15.24.1.1"));
    }

    #[test]
    fn participant_puuids_reads_match_v5_rows() {
        let doc = match_doc("NA1_1", "15.24.1", 10);
        assert_eq!(participant_puuids(&doc), vec!["p1"]);
    }

    #[test]
    fn links_limit_participants_to_tracked_players() {
        let links = vec![MatchLink {
            match_id: "NA1_1".into(),
            puuid: "p1".into(),
        }];
        let allowed = allowed_puuids("NA1_1", &links, &[]).unwrap();
        assert!(allowed.contains("p1"));
        assert_eq!(allowed.len(), 1);
    }
}
