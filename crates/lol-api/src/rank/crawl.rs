use crate::error::{ApiError, Result};
use crate::lcu::LcuClient;
use crate::rank::patch::{
    current_patch_from_versions, game_version_from_match, patch_from_game_version,
};
use crate::rank::store::{match_id_of, RankStore};
use crate::riot::{LeagueEntryDto, MatchQuery, RiotApi};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::sleep;

const SOLO_QUEUE: &str = "RANKED_SOLO_5x5";
const SOLO_QUEUE_ID: u32 = 420;
pub const MIN_COMPARISON_MATCHES: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalRank {
    pub queue: String,
    pub tier: String,
    pub division: String,
    pub league_points: i64,
}

impl LocalRank {
    pub fn is_apex(&self) -> bool {
        matches!(
            self.tier.to_ascii_uppercase().as_str(),
            "MASTER" | "GRANDMASTER" | "CHALLENGER"
        )
    }

    pub fn label(&self) -> String {
        if self.is_apex() || self.division.is_empty() {
            self.tier.clone()
        } else {
            format!("{} {}", self.tier, self.division)
        }
    }
}

#[derive(Debug, Clone)]
pub struct RankCrawlConfig {
    pub max_players: usize,
    pub matches_per_player: usize,
    pub min_matches: usize,
    pub include_timelines: bool,
    pub queue: String,
}

