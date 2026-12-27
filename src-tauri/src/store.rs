use crate::compare::{build_comparisons, ComparisonBundle};
use crate::config::AppConfig;
use crate::models::{ChartPoint, GameRecord};
use crate::mongo::{bson_to_json, index_timelines, records_from_match};
use crate::organize::{
    allowed_puuids, classify_doc, cohort_of, dedup_by_match_id, game_version, match_id, match_link,
    match_payload, nested_timeline, participant_puuid, participant_riot_id, participants, patch_of,
    player_index, tracked_player, DocKind, MatchLink, ParticipantGame, TrackedPlayer,
};
use crate::patch::parse_patch;
use anyhow::{Context, Result};
use futures::TryStreamExt;
use mongodb::bson::{doc, Document};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const MATCH_PARTICIPANTS: &str = "match_participants";
pub const DATA_CATALOG: &str = "data_catalog";
pub const PLAYER_MATCH_LINKS: &str = "player_match_links";

const MATCH_COLLECTIONS: &[&str] = &[
    "matches",
    "match_details",
    "challenger_matches",
    "MatchDetails",
];
const TIMELINE_COLLECTIONS: &[&str] = &["timelines", "match_timelines", "MatchTimelines"];
const PLAYER_COLLECTIONS: &[&str] = &["players", "challenger_players", "tracked_players"];
const LINK_COLLECTIONS: &[&str] = &[
    "player_match_links",
    "match_players",
    "player_matches",
    "challenger_player_matches",
];
const PEER_MATCH_COLLECTIONS: &[&str] = &["peer_matches", "rank_matches", "same_rank_matches"];
const PEER_TIMELINE_COLLECTIONS: &[&str] =
    &["peer_timelines", "rank_timelines", "same_rank_timelines"];
const LOCAL_MATCH_COLLECTIONS: &[&str] = &[
    "local_player_matches",
    "player_matches",
    "user_matches",
    "my_matches",
];
const LOCAL_TIMELINE_COLLECTIONS: &[&str] = &["player_timelines", "user_timelines"];

#[derive(Debug, Clone, Default)]
pub struct OrganizeReport {
    pub database: String,
    pub applied: bool,
    pub match_docs: usize,
    pub unique_matches: usize,
    pub duplicate_matches: usize,
    pub timeline_docs: usize,
    pub unique_timelines: usize,
    pub duplicate_timelines: usize,
    pub players: usize,
    pub links: usize,
    pub participant_games: usize,
    pub patches: Vec<String>,
    pub current_patch: Option<String>,
    pub collections: Vec<String>,
    pub notes: Vec<String>,
}

pub async fn organize_database(db: &Database, apply: bool) -> Result<OrganizeReport> {
    let snapshot = read_snapshot(db).await?;
    let mut report = OrganizeReport {
        database: db.name().to_string(),
        applied: apply,
        match_docs: snapshot.match_docs,
        unique_matches: snapshot.matches.len(),
        duplicate_matches: snapshot.duplicate_matches,
        timeline_docs: snapshot.timeline_docs,
        unique_timelines: snapshot.timelines.len(),
        duplicate_timelines: snapshot.duplicate_timelines,
        players: snapshot.players.len(),
        links: snapshot.links.len(),
        participant_games: snapshot.participants.len(),
        patches: snapshot.patches.clone(),
        current_patch: snapshot.current_patch.clone(),
        collections: snapshot.collections.clone(),
        notes: snapshot.notes.clone(),
    };

    if !apply {
        report.notes.push(
            "Dry run only. Re-run with --apply to write indexes, deduplicate, and rebuild comparison collections."
                .into(),
        );
        return Ok(report);
    }

    if snapshot.duplicate_matches > 0 {
        report.notes.push(format!(
            "Removed {} duplicate match documents after keeping the most complete copy of each matchId.",
            snapshot.duplicate_matches
        ));
    }
    if !snapshot.duplicate_match_ids.is_empty() {
        report.notes.push(format!(
            "Duplicate matchIds: {}",
            snapshot.duplicate_match_ids.join(", ")
        ));
    }
    write_organized(db, &snapshot).await?;
    ensure_indexes(db).await?;
    report
        .notes
        .push("Wrote match_participants, data_catalog, patch fields, and indexes.".into());
    Ok(report)
}

