use crate::models::GameRecord;
use crate::organize::ParticipantGame;
use crate::patch::{
    patch_is_relevant, previous_stored_patch, resolve_current_patch, select_relevant_patches,
    PatchWindow, MIN_PATCH_SAMPLE,
};

#[derive(Debug, Clone, Default)]
pub struct ComparisonMeta {
    pub current_patch: Option<String>,
    pub previous_patch: Option<String>,
    pub challenger_window: Option<PatchWindow>,
    pub same_rank_window: Option<PatchWindow>,
    pub organized: bool,
    pub unique_matches: usize,
    pub participant_games: usize,
}

#[derive(Debug, Clone)]
pub struct ComparisonBundle {
    pub player_games: Vec<GameRecord>,
    pub challenger_games: Vec<GameRecord>,
    pub same_rank_games: Vec<GameRecord>,
    pub last_game: Option<GameRecord>,
    pub recent_games: Vec<GameRecord>,
    pub meta: ComparisonMeta,
}

pub fn last_finished_game(games: &[ParticipantGame]) -> Option<ParticipantGame> {
    games
        .iter()
        .max_by_key(|game| game.record.ended_at_ms)
        .cloned()
}

pub fn recent_games(games: &[ParticipantGame], limit: usize) -> Vec<ParticipantGame> {
    let mut rows = games.to_vec();
    rows.sort_by(|a, b| b.record.ended_at_ms.cmp(&a.record.ended_at_ms));
    rows.into_iter().take(limit).collect()
}

pub fn games_for_player<'a>(
    games: &'a [ParticipantGame],
    riot_id: &str,
    puuid: Option<&str>,
) -> Vec<&'a ParticipantGame> {
    games
        .iter()
        .filter(|game| player_matches(game, riot_id, puuid))
        .collect()
}

pub fn player_matches(game: &ParticipantGame, riot_id: &str, puuid: Option<&str>) -> bool {
    if let Some(puuid) = puuid {
        if !game.puuid.is_empty() && game.puuid == puuid {
            return true;
        }
    }
    if riot_id.is_empty() || game.riot_id.is_empty() {
        return false;
    }
    game.riot_id.eq_ignore_ascii_case(riot_id)
        || game
            .riot_id
            .split('#')
            .next()
            .unwrap_or("")
            .eq_ignore_ascii_case(riot_id.split('#').next().unwrap_or(""))
            && riot_id.contains('#')
            && game.riot_id.contains('#')
            && game
                .riot_id
                .split('#')
                .nth(1)
                .unwrap_or("")
                .eq_ignore_ascii_case(riot_id.split('#').nth(1).unwrap_or(""))
}

pub fn cohort_games<'a>(games: &'a [ParticipantGame], cohort: &str) -> Vec<&'a ParticipantGame> {
    games.iter().filter(|game| game.cohort == cohort).collect()
}

#[allow(dead_code)]
pub fn champion_role_games<'a>(
    games: &'a [&'a ParticipantGame],
    champion: &str,
    role: &str,
) -> Vec<&'a ParticipantGame> {
    games
        .iter()
        .copied()
        .filter(|game| {
            (champion.is_empty() || game.record.champion.eq_ignore_ascii_case(champion))
                && (role.is_empty() || role_key(&game.record.role) == role_key(role))
        })
        .collect()
}

pub fn same_rank_games<'a>(
    games: &'a [ParticipantGame],
    rank_tier: &str,
) -> Vec<&'a ParticipantGame> {
    let wanted = rank_tier.trim().to_uppercase();
    games
        .iter()
        .filter(|game| {
            game.cohort == "peer"
                || game
                    .rank_tier
                    .as_deref()
                    .map(|tier| tier.eq_ignore_ascii_case(&wanted))
                    .unwrap_or(false)
        })
        .filter(|game| {
            wanted.is_empty()
                || game
                    .rank_tier
                    .as_deref()
                    .map(|tier| tier.eq_ignore_ascii_case(&wanted))
                    .unwrap_or(game.cohort == "peer")
        })
        .collect()
}