impl Default for RankCrawlConfig {
    fn default() -> Self {
        Self {
            max_players: 30,
            matches_per_player: 10,
            min_matches: MIN_COMPARISON_MATCHES,
            include_timelines: true,
            queue: SOLO_QUEUE.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankCrawlReport {
    pub puuid: String,
    pub riot_id: String,
    pub rank: LocalRank,
    pub players_considered: usize,
    pub matches_fetched: usize,
    pub matches_reused: usize,
    pub matches_collected: usize,
    pub target_matches: usize,
    pub shortfall: usize,
    pub enough: bool,
    pub timelines_fetched: usize,
    pub timelines_reused: usize,
    pub current_patch: Option<String>,
    pub match_patches: Vec<String>,
}

pub fn rank_from_lcu_stats(stats: &Value, queue: &str) -> Option<LocalRank> {
    if let Some(entry) = stats.pointer(&format!("/queueMap/{queue}")) {
        return rank_from_entry(entry, queue);
    }
    if let Some(queues) = stats.get("queues").and_then(|value| value.as_array()) {
        for entry in queues {
            let queue_type = entry
                .get("queueType")
                .and_then(|value| value.as_str())
                .unwrap_or("");
            if queue_type.eq_ignore_ascii_case(queue) {
                return rank_from_entry(entry, queue);
            }
        }
    }
    None
}

fn rank_from_entry(entry: &Value, queue: &str) -> Option<LocalRank> {
    let tier = entry
        .get("tier")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if tier.is_empty() || tier.eq_ignore_ascii_case("NONE") || tier.eq_ignore_ascii_case("UNRANKED")
    {
        return None;
    }
    let division = entry
        .get("division")
        .or_else(|| entry.get("rank"))
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let league_points = entry
        .get("leaguePoints")
        .and_then(|value| value.as_i64())
        .unwrap_or(0);
    Some(LocalRank {
        queue: queue.to_string(),
        tier,
        division,
        league_points,
    })
}

pub fn rank_from_league_entries(entries: &[LeagueEntryDto], queue: &str) -> Option<LocalRank> {
    entries.iter().find_map(|entry| {
        if entry.queue_type.eq_ignore_ascii_case(queue) && !entry.tier.is_empty() {
            Some(LocalRank {
                queue: queue.to_string(),
                tier: entry.tier.clone(),
                division: entry.rank.clone(),
                league_points: entry.league_points,
            })
        } else {
            None
        }
    })
}

pub async fn identify_local_player() -> Result<(String, String, Option<LocalRank>)> {
    let client = LcuClient::connect_running()?;
    let summoner = client.current_summoner().await?;
    if summoner.puuid.is_empty() {
        return Err(ApiError::LcuUnavailable {
            detail: "League client is running but no account is signed in".into(),
        });
    }
    let lcu_rank = client
        .current_ranked_stats()
        .await
        .ok()
        .and_then(|stats| rank_from_lcu_stats(&stats, SOLO_QUEUE));
    let riot_id = summoner.riot_id();
    Ok((summoner.puuid, riot_id, lcu_rank))
}

pub async fn run_local_rank_crawl(
    riot: &RiotApi,
    store: &dyn RankStore,
    config: &RankCrawlConfig,
) -> Result<RankCrawlReport> {
    let (puuid, riot_id, lcu_rank) = identify_local_player().await?;
    crawl_for_player(riot, store, config, &puuid, &riot_id, lcu_rank).await
}

pub async fn crawl_for_player(
    riot: &RiotApi,
    store: &dyn RankStore,
    config: &RankCrawlConfig,
    puuid: &str,
    riot_id: &str,
    lcu_rank: Option<LocalRank>,
) -> Result<RankCrawlReport> {
    let league = riot.league_by_puuid(puuid).await.unwrap_or_default();
    let rank = rank_from_league_entries(&league, &config.queue)
        .or(lcu_rank)
        .ok_or_else(|| {
            ApiError::message("signed-in player has no ranked solo queue rank to compare")
        })?;

    let peers = same_rank_players(riot, &rank, puuid, config.max_players).await?;
    let current_patch = fetch_current_patch().await;
    let target = config.min_matches.max(1);
    let mut matches_fetched = 0;
    let mut matches_reused = 0;
    let mut timelines_fetched = 0;
    let mut timelines_reused = 0;
    let mut match_patches = HashSet::new();
    let mut collected_ids = HashSet::new();
    let mut players_considered = 0;

    for peer in &peers {
        if collected_ids.len() >= target {
            break;
        }
        players_considered += 1;
        store
            .save_player(
                &peer.puuid,
                json!({
                    "puuid": peer.puuid,
                    "summonerId": peer.summoner_id,
                    "queue": rank.queue,
                    "tier": rank.tier,
                    "division": rank.division,
                    "leaguePoints": peer.league_points,
                    "platformId": riot.platform_id(),
                }),
            )
            .await?;

        let query = MatchQuery {
            start: 0,
            count: config.matches_per_player as u32,
            queue: Some(SOLO_QUEUE_ID),
            match_type: Some("ranked".into()),
        };
        let match_ids = riot.match_ids(&peer.puuid, &query).await?;
        for match_id in match_ids {
            if collected_ids.len() >= target {
                break;
            }
            if !collected_ids.insert(match_id.clone()) {
                continue;
            }
            let stored_match = store.match_doc(&match_id).await?;
            let match_doc = if let Some(existing) = stored_match {
                matches_reused += 1;
                let annotated = annotate_match(existing, &rank, current_patch.as_deref());
                store.save_match(&match_id, annotated.clone()).await?;
                annotated
            } else {
                let fetched = riot.match_by_id(&match_id).await?;
                let annotated = annotate_match(fetched, &rank, current_patch.as_deref());
                store.save_match(&match_id, annotated.clone()).await?;
                matches_fetched += 1;
                annotated
            };
            if let Some(patch) = match_doc
                .get("patch")
                .and_then(|value| value.as_str())
                .map(|value| value.to_string())
                .or_else(|| {
                    game_version_from_match(&match_doc)
                        .as_deref()
                        .and_then(patch_from_game_version)
                })
            {
                match_patches.insert(patch);
            }

            if config.include_timelines {
                if store.timeline_doc(&match_id).await?.is_some() {
                    timelines_reused += 1;
                } else {
                    let timeline = riot.timeline_by_id(&match_id).await?;
                    let annotated =
                        annotate_timeline(timeline, &match_doc, current_patch.as_deref());
                    store.save_timeline(&match_id, annotated).await?;
                    timelines_fetched += 1;
                }
            }
        }
    }

    let matches_collected = collected_ids.len();
    let shortfall = target.saturating_sub(matches_collected);
    let mut patches: Vec<String> = match_patches.into_iter().collect();
    patches.sort();
    let report = RankCrawlReport {
        puuid: puuid.to_string(),
        riot_id: riot_id.to_string(),
        rank: rank.clone(),
        players_considered,
        matches_fetched,
        matches_reused,
        matches_collected,
        target_matches: target,
        shortfall,
        enough: shortfall == 0,
        timelines_fetched,
        timelines_reused,
        current_patch: current_patch.clone(),
        match_patches: patches,
    };
    store
        .save_meta(json!({
            "_id": "current",
            "currentPatch": current_patch,
            "source": "ddragon+match",
            "updatedAt": chrono::Utc::now().to_rfc3339(),
        }))
        .await?;
    store
        .save_run(json!({
            "puuid": report.puuid,
            "riotId": report.riot_id,
            "rank": report.rank,
            "playersConsidered": report.players_considered,
            "matchesFetched": report.matches_fetched,
            "matchesReused": report.matches_reused,
            "matchesCollected": report.matches_collected,
            "targetMatches": report.target_matches,
            "shortfall": report.shortfall,
            "enough": report.enough,
            "currentPatch": report.current_patch,
            "finishedAt": chrono::Utc::now().to_rfc3339(),
        }))
        .await?;
    Ok(report)
}

async fn same_rank_players(
    riot: &RiotApi,
    rank: &LocalRank,
    local_puuid: &str,
    max_players: usize,
) -> Result<Vec<LeagueEntryDto>> {
    let mut entries = if rank.is_apex() {
        riot.apex_league(&rank.queue, &rank.tier).await?.entries
    } else {
        let division = if rank.division.is_empty() {
            "I"
        } else {
            rank.division.as_str()
        };
        let mut paged = Vec::new();
        for page in 1..=5 {
            let batch = riot
                .league_entries(&rank.queue, &rank.tier, division, page)
                .await?;
            if batch.is_empty() {
                break;
            }
            paged.extend(batch);
            if paged.len() >= max_players.saturating_add(1) {
                break;
            }
        }
        paged
    };
    entries.retain(|entry| {
        if entry.puuid.is_empty() || entry.puuid == local_puuid {
            return false;
        }
        if rank.is_apex() {
            entry.tier.eq_ignore_ascii_case(&rank.tier) || entry.tier.is_empty()
        } else {
            (entry.tier.is_empty() || entry.tier.eq_ignore_ascii_case(&rank.tier))
                && (entry.rank.is_empty() || entry.rank.eq_ignore_ascii_case(&rank.division))
        }
    });
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.league_points));
    entries.truncate(max_players);
    for entry in &mut entries {
        if entry.puuid.is_empty() && !entry.summoner_id.is_empty() {
            if let Ok(summoner) = riot.summoner_by_id(&entry.summoner_id).await {
                entry.puuid = summoner.puuid;
            }
        }
    }
    entries.retain(|entry| !entry.puuid.is_empty() && entry.puuid != local_puuid);
    Ok(entries)
}

fn annotate_match(mut doc: Value, rank: &LocalRank, current_patch: Option<&str>) -> Value {
    let game_version = game_version_from_match(&doc);
    let patch = game_version.as_deref().and_then(patch_from_game_version);
    if let Some(object) = doc.as_object_mut() {
        if let Some(game_version) = game_version {
            object.insert("gameVersion".into(), json!(game_version));
        }
        if let Some(patch) = patch {
            object.insert("patch".into(), json!(patch));
        }
        if let Some(current_patch) = current_patch {
            object.insert("currentPatch".into(), json!(current_patch));
            object.insert(
                "patchCurrent".into(),
                json!(object.get("patch").and_then(|value| value.as_str()) == Some(current_patch)),
            );
        }
        object.insert(
            "rankCrawl".into(),
            json!({
                "queue": rank.queue,
                "tier": rank.tier,
                "division": rank.division,
            }),
        );
    }
    if match_id_of(&doc).is_none() {
        // Keep the original Match-V5 payload even if metadata is missing.
    }
    doc
}

fn annotate_timeline(mut doc: Value, match_doc: &Value, current_patch: Option<&str>) -> Value {
    if let Some(object) = doc.as_object_mut() {
        if let Some(patch) = match_doc.get("patch") {
            object.insert("patch".into(), patch.clone());
        }
        if let Some(game_version) = match_doc.get("gameVersion") {
            object.insert("gameVersion".into(), game_version.clone());
        }
        if let Some(current_patch) = current_patch {
            object.insert("currentPatch".into(), json!(current_patch));
        }
    }
    doc
}

async fn fetch_current_patch() -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .ok()?;
    let versions = client
        .get("https://ddragon.leagueoflegends.com/api/versions.json")
        .send()
        .await
        .ok()?
        .json::<Vec<String>>()
        .await
        .ok()?;
    current_patch_from_versions(&versions)
}