pub async fn load_app_data(db: &Database, config: &AppConfig) -> Result<ComparisonBundle> {
    let snapshot = read_snapshot(db).await?;
    let organized = snapshot
        .collections
        .iter()
        .any(|name| name == MATCH_PARTICIPANTS)
        && !snapshot.stored_participants.is_empty();
    let stored = if organized {
        snapshot.stored_participants.clone()
    } else {
        snapshot.participants.clone()
    };
    let local = crate::compare::games_for_player(
        &snapshot.local_participants,
        &config.riot_id,
        config.puuid.as_deref(),
    )
    .into_iter()
    .cloned()
    .collect::<Vec<_>>();
    Ok(build_comparisons(
        local,
        stored,
        &config.riot_id,
        config.puuid.as_deref(),
        config.rank_tier.as_deref(),
        config.current_patch.as_deref(),
        organized,
        snapshot.matches.len(),
    ))
}

struct Snapshot {
    collections: Vec<String>,
    match_docs: usize,
    timeline_docs: usize,
    duplicate_matches: usize,
    duplicate_match_ids: Vec<String>,
    duplicate_timelines: usize,
    matches: Vec<Value>,
    timelines: Vec<Value>,
    players: Vec<TrackedPlayer>,
    links: Vec<MatchLink>,
    participants: Vec<ParticipantGame>,
    stored_participants: Vec<ParticipantGame>,
    local_participants: Vec<ParticipantGame>,
    patches: Vec<String>,
    current_patch: Option<String>,
    notes: Vec<String>,
    match_collection: String,
    timeline_collection: String,
}