pub fn apply_patch_window(
    games: &[&ParticipantGame],
    current: Option<&str>,
    previous: Option<&str>,
) -> (Vec<GameRecord>, PatchWindow) {
    let patches: Vec<String> = games.iter().map(|game| game.patch.clone()).collect();
    let window = select_relevant_patches(&patches, current, previous, MIN_PATCH_SAMPLE);
    let filtered = games
        .iter()
        .copied()
        .filter(|game| game.patch.is_empty() || patch_is_relevant(&game.patch, &window))
        .map(|game| game.record.clone())
        .collect();
    (filtered, window)
}

pub fn build_comparisons(
    player_games: Vec<ParticipantGame>,
    stored_games: Vec<ParticipantGame>,
    riot_id: &str,
    puuid: Option<&str>,
    rank_tier: Option<&str>,
    current_patch_override: Option<&str>,
    organized: bool,
    unique_matches: usize,
) -> ComparisonBundle {
    let mut player_rows = if player_games.is_empty() {
        games_for_player(&stored_games, riot_id, puuid)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>()
    } else {
        player_games
    };
    player_rows.sort_by(|a, b| b.record.ended_at_ms.cmp(&a.record.ended_at_ms));

    let player_patches: Vec<String> = player_rows.iter().map(|game| game.patch.clone()).collect();
    let stored_patches: Vec<String> = stored_games.iter().map(|game| game.patch.clone()).collect();
    let current = resolve_current_patch(current_patch_override, &player_patches, &stored_patches);
    let previous = current
        .as_deref()
        .and_then(|patch| previous_stored_patch(&stored_patches, patch));

    let challenger_refs = cohort_games(&stored_games, "challenger");
    let (challenger_games, challenger_window) =
        apply_patch_window(&challenger_refs, current.as_deref(), previous.as_deref());

    let same_rank_refs = match rank_tier {
        Some(tier) if !tier.trim().is_empty() => same_rank_games(&stored_games, tier),
        _ => stored_games
            .iter()
            .filter(|game| game.cohort == "peer")
            .collect(),
    };
    let (same_rank_games, same_rank_window) =
        apply_patch_window(&same_rank_refs, current.as_deref(), previous.as_deref());

    let last_game = last_finished_game(&player_rows).map(|game| game.record);
    let recent = recent_games(&player_rows, crate::history::PLAYER_MATCH_LIMIT as usize)
        .into_iter()
        .map(|game| game.record)
        .collect::<Vec<_>>();
    let player_records = player_rows.into_iter().map(|game| game.record).collect();

    ComparisonBundle {
        player_games: player_records,
        challenger_games,
        same_rank_games,
        last_game,
        recent_games: recent,
        meta: ComparisonMeta {
            current_patch: current,
            previous_patch: previous,
            challenger_window: Some(challenger_window),
            same_rank_window: Some(same_rank_window),
            organized,
            unique_matches,
            participant_games: stored_games.len(),
        },
    }
}