pub async fn watch_local_rank_logins(
    riot: &RiotApi,
    store: &dyn RankStore,
    config: &RankCrawlConfig,
    poll_every: Duration,
) -> Result<()> {
    let mut last_puuid: Option<String> = None;
    loop {
        match identify_local_player().await {
            Ok((puuid, riot_id, lcu_rank)) => {
                if login_changed(last_puuid.as_deref(), Some(puuid.as_str())) {
                    match crawl_for_player(riot, store, config, &puuid, &riot_id, lcu_rank).await {
                        Ok(report) => {
                            println!(
                                "{}",
                                serde_json::to_string_pretty(&json!({
                                    "ok": report.enough,
                                    "event": "login_crawl",
                                    "shortfall": report.shortfall,
                                    "data": report,
                                }))
                                .unwrap_or_else(|_| "{\"ok\":false}".into())
                            );
                            last_puuid = Some(puuid);
                        }
                        Err(err) => {
                            eprintln!("{}", json!({ "ok": false, "error": err.to_string() }));
                        }
                    }
                }
            }
            Err(_) => {
                last_puuid = None;
            }
        }
        sleep(poll_every).await;
    }
}

pub fn login_changed(previous: Option<&str>, current: Option<&str>) -> bool {
    match (previous, current) {
        (Some(prev), Some(now)) => prev != now,
        (None, Some(_)) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rank_from_lcu_queue_map() {
        let stats = json!({
            "queueMap": {
                "RANKED_SOLO_5x5": {
                    "tier": "GOLD",
                    "division": "II",
                    "leaguePoints": 41
                }
            }
        });
        let rank = rank_from_lcu_stats(&stats, SOLO_QUEUE).unwrap();
        assert_eq!(rank.tier, "GOLD");
        assert_eq!(rank.division, "II");
        assert_eq!(rank.label(), "GOLD II");
    }

    #[test]
    fn detects_new_login() {
        assert!(login_changed(None, Some("puuid-a")));
        assert!(login_changed(Some("puuid-a"), Some("puuid-b")));
        assert!(!login_changed(Some("puuid-a"), Some("puuid-a")));
        assert!(!login_changed(Some("puuid-a"), None));
    }
}