async fn read_snapshot(db: &Database) -> Result<Snapshot> {
    let collections = db.list_collection_names().await.unwrap_or_default();
    let match_collection = first_existing(&collections, MATCH_COLLECTIONS).unwrap_or("matches");
    let timeline_collection =
        first_existing(&collections, TIMELINE_COLLECTIONS).unwrap_or("timelines");

    let raw_matches = read_all(db, match_collection).await?;
    let match_docs = raw_matches.len();
    let deduped_matches = dedup_by_match_id(
        raw_matches
            .into_iter()
            .filter(|doc| classify_doc(doc) == DocKind::Match)
            .collect(),
    );

    let mut peer_matches = Vec::new();
    for name in PEER_MATCH_COLLECTIONS {
        if collections.iter().any(|existing| existing == name) {
            peer_matches.extend(read_all(db, name).await?);
        }
    }
    let peer_deduped = dedup_by_match_id(
        peer_matches
            .into_iter()
            .filter(|doc| classify_doc(doc) == DocKind::Match)
            .collect(),
    );

    let raw_timelines = if collections.iter().any(|name| name == timeline_collection) {
        read_all(db, timeline_collection).await?
    } else {
        Vec::new()
    };
    let timeline_docs = raw_timelines.len();
    let deduped_timelines = dedup_by_match_id(
        raw_timelines
            .into_iter()
            .filter(|doc| classify_doc(doc) == DocKind::Timeline)
            .collect(),
    );
    let mut peer_timelines = Vec::new();
    for name in PEER_TIMELINE_COLLECTIONS {
        if collections.iter().any(|existing| existing == name) {
            peer_timelines.extend(read_all(db, name).await?);
        }
    }
    let peer_timeline_deduped = dedup_by_match_id(peer_timelines);

    let mut players = Vec::new();
    for name in PLAYER_COLLECTIONS {
        if collections.iter().any(|existing| existing == name) {
            for doc in read_all(db, name).await? {
                if let Some(player) = tracked_player(&doc, "challenger") {
                    players.push(player);
                }
            }
        }
    }

    let mut links = Vec::new();
    let mut local_match_docs = Vec::new();
    for name in LINK_COLLECTIONS {
        if !collections.iter().any(|existing| existing == name) {
            continue;
        }
        let docs = read_all(db, name).await?;
        for doc in docs {
            match classify_doc(&doc) {
                DocKind::Link => {
                    if let Some(link) = match_link(&doc) {
                        links.push(link);
                    }
                }
                DocKind::Match if LOCAL_MATCH_COLLECTIONS.contains(&name) => {
                    local_match_docs.push(doc);
                }
                _ => {}
            }
        }
    }
    for name in LOCAL_MATCH_COLLECTIONS {
        if collections.iter().any(|existing| existing == name) && !LINK_COLLECTIONS.contains(name) {
            local_match_docs.extend(read_all(db, name).await?);
        }
    }
    let local_deduped = dedup_by_match_id(
        local_match_docs
            .into_iter()
            .filter(|doc| classify_doc(doc) == DocKind::Match)
            .collect(),
    );

    let mut local_timelines = Vec::new();
    for name in LOCAL_TIMELINE_COLLECTIONS {
        if collections.iter().any(|existing| existing == name) {
            local_timelines.extend(read_all(db, name).await?);
        }
    }
    let local_timeline_deduped = dedup_by_match_id(local_timelines);

    let mut notes = Vec::new();
    if players.is_empty() && links.is_empty() {
        notes.push(
            "No players or player-match links were found. Comparison rows will include every participant until tracked players are stored."
                .into(),
        );
    }

    let mut all_matches = deduped_matches.kept.clone();
    all_matches.extend(peer_deduped.kept.clone());
    let mut all_timelines = deduped_timelines.kept.clone();
    all_timelines.extend(peer_timeline_deduped.kept.clone());
    all_timelines.extend(harvest_nested_timelines(&deduped_matches.kept));
    all_timelines.extend(harvest_nested_timelines(&peer_deduped.kept));
    let all_timelines = dedup_by_match_id(all_timelines).kept;
    let timeline_map = index_timelines(&all_timelines);

    let mut participants = flatten_matches(
        &deduped_matches.kept,
        &timeline_map,
        &players,
        &links,
        "challenger",
    );
    participants.extend(flatten_matches(
        &peer_deduped.kept,
        &timeline_map,
        &players,
        &links,
        "peer",
    ));

    let local_timeline_map = index_timelines(&local_timeline_deduped.kept);
    let local_participants =
        flatten_matches(&local_deduped.kept, &local_timeline_map, &[], &[], "local");

    let stored_participants = if collections.iter().any(|name| name == MATCH_PARTICIPANTS) {
        read_participant_collection(db).await?
    } else {
        Vec::new()
    };

    let mut patches: Vec<String> = all_matches.iter().filter_map(patch_of).collect();
    patches.sort_by_key(|patch| crate::patch::patch_sort_key(patch));
    patches.dedup();
    let current_patch = crate::patch::newest_patch(patches.iter().map(String::as_str));

    Ok(Snapshot {
        collections,
        match_docs,
        timeline_docs,
        duplicate_matches: match_docs
            .saturating_sub(deduped_matches.kept.len() + deduped_matches.missing_id),
        duplicate_match_ids: deduped_matches.duplicate_ids,
        duplicate_timelines: timeline_docs.saturating_sub(deduped_timelines.kept.len()),
        matches: all_matches,
        timelines: all_timelines,
        players,
        links,
        participants,
        stored_participants,
        local_participants,
        patches,
        current_patch,
        notes,
        match_collection: match_collection.to_string(),
        timeline_collection: timeline_collection.to_string(),
    })
}

fn flatten_matches(
    matches: &[Value],
    timelines: &HashMap<String, Value>,
    players: &[TrackedPlayer],
    links: &[MatchLink],
    default_cohort: &str,
) -> Vec<ParticipantGame> {
    let players_by_puuid = player_index(players);
    let mut out = Vec::new();
    for doc in matches {
        let Some(id) = match_id(doc) else { continue };
        let records = records_from_match(doc, timelines, None, None);
        let parts = participants(doc);
        let allowed = allowed_puuids(&id, links, players);
        let version = game_version(doc).unwrap_or_default();
        let patch = patch_of(doc)
            .or_else(|| parse_patch(&version))
            .unwrap_or_default();
        let payload = match_payload(doc);
        let queue_id = payload
            .pointer("/info/queueId")
            .and_then(|value| value.as_i64())
            .or_else(|| payload.get("queueId").and_then(|value| value.as_i64()))
            .or_else(|| doc.get("queueId").and_then(|value| value.as_i64()))
            .unwrap_or(0) as i32;
        let cohort = cohort_of(doc, default_cohort);
        for (index, record) in records.into_iter().enumerate() {
            let participant = parts.get(index);
            let puuid = participant.and_then(participant_puuid).unwrap_or_default();
            if let Some(allowed) = &allowed {
                if puuid.is_empty() || !allowed.contains(&puuid) {
                    continue;
                }
            }
            let tracked = players_by_puuid.get(&puuid);
            let riot_id = tracked
                .map(|player| player.riot_id.clone())
                .filter(|value| !value.is_empty())
                .or_else(|| participant.map(participant_riot_id))
                .unwrap_or_default();
            out.push(ParticipantGame {
                match_id: id.clone(),
                puuid,
                riot_id,
                cohort: tracked
                    .map(|player| player.cohort.clone())
                    .unwrap_or_else(|| cohort.clone()),
                rank_tier: tracked.and_then(|player| player.rank_tier.clone()),
                rank_division: tracked.and_then(|player| player.rank_division.clone()),
                patch: patch.clone(),
                game_version: version.clone(),
                queue_id,
                record,
            });
        }
    }
    out
}