#[allow(dead_code)]
fn role_key(role: &str) -> String {
    match role.to_uppercase().as_str() {
        "MIDDLE" | "MID" | "MID LANE" => "MIDDLE".into(),
        "TOP" => "TOP".into(),
        "JUNGLE" => "JUNGLE".into(),
        "BOTTOM" | "BOT" | "ADC" => "BOTTOM".into(),
        "UTILITY" | "SUPPORT" => "UTILITY".into(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ChartPoint;

    fn game(
        id: &str,
        puuid: &str,
        riot_id: &str,
        cohort: &str,
        patch: &str,
        ended: i64,
        champ: &str,
    ) -> ParticipantGame {
        ParticipantGame {
            match_id: id.into(),
            puuid: puuid.into(),
            riot_id: riot_id.into(),
            cohort: cohort.into(),
            rank_tier: Some(if cohort == "challenger" {
                "CHALLENGER".into()
            } else {
                "GOLD".into()
            }),
            rank_division: None,
            patch: patch.into(),
            game_version: format!("{patch}.1.1"),
            queue_id: 420,
            record: GameRecord {
                match_id: id.into(),
                champion: champ.into(),
                opponent: "Syndra".into(),
                role: "Mid lane".into(),
                queue: "Ranked Solo/Duo".into(),
                won: true,
                kills: 5,
                deaths: 2,
                assists: 7,
                cs: 200,
                gold: 12000,
                vision: 20,
                damage_share: 0.25,
                kill_participation: 0.6,
                control_wards: 2,
                cs_at_10: Some(80),
                duration_secs: 1800,
                ended_at_ms: ended,
                items: vec![],
                gold_lead: vec![ChartPoint {
                    minute: 0.0,
                    value: 0.0,
                }],
                death_minutes: vec![],
                cs_curve: vec![],
                wards_before_deaths: vec![],
                first_kill_minute: None,
                dragon_fight: None,
                enemies: Vec::new(),
                kill_events: vec![],
                death_events: vec![],
            },
        }
    }

    #[test]
    fn recent_comparison_games_stop_at_the_twenty_game_window() {
        let player = (0..25)
            .map(|index| {
                game(
                    &format!("NA1_{index}"),
                    "me",
                    "Kowaii#NA1",
                    "local",
                    "15.24",
                    100 - index,
                    "Ahri",
                )
            })
            .collect();
        let bundle = build_comparisons(
            player,
            Vec::new(),
            "Kowaii#NA1",
            Some("me"),
            Some("GOLD"),
            None,
            false,
            25,
        );
        assert_eq!(crate::history::PLAYER_MATCH_LIMIT, 20);
        assert_eq!(bundle.recent_games.len(), 20);
        assert_eq!(bundle.recent_games[0].match_id, "NA1_0");
        assert_eq!(bundle.recent_games[19].match_id, "NA1_19");
        assert_eq!(bundle.player_games.len(), 25);
    }

    #[test]
    fn last_game_is_the_newest_finished_match() {
        let games = vec![
            game("NA1_1", "me", "Kowaii#NA1", "local", "15.23", 10, "Ahri"),
            game("NA1_2", "me", "Kowaii#NA1", "local", "15.24", 30, "Ahri"),
            game("NA1_3", "me", "Kowaii#NA1", "local", "15.24", 20, "Orianna"),
        ];
        let last = last_finished_game(&games).unwrap();
        assert_eq!(last.match_id, "NA1_2");
        assert_eq!(recent_games(&games, 2).len(), 2);
    }

    #[test]
    fn champion_and_role_filter_keeps_matching_games() {
        let stored = [
            game("C1", "c", "Chall#NA1", "challenger", "15.24", 40, "Ahri"),
            game("C2", "c", "Chall#NA1", "challenger", "15.24", 41, "Orianna"),
        ];
        let refs: Vec<&ParticipantGame> = stored.iter().collect();
        let ahri = champion_role_games(&refs, "Ahri", "Mid lane");
        assert_eq!(ahri.len(), 1);
        assert_eq!(ahri[0].match_id, "C1");
    }

    #[test]
    fn challenger_comparisons_prefer_the_current_patch() {
        let player = vec![game(
            "NA1_9",
            "me",
            "Kowaii#NA1",
            "local",
            "15.24",
            50,
            "Ahri",
        )];
        let mut stored = Vec::new();
        for i in 0..8 {
            stored.push(game(
                &format!("C{i}"),
                "c",
                "Chall#NA1",
                "challenger",
                "15.24",
                40,
                "Ahri",
            ));
        }
        stored.push(game(
            "C_old",
            "c",
            "Chall#NA1",
            "challenger",
            "15.20",
            10,
            "Ahri",
        ));
        stored.push(game("P1", "g", "Peer#NA1", "peer", "15.24", 40, "Ahri"));
        let bundle = build_comparisons(
            player,
            stored,
            "Kowaii#NA1",
            Some("me"),
            Some("GOLD"),
            None,
            true,
            10,
        );
        assert_eq!(bundle.last_game.unwrap().match_id, "NA1_9");
        assert_eq!(bundle.challenger_games.len(), 8);
        assert!(bundle
            .challenger_games
            .iter()
            .all(|game| game.match_id != "C_old"));
        assert_eq!(bundle.same_rank_games.len(), 1);
        assert_eq!(bundle.meta.current_patch.as_deref(), Some("15.24"));
        assert!(!bundle.meta.challenger_window.unwrap().stale);
    }
}