async fn write_organized(db: &Database, snapshot: &Snapshot) -> Result<()> {
    tag_raw_docs(db, &snapshot.match_collection, &snapshot.matches).await?;
    if snapshot
        .collections
        .iter()
        .any(|name| name == &snapshot.timeline_collection)
    {
        tag_raw_docs(db, &snapshot.timeline_collection, &snapshot.timelines).await?;
    }
    delete_duplicate_matches(db, &snapshot.match_collection, &snapshot.matches).await?;
    if snapshot
        .collections
        .iter()
        .any(|name| name == &snapshot.timeline_collection)
    {
        delete_duplicate_matches(db, &snapshot.timeline_collection, &snapshot.timelines).await?;
    }

    let participants = db.collection::<Document>(MATCH_PARTICIPANTS);
    participants.delete_many(doc! {}).await?;
    if !snapshot.participants.is_empty() {
        let docs: Vec<Document> = snapshot
            .participants
            .iter()
            .map(participant_to_doc)
            .collect();
        participants.insert_many(docs).await?;
    }

    if !snapshot.links.is_empty()
        && !snapshot
            .collections
            .iter()
            .any(|name| LINK_COLLECTIONS.contains(&name.as_str()) && name != "player_matches")
    {
        let links = db.collection::<Document>(PLAYER_MATCH_LINKS);
        links.delete_many(doc! {}).await?;
        let docs: Vec<Document> = snapshot
            .links
            .iter()
            .map(|link| doc! { "matchId": &link.match_id, "puuid": &link.puuid })
            .collect();
        if !docs.is_empty() {
            links.insert_many(docs).await?;
        }
    }

    let catalog = db.collection::<Document>(DATA_CATALOG);
    catalog
        .replace_one(
            doc! { "_id": "lol_coaching" },
            doc! {
                "_id": "lol_coaching",
                "uniqueMatches": snapshot.matches.len() as i32,
                "uniqueTimelines": snapshot.timelines.len() as i32,
                "players": snapshot.players.len() as i32,
                "links": snapshot.links.len() as i32,
                "participantGames": snapshot.participants.len() as i32,
                "patches": snapshot.patches.clone(),
                "currentPatch": snapshot.current_patch.clone(),
                "updatedAtMs": chrono::Utc::now().timestamp_millis(),
            },
        )
        .upsert(true)
        .await?;
    Ok(())
}

async fn tag_raw_docs(db: &Database, collection: &str, docs: &[Value]) -> Result<()> {
    let coll = db.collection::<Document>(collection);
    for doc in docs {
        let Some(id) = match_id(doc) else { continue };
        let version = game_version(doc).unwrap_or_default();
        let patch = patch_of(doc)
            .or_else(|| parse_patch(&version))
            .unwrap_or_default();
        coll.update_many(
            match_filter(&id),
            doc! { "$set": { "matchId": &id, "patch": &patch, "gameVersion": &version } },
        )
        .await?;
    }
    Ok(())
}

async fn delete_duplicate_matches(db: &Database, collection: &str, kept: &[Value]) -> Result<()> {
    let coll = db.collection::<Document>(collection);
    let keep_ids: HashSet<String> = kept.iter().filter_map(match_id).collect();
    let mut cursor = coll.find(doc! {}).await?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut delete_ids = Vec::new();
    while let Some(doc) = cursor.try_next().await? {
        let json = bson_to_json(doc.clone());
        let Some(id) = match_id(&json) else { continue };
        if !keep_ids.contains(&id) {
            if let Some(oid) = doc.get("_id") {
                delete_ids.push(oid.clone());
            }
            continue;
        }
        if !seen.insert(id) {
            if let Some(oid) = doc.get("_id") {
                delete_ids.push(oid.clone());
            }
        }
    }
    for id in delete_ids {
        coll.delete_one(doc! { "_id": id }).await?;
    }
    Ok(())
}

pub async fn ensure_indexes(db: &Database) -> Result<()> {
    create_unique(db, "matches", doc! { "matchId": 1 }, "uniq_match_id").await?;
    create_index(
        db,
        "matches",
        doc! { "patch": 1, "info.gameEndTimestamp": -1 },
        "patch_ended",
    )
    .await?;
    create_unique(
        db,
        "timelines",
        doc! { "matchId": 1 },
        "uniq_timeline_match_id",
    )
    .await?;
    create_unique(db, "players", doc! { "puuid": 1 }, "uniq_player_puuid").await?;
    create_index(
        db,
        "players",
        doc! { "rankTier": 1, "cohort": 1 },
        "player_rank_cohort",
    )
    .await?;
    create_unique(
        db,
        MATCH_PARTICIPANTS,
        doc! { "matchId": 1, "puuid": 1 },
        "uniq_participant_match",
    )
    .await?;
    create_index(
        db,
        MATCH_PARTICIPANTS,
        doc! { "cohort": 1, "champion": 1, "role": 1, "patch": 1, "endedAtMs": -1 },
        "compare_cohort_champ_role_patch",
    )
    .await?;
    create_index(
        db,
        MATCH_PARTICIPANTS,
        doc! { "puuid": 1, "endedAtMs": -1 },
        "player_recent",
    )
    .await?;
    create_index(
        db,
        MATCH_PARTICIPANTS,
        doc! { "rankTier": 1, "champion": 1, "role": 1, "patch": 1 },
        "compare_rank_champ_role_patch",
    )
    .await?;
    create_unique(
        db,
        PLAYER_MATCH_LINKS,
        doc! { "matchId": 1, "puuid": 1 },
        "uniq_link_match_player",
    )
    .await?;
    Ok(())
}

async fn create_unique(db: &Database, collection: &str, keys: Document, name: &str) -> Result<()> {
    if !collection_exists(db, collection).await?
        && collection != MATCH_PARTICIPANTS
        && collection != PLAYER_MATCH_LINKS
        && collection != DATA_CATALOG
    {
        return Ok(());
    }
    let model = IndexModel::builder()
        .keys(keys)
        .options(
            IndexOptions::builder()
                .unique(true)
                .name(name.to_string())
                .sparse(true)
                .build(),
        )
        .build();
    db.collection::<Document>(collection)
        .create_index(model)
        .await
        .with_context(|| format!("creating unique index {name} on {collection}"))?;
    Ok(())
}

async fn create_index(db: &Database, collection: &str, keys: Document, name: &str) -> Result<()> {
    if !collection_exists(db, collection).await? && collection != MATCH_PARTICIPANTS {
        return Ok(());
    }
    let model = IndexModel::builder()
        .keys(keys)
        .options(IndexOptions::builder().name(name.to_string()).build())
        .build();
    db.collection::<Document>(collection)
        .create_index(model)
        .await
        .with_context(|| format!("creating index {name} on {collection}"))?;
    Ok(())
}

async fn collection_exists(db: &Database, name: &str) -> Result<bool> {
    Ok(db
        .list_collection_names()
        .await?
        .iter()
        .any(|existing| existing == name))
}

async fn read_all(db: &Database, name: &str) -> Result<Vec<Value>> {
    if !collection_exists(db, name).await? {
        return Ok(Vec::new());
    }
    let collection: Collection<Document> = db.collection(name);
    let mut cursor = collection.find(doc! {}).await?;
    let mut out = Vec::new();
    while let Some(doc) = cursor.try_next().await? {
        out.push(bson_to_json(doc));
    }
    Ok(out)
}

async fn read_participant_collection(db: &Database) -> Result<Vec<ParticipantGame>> {
    let docs = read_all(db, MATCH_PARTICIPANTS).await?;
    Ok(docs.iter().filter_map(participant_from_json).collect())
}

fn participant_to_doc(game: &ParticipantGame) -> Document {
    doc! {
        "matchId": &game.match_id,
        "puuid": &game.puuid,
        "riotId": &game.riot_id,
        "cohort": &game.cohort,
        "rankTier": game.rank_tier.clone(),
        "rankDivision": game.rank_division.clone(),
        "patch": &game.patch,
        "gameVersion": &game.game_version,
        "queueId": game.queue_id,
        "champion": &game.record.champion,
        "opponent": &game.record.opponent,
        "role": &game.record.role,
        "queue": &game.record.queue,
        "won": game.record.won,
        "kills": game.record.kills,
        "deaths": game.record.deaths,
        "assists": game.record.assists,
        "cs": game.record.cs,
        "gold": game.record.gold,
        "vision": game.record.vision,
        "damageShare": game.record.damage_share,
        "killParticipation": game.record.kill_participation,
        "controlWards": game.record.control_wards,
        "csAt10": game.record.cs_at_10,
        "durationSecs": game.record.duration_secs,
        "endedAtMs": game.record.ended_at_ms,
        "items": game.record.items.iter().map(|id| *id as i32).collect::<Vec<_>>(),
        "goldLead": points_to_bson(&game.record.gold_lead),
        "deathMinutes": game.record.death_minutes.clone(),
        "csCurve": points_to_bson(&game.record.cs_curve),
        "wardsBeforeDeaths": game.record.wards_before_deaths.clone(),
        "firstKillMinute": game.record.first_kill_minute,
    }
}

fn participant_from_json(doc: &Value) -> Option<ParticipantGame> {
    let match_id = crate::organize::json_str(doc, &["matchId"])?;
    Some(ParticipantGame {
        match_id: match_id.clone(),
        puuid: crate::organize::json_str(doc, &["puuid"]).unwrap_or_default(),
        riot_id: crate::organize::json_str(doc, &["riotId"]).unwrap_or_default(),
        cohort: crate::organize::json_str(doc, &["cohort"]).unwrap_or_else(|| "challenger".into()),
        rank_tier: crate::organize::json_str(doc, &["rankTier"]),
        rank_division: crate::organize::json_str(doc, &["rankDivision"]),
        patch: crate::organize::json_str(doc, &["patch"]).unwrap_or_default(),
        game_version: crate::organize::json_str(doc, &["gameVersion"]).unwrap_or_default(),
        queue_id: crate::organize::json_i64(doc, &["queueId"]).unwrap_or(0) as i32,
        record: GameRecord {
            match_id,
            champion: crate::organize::json_str(doc, &["champion"])
                .unwrap_or_else(|| "Unknown".into()),
            opponent: crate::organize::json_str(doc, &["opponent"])
                .unwrap_or_else(|| "opponent".into()),
            role: crate::organize::json_str(doc, &["role"]).unwrap_or_else(|| "Mid lane".into()),
            queue: crate::organize::json_str(doc, &["queue"]).unwrap_or_else(|| "Match".into()),
            won: doc
                .get("won")
                .and_then(|value| value.as_bool())
                .unwrap_or(false),
            kills: crate::organize::json_i64(doc, &["kills"]).unwrap_or(0) as i32,
            deaths: crate::organize::json_i64(doc, &["deaths"]).unwrap_or(0) as i32,
            assists: crate::organize::json_i64(doc, &["assists"]).unwrap_or(0) as i32,
            cs: crate::organize::json_i64(doc, &["cs"]).unwrap_or(0) as i32,
            gold: crate::organize::json_i64(doc, &["gold"]).unwrap_or(0) as i32,
            vision: crate::organize::json_i64(doc, &["vision"]).unwrap_or(0) as i32,
            damage_share: doc
                .get("damageShare")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0),
            kill_participation: doc
                .get("killParticipation")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0),
            control_wards: crate::organize::json_i64(doc, &["controlWards"]).unwrap_or(0) as i32,
            cs_at_10: crate::organize::json_i64(doc, &["csAt10"]).map(|value| value as i32),
            duration_secs: crate::organize::json_i64(doc, &["durationSecs"]).unwrap_or(0) as i32,
            ended_at_ms: crate::organize::json_i64(doc, &["endedAtMs"]).unwrap_or(0),
            items: doc
                .get("items")
                .and_then(|value| value.as_array())
                .map(|rows| {
                    rows.iter()
                        .filter_map(|value| {
                            value
                                .as_i64()
                                .or_else(|| value.as_u64().map(|num| num as i64))
                        })
                        .map(|value| value as u32)
                        .collect()
                })
                .unwrap_or_default(),
            gold_lead: points_from_json(doc.get("goldLead")),
            death_minutes: doc
                .get("deathMinutes")
                .and_then(|value| value.as_array())
                .map(|rows| rows.iter().filter_map(|value| value.as_f64()).collect())
                .unwrap_or_default(),
            cs_curve: points_from_json(doc.get("csCurve")),
            wards_before_deaths: doc
                .get("wardsBeforeDeaths")
                .and_then(|value| value.as_array())
                .map(|rows| rows.iter().filter_map(|value| value.as_bool()).collect())
                .unwrap_or_default(),
            first_kill_minute: doc.get("firstKillMinute").and_then(|value| value.as_f64()),
            dragon_fight: None,
            enemies: Vec::new(),
            kill_events: vec![],
            death_events: vec![],
        },
    })
}

fn points_to_bson(points: &[ChartPoint]) -> Vec<Document> {
    points
        .iter()
        .map(|point| doc! { "minute": point.minute, "value": point.value })
        .collect()
}

fn points_from_json(value: Option<&Value>) -> Vec<ChartPoint> {
    value
        .and_then(|value| value.as_array())
        .map(|rows| {
            rows.iter()
                .map(|row| ChartPoint {
                    minute: row
                        .get("minute")
                        .and_then(|value| value.as_f64())
                        .unwrap_or(0.0),
                    value: row
                        .get("value")
                        .and_then(|value| value.as_f64())
                        .unwrap_or(0.0),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn match_filter(match_id: &str) -> Document {
    doc! {
        "$or": [
            { "matchId": match_id },
            { "metadata.matchId": match_id },
            { "match.metadata.matchId": match_id },
            { "timeline.metadata.matchId": match_id },
            { "match_id": match_id }
        ]
    }
}

fn first_existing<'a>(existing: &[String], names: &'a [&'a str]) -> Option<&'a str> {
    names
        .iter()
        .copied()
        .find(|name| existing.iter().any(|value| value == name))
}

fn harvest_nested_timelines(matches: &[Value]) -> Vec<Value> {
    matches.iter().filter_map(nested_timeline).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn flatten_reads_nested_collector_kaisa_bot_matches() {
        let doc = json!({
            "match": {
                "metadata": { "matchId": "NA1_KAISA" },
                "info": {
                    "gameVersion": "15.24.1.1",
                    "gameDuration": 1800,
                    "gameEndTimestamp": 2000,
                    "queueId": 420,
                    "participants": [
                        {
                            "puuid": "chall-1",
                            "championName": "Kaisa",
                            "teamPosition": "BOTTOM",
                            "participantId": 1,
                            "teamId": 100,
                            "kills": 7,
                            "deaths": 1,
                            "assists": 5,
                            "totalMinionsKilled": 230,
                            "neutralMinionsKilled": 10,
                            "goldEarned": 13500,
                            "visionScore": 20,
                            "totalDamageDealtToChampions": 25000
                        },
                        {
                            "puuid": "opp",
                            "championName": "Jinx",
                            "teamPosition": "BOTTOM",
                            "participantId": 6,
                            "teamId": 200,
                            "totalDamageDealtToChampions": 15000
                        }
                    ]
                }
            },
            "timeline": {
                "metadata": { "matchId": "NA1_KAISA" },
                "info": {
                    "frames": [
                        {
                            "timestamp": 600000,
                            "participantFrames": {
                                "1": { "minionsKilled": 80, "jungleMinionsKilled": 4, "totalGold": 4200 },
                                "6": { "minionsKilled": 70, "jungleMinionsKilled": 1, "totalGold": 3600 }
                            },
                            "events": []
                        }
                    ]
                }
            }
        });
        assert_eq!(classify_doc(&doc), DocKind::Match);
        let timelines = index_timelines(&harvest_nested_timelines(&[doc.clone()]));
        let rows = flatten_matches(&[doc], &timelines, &[], &[], "challenger");
        let kaisa = rows
            .iter()
            .find(|row| row.record.champion == "Kaisa")
            .expect("Kaisa row");
        assert_eq!(kaisa.record.role, "Bot");
        assert_eq!(kaisa.cohort, "challenger");
        assert_eq!(kaisa.record.cs_at_10, Some(84));
        assert_eq!(kaisa.queue_id, 420);
        assert_eq!(kaisa.patch, "15.24");
    }
}
