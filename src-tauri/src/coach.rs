use crate::format::*;
use crate::models::*;
use chrono::{Local, TimeZone};

pub fn last_game_review(games: &[GameRecord], challenger: &[GameRecord]) -> Option<LastGameReview> {
    let game = games.first()?;
    let avg = averages(games);
    let chall_games = challenger_sample(challenger, &game.champion, &game.role);
    let chall = averages(&chall_games);
    let cs_min = per_min(game.cs as f64, game.duration_secs);
    let gold_min = per_min(game.gold as f64, game.duration_secs);
    let vision_min = per_min(game.vision as f64, game.duration_secs);
    let kda = kda_ratio(game.kills, game.deaths, game.assists);
    let team_kills_est = if game.kill_participation > 0.0 {
        ((game.kills + game.assists) as f64 / game.kill_participation).round() as i32
    } else {
        game.kills + game.assists
    };
    let lane = lane_opponent(game);
    let enemy = enemy_team_averages(game);

    let mut takeaways = Vec::new();
    if game
        .death_minutes
        .iter()
        .any(|minute| *minute >= 18.0 && *minute <= 26.0)
        || game.wards_before_deaths.iter().any(|warded| !*warded)
    {
        takeaways.push(Takeaway {
            kind: "fix".into(),
            label: "Fix first".into(),
            title: "Place a ward before you walk into river".into(),
            body: death_ward_body(game),
        });
    } else if vision_min + 0.05 < avg.vision_min {
        takeaways.push(Takeaway {
            kind: "fix".into(),
            label: "Fix first".into(),
            title: "Vision dropped below your recent average".into(),
            body: format!(
                "This game was {:.2} vision score a minute. Your recent average is {:.2}.",
                vision_min, avg.vision_min
            ),
        });
    } else {
        takeaways.push(Takeaway {
            kind: "fix".into(),
            label: "Fix first".into(),
            title: "Keep deaths from clustering".into(),
            body: format!(
                "You died {} times. Review the minutes before each death and reset vision first.",
                game.deaths
            ),
        });
    }

    if game.cs_at_10.unwrap_or(0) >= 70 || cs_min >= avg.cs_min {
        takeaways.push(Takeaway {
            kind: "keep".into(),
            label: "Keep doing".into(),
            title: "Your early farming".into(),
            body: match game.cs_at_10 {
                Some(cs10) => format!(
                    "You had {cs10} CS at 10 minutes. Your recent CS per minute average is {:.1}.",
                    avg.cs_min
                ),
                None => format!(
                    "You finished at {:.1} CS a minute, against a recent average of {:.1}.",
                    cs_min, avg.cs_min
                ),
            },
        });
    } else {
        takeaways.push(Takeaway {
            kind: "keep".into(),
            label: "Keep doing".into(),
            title: "Stay with the fights you already take".into(),
            body: format!(
                "Kill participation was {}. That part of the game is already close to your average.",
                pct(game.kill_participation)
            ),
        });
    }

    takeaways.push(Takeaway {
        kind: "next".into(),
        label: "Next game".into(),
        title: "Buy two control wards before 15 minutes".into(),
        body: if chall.games > 0 {
            format!(
                "You bought {} this game. Challenger {} {} players average {:.1} a game.",
                game.control_wards,
                game.champion,
                role_label(&game.role),
                chall.control_wards
            )
        } else {
            format!(
                "You bought {} this game. Challenger data for {} {} is unavailable.",
                game.control_wards,
                game.champion,
                role_label(&game.role)
            )
        },
    });

    let missing_note = comparison_missing_note(game, lane, enemy.as_ref(), chall.games);

    Some(LastGameReview {
        result: if game.won {
            "Victory".into()
        } else {
            "Defeat".into()
        },
        won: game.won,
        champion: game.champion.clone(),
        role: role_label(&game.role),
        opponent: game.opponent.clone(),
        queue: game.queue.clone(),
        duration: format_duration(game.duration_secs),
        ended_ago: ended_ago(game.ended_at_ms),
        kda: format!("{} / {} / {}", game.kills, game.deaths, game.assists),
        items: game.items.clone(),
        comparison_note: missing_note.clone(),
        stats: vec![
            StatCard {
                label: "KDA ratio".into(),
                value: format_one(kda),
                detail: format!("{} / {} / {}", game.kills, game.deaths, game.assists),
                comparison: delta_text(kda - avg.kda, "your average", false),
                tone: tone_higher(kda, avg.kda),
                graph: comparison_graph(
                    kda,
                    avg.kda,
                    lane.map(|row| kda_ratio(row.kills, row.deaths, row.assists)),
                    enemy.as_ref().map(|row| row.kda),
                    (chall.games > 0).then_some(chall.kda),
                    lane.map(|row| row.champion.as_str())
                        .unwrap_or(game.opponent.as_str()),
                    format_one,
                    missing_note.clone(),
                ),
            },
            StatCard {
                label: "CS".into(),
                value: game.cs.to_string(),
                detail: format!("{:.1} per min", cs_min),
                comparison: delta_text(cs_min - avg.cs_min, "per min average", true),
                tone: tone_higher(cs_min, avg.cs_min),
                graph: comparison_graph(
                    cs_min,
                    avg.cs_min,
                    lane.map(|row| per_min(row.cs as f64, game.duration_secs)),
                    enemy.as_ref().map(|row| row.cs_min),
                    (chall.games > 0).then_some(chall.cs_min),
                    lane.map(|row| row.champion.as_str())
                        .unwrap_or(game.opponent.as_str()),
                    |value| format!("{value:.1}"),
                    missing_note.clone(),
                ),
            },
            StatCard {
                label: "Gold".into(),
                value: format_int(game.gold),
                detail: format!("{:.0} per min", gold_min),
                comparison: delta_text(gold_min - avg.gold_min, "per min average", true),
                tone: tone_higher(gold_min, avg.gold_min),
                graph: comparison_graph(
                    gold_min,
                    avg.gold_min,
                    lane.map(|row| per_min(row.gold as f64, game.duration_secs)),
                    enemy.as_ref().map(|row| row.gold_min),
                    (chall.games > 0).then_some(chall.gold_min),
                    lane.map(|row| row.champion.as_str())
                        .unwrap_or(game.opponent.as_str()),
                    |value| format!("{value:.0}"),
                    missing_note.clone(),
                ),
            },
            StatCard {
                label: "Vision score".into(),
                value: game.vision.to_string(),
                detail: format!("{:.2} per min", vision_min),
                comparison: delta_text(vision_min - avg.vision_min, "per min average", true),
                tone: tone_higher(vision_min, avg.vision_min),
                graph: comparison_graph(
                    vision_min,
                    avg.vision_min,
                    lane.map(|row| per_min(row.vision as f64, game.duration_secs)),
                    enemy.as_ref().map(|row| row.vision_min),
                    (chall.games > 0).then_some(chall.vision_min),
                    lane.map(|row| row.champion.as_str())
                        .unwrap_or(game.opponent.as_str()),
                    |value| format!("{value:.2}"),
                    missing_note.clone(),
                ),
            },
            StatCard {
                label: "Kill participation".into(),
                value: pct(game.kill_participation),
                detail: format!(
                    "{} of {} kills",
                    game.kills + game.assists,
                    team_kills_est.max(1)
                ),
                comparison: delta_points(game.kill_participation - avg.kill_participation),
                tone: tone_higher(game.kill_participation, avg.kill_participation),
                graph: comparison_graph(
                    game.kill_participation * 100.0,
                    avg.kill_participation * 100.0,
                    lane.map(|row| row.kill_participation * 100.0),
                    enemy.as_ref().map(|row| row.kill_participation * 100.0),
                    (chall.games > 0).then_some(chall.kill_participation * 100.0),
                    lane.map(|row| row.champion.as_str())
                        .unwrap_or(game.opponent.as_str()),
                    |value| format!("{value:.0}%"),
                    missing_note,
                ),
            },
        ],
        summary_title: summary_title(game),
        summary_body: summary_body(game),
        takeaways,
        gold_lead: gold_chart(game),
        key_moments: key_moments(game),
    })
}

fn challenger_sample(challenger: &[GameRecord], champion: &str, role: &str) -> Vec<GameRecord> {
    challenger
        .iter()
        .filter(|row| {
            row.champion.eq_ignore_ascii_case(champion) && role_title(&row.role) == role_title(role)
        })
        .cloned()
        .collect()
}

fn lane_opponent(game: &GameRecord) -> Option<&ParticipantLine> {
    game.enemies
        .iter()
        .find(|enemy| role_title(&enemy.role) == role_title(&game.role))
        .or_else(|| {
            game.enemies
                .iter()
                .find(|enemy| enemy.champion.eq_ignore_ascii_case(&game.opponent))
        })
}

#[derive(Clone)]
struct EnemyTeamAverages {
    kda: f64,
    cs_min: f64,
    gold_min: f64,
    vision_min: f64,
    kill_participation: f64,
}

fn enemy_team_averages(game: &GameRecord) -> Option<EnemyTeamAverages> {
    if game.enemies.is_empty() {
        return None;
    }
    let n = game.enemies.len() as f64;
    let mut avg = EnemyTeamAverages {
        kda: 0.0,
        cs_min: 0.0,
        gold_min: 0.0,
        vision_min: 0.0,
        kill_participation: 0.0,
    };
    for enemy in &game.enemies {
        avg.kda += kda_ratio(enemy.kills, enemy.deaths, enemy.assists);
        avg.cs_min += per_min(enemy.cs as f64, game.duration_secs);
        avg.gold_min += per_min(enemy.gold as f64, game.duration_secs);
        avg.vision_min += per_min(enemy.vision as f64, game.duration_secs);
        avg.kill_participation += enemy.kill_participation;
    }
    avg.kda /= n;
    avg.cs_min /= n;
    avg.gold_min /= n;
    avg.vision_min /= n;
    avg.kill_participation /= n;
    Some(avg)
}

fn comparison_missing_note(
    game: &GameRecord,
    lane: Option<&ParticipantLine>,
    enemy: Option<&EnemyTeamAverages>,
    challenger_games: usize,
) -> Option<String> {
    let mut parts = Vec::new();
    if lane.is_none() {
        parts.push(format!("{} lane stats unavailable", game.opponent));
    }
    if enemy.is_none() {
        parts.push("Enemy team stats unavailable".into());
    }
    if challenger_games == 0 {
        parts.push(format!(
            "Challenger {} {} data unavailable",
            game.champion,
            role_label(&game.role)
        ));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(". "))
    }
}

fn comparison_graph(
    you: f64,
    average: f64,
    lane: Option<f64>,
    enemy: Option<f64>,
    challenger: Option<f64>,
    lane_label: &str,
    format_value: impl Fn(f64) -> String,
    missing_note: Option<String>,
) -> StatGraph {
    let bars = vec![
        available_bar("you", "You", you, &format_value),
        available_bar("average", "Your average", average, &format_value),
        optional_bar("lane", lane_label, lane, &format_value),
        optional_bar("enemy", "Enemy team", enemy, &format_value),
        optional_bar("challenger", "Challenger", challenger, &format_value),
    ];
    let max = bars
        .iter()
        .filter_map(|bar| bar.value)
        .fold(0.0_f64, f64::max)
        * 1.12;
    StatGraph {
        max: max.max(0.01),
        bars,
        missing_note,
    }
}

fn available_bar(
    key: &str,
    label: &str,
    value: f64,
    format_value: &impl Fn(f64) -> String,
) -> StatBar {
    StatBar {
        key: key.into(),
        label: label.into(),
        value: Some(value),
        display: format_value(value),
        available: true,
    }
}

fn optional_bar(
    key: &str,
    label: &str,
    value: Option<f64>,
    format_value: &impl Fn(f64) -> String,
) -> StatBar {
    match value {
        Some(value) => available_bar(key, label, value, format_value),
        None => StatBar {
            key: key.into(),
            label: label.into(),
            value: None,
            display: "Unavailable".into(),
            available: false,
        },
    }
}

pub fn trends_view(games: &[GameRecord], challenger: &[GameRecord], range: u32) -> TrendsView {
    let range = match range {
        10 | 50 => range,
        _ => 20,
    };
    let sample: Vec<GameRecord> = games.iter().take(range as usize).cloned().collect();
    let wins = sample.iter().filter(|game| game.won).count();
    let losses = sample.len().saturating_sub(wins);
    let avg = averages(&sample);
    let chall_mids: Vec<GameRecord> = challenger
        .iter()
        .filter(|game| role_label(&game.role) == "mid lane")
        .cloned()
        .collect();
    let chall = averages(if chall_mids.is_empty() {
        challenger
    } else {
        &chall_mids
    });
    let recent = averages(&sample.iter().take(10).cloned().collect::<Vec<_>>());
    let previous = averages(&sample.iter().skip(10).cloned().collect::<Vec<_>>());
    let mut subtitle = format!("{wins} wins, {losses} losses.");
    if sample.len() < range as usize {
        subtitle.push_str(&format!(" {} games available.", sample.len()));
    }

    TrendsView {
        title: format!("Your last {range} games"),
        subtitle,
        range,
        cards: vec![
            TrendCard {
                label: "CS per minute".into(),
                value: format_one(avg.cs_min),
                delta: trend_delta(recent.cs_min - previous.cs_min, true, range),
                tone: tone_higher(recent.cs_min, previous.cs_min),
                series: sample
                    .iter()
                    .rev()
                    .map(|game| per_min(game.cs as f64, game.duration_secs))
                    .collect(),
                challenger_mid: if chall.games > 0 { chall.cs_min } else { 0.0 },
                challenger_label: challenger_label(chall.games, &format!("{:.1}", chall.cs_min)),
            },
            TrendCard {
                label: "Deaths per game".into(),
                value: format_one(avg.deaths),
                delta: trend_delta(previous.deaths - recent.deaths, true, range),
                tone: tone_higher(previous.deaths, recent.deaths),
                series: sample.iter().rev().map(|game| game.deaths as f64).collect(),
                challenger_mid: if chall.games > 0 { chall.deaths } else { 0.0 },
                challenger_label: challenger_label(chall.games, &format!("{:.1}", chall.deaths)),
            },
            TrendCard {
                label: "Vision score per minute".into(),
                value: format_two(avg.vision_min),
                delta: trend_delta(recent.vision_min - previous.vision_min, true, range),
                tone: tone_higher(recent.vision_min, previous.vision_min),
                series: sample
                    .iter()
                    .rev()
                    .map(|game| per_min(game.vision as f64, game.duration_secs))
                    .collect(),
                challenger_mid: if chall.games > 0 {
                    chall.vision_min
                } else {
                    0.0
                },
                challenger_label: challenger_label(
                    chall.games,
                    &format!("{:.2}", chall.vision_min),
                ),
            },
            TrendCard {
                label: "Gold per minute".into(),
                value: format!("{:.0}", avg.gold_min),
                delta: trend_delta(recent.gold_min - previous.gold_min, false, range),
                tone: tone_higher(recent.gold_min, previous.gold_min),
                series: sample
                    .iter()
                    .rev()
                    .map(|game| per_min(game.gold as f64, game.duration_secs))
                    .collect(),
                challenger_mid: if chall.games > 0 { chall.gold_min } else { 0.0 },
                challenger_label: challenger_label(chall.games, &format!("{:.0}", chall.gold_min)),
            },
        ],
        games: sample.iter().map(recent_game).collect(),
        changes: change_notes(&sample, &recent, &previous, &chall),
    }
}

pub fn versus_view(
    games: &[GameRecord],
    challenger: &[GameRecord],
    champion: &str,
    role: &str,
    sample: &str,
) -> VersusView {
    let champion = if champion.is_empty() {
        games
            .first()
            .map(|game| game.champion.as_str())
            .unwrap_or("Ahri")
    } else {
        champion
    };
    let role = if role.is_empty() { "Mid lane" } else { role };
    let role = role_title(role);
    let sample = if sample.is_empty() {
        "Last 9 games"
    } else {
        sample
    };
    let take = match sample {
        "Last 5 games" => 5,
        "Last 20 games" => 20,
        _ => 9,
    };

    let you: Vec<GameRecord> = games
        .iter()
        .filter(|game| {
            game.champion.eq_ignore_ascii_case(champion) && role_title(&game.role) == role
        })
        .take(take)
        .cloned()
        .collect();
    let them: Vec<GameRecord> = challenger
        .iter()
        .filter(|game| {
            game.champion.eq_ignore_ascii_case(champion) && role_title(&game.role) == role
        })
        .cloned()
        .collect();
    let you_avg = averages(&you);
    let them_avg = averages(&them);
    let challenger_ready = them_avg.games > 0;
    let groups = compare_groups(&you_avg, &them_avg, challenger_ready);
    let ahead = groups
        .iter()
        .flat_map(|group| group.rows.iter())
        .filter(|row| row.ahead)
        .count();
    let behind = groups
        .iter()
        .flat_map(|group| group.rows.iter())
        .filter(|row| !row.ahead)
        .count();

    let mut champions: Vec<String> = games.iter().map(|game| game.champion.clone()).collect();
    champions.sort();
    champions.dedup();
    if champions.is_empty() {
        champions.push(champion.to_string());
    }

    VersusView {
        title: format!("{champion} {}, you and Challenger", role_heading(&role)),
        subtitle: if them.is_empty() {
            format!(
                "Your last {} {champion} games. Challenger comparison needs the MongoDB match data.",
                you.len()
            )
        } else {
            format!(
                "Your last {} {champion} games beside {} {champion} games from stored Challenger matches.",
                you.len(),
                them.len()
            )
        },
        summary: if them.is_empty() {
            "Challenger match data is not available".into()
        } else {
            format!("You are ahead in {ahead} stats and behind in {behind}")
        },
        champion: champion.into(),
        role: role.clone(),
        sample: sample.into(),
        champions,
        roles: vec![
            "Mid lane".into(),
            "Top".into(),
            "Jungle".into(),
            "Bot".into(),
            "Support".into(),
        ],
        samples: vec![
            "Last 5 games".into(),
            "Last 9 games".into(),
            "Last 20 games".into(),
        ],
        groups,
        cs_chart: cs_chart(&you, &them),
        start_notes: start_notes(&you_avg, &them_avg, challenger_ready),
    }
}

fn role_heading(role: &str) -> String {
    match role_title(role).as_str() {
        "Mid lane" => "mid".into(),
        other => other.to_lowercase(),
    }
}

#[derive(Default, Clone)]
struct Averages {
    games: usize,
    cs_min: f64,
    gold_min: f64,
    vision_min: f64,
    deaths: f64,
    kda: f64,
    kill_participation: f64,
    damage_share: f64,
    control_wards: f64,
    cs_at_10: f64,
}

fn challenger_label(games: usize, value: &str) -> String {
    if games > 0 {
        format!("Challenger {value}")
    } else {
        "Challenger data unavailable".into()
    }
}

fn averages(games: &[GameRecord]) -> Averages {
    if games.is_empty() {
        return Averages::default();
    }
    let n = games.len() as f64;
    let mut avg = Averages {
        games: games.len(),
        ..Averages::default()
    };
    let mut cs10_n = 0.0;
    for game in games {
        avg.cs_min += per_min(game.cs as f64, game.duration_secs);
        avg.gold_min += per_min(game.gold as f64, game.duration_secs);
        avg.vision_min += per_min(game.vision as f64, game.duration_secs);
        avg.deaths += game.deaths as f64;
        avg.kda += kda_ratio(game.kills, game.deaths, game.assists);
        avg.kill_participation += game.kill_participation;
        avg.damage_share += game.damage_share;
        avg.control_wards += game.control_wards as f64;
        if let Some(cs10) = game.cs_at_10 {
            avg.cs_at_10 += cs10 as f64;
            cs10_n += 1.0;
        }
    }
    avg.cs_min /= n;
    avg.gold_min /= n;
    avg.vision_min /= n;
    avg.deaths /= n;
    avg.kda /= n;
    avg.kill_participation /= n;
    avg.damage_share /= n;
    avg.control_wards /= n;
    if cs10_n > 0.0 {
        avg.cs_at_10 /= cs10_n;
    }
    avg
}

fn compare_groups(you: &Averages, them: &Averages, challenger_ready: bool) -> Vec<CompareGroup> {
    vec![
        CompareGroup {
            title: "Farming and gold".into(),
            rows: vec![
                compare_row(
                    "CS at 10 minutes",
                    you.cs_at_10,
                    them.cs_at_10,
                    false,
                    false,
                    challenger_ready,
                ),
                compare_row(
                    "CS per minute",
                    you.cs_min,
                    them.cs_min,
                    false,
                    false,
                    challenger_ready,
                ),
                compare_row(
                    "Gold per minute",
                    you.gold_min,
                    them.gold_min,
                    false,
                    false,
                    challenger_ready,
                ),
            ],
        },
        CompareGroup {
            title: "Fighting".into(),
            rows: vec![
                compare_row(
                    "Share of team damage",
                    you.damage_share * 100.0,
                    them.damage_share * 100.0,
                    true,
                    false,
                    challenger_ready,
                ),
                compare_row(
                    "Kill participation",
                    you.kill_participation * 100.0,
                    them.kill_participation * 100.0,
                    true,
                    false,
                    challenger_ready,
                ),
                compare_row("KDA ratio", you.kda, them.kda, false, false, challenger_ready),
                compare_row("Deaths", you.deaths, them.deaths, false, true, challenger_ready),
            ],
        },
        CompareGroup {
            title: "Vision".into(),
            rows: vec![
                compare_row(
                    "Vision score per minute",
                    you.vision_min,
                    them.vision_min,
                    false,
                    false,
                    challenger_ready,
                ),
                compare_row(
                    "Control wards bought",
                    you.control_wards,
                    them.control_wards,
                    false,
                    false,
                    challenger_ready,
                ),
            ],
        },
    ]
}

fn compare_row(
    label: &str,
    you: f64,
    them: f64,
    percent_value: bool,
    lower_better: bool,
    challenger_ready: bool,
) -> CompareRow {
    if !challenger_ready {
        return CompareRow {
            label: label.into(),
            you: format_compare_value(label, you, percent_value),
            challenger: "—".into(),
            difference: "—".into(),
            bar: 0.0,
            ahead: false,
        };
    }
    let ahead = if lower_better {
        you <= them
    } else {
        you >= them
    };
    let diff = if them.abs() < 0.0001 {
        0.0
    } else {
        ((you - them) / them.abs()) * 100.0
    };
    let difference = if lower_better {
        if you > them {
            format!("{:.0}% more", diff.abs())
        } else {
            format!("{:.0}% fewer", diff.abs())
        }
    } else if ahead {
        format!("{:.0}% ahead", diff.abs())
    } else {
        format!("{:.0}% behind", diff.abs())
    };
    let bar = (diff.abs() / 60.0).clamp(0.12, 1.0);
    CompareRow {
        label: label.into(),
        you: format_compare_value(label, you, percent_value),
        challenger: format_compare_value(label, them, percent_value),
        difference,
        bar,
        ahead,
    }
}

fn format_compare_value(label: &str, value: f64, percent_value: bool) -> String {
    if percent_value || label.contains("participation") || label.contains("damage") {
        if label.contains("participation") {
            format!("{value:.0}%")
        } else {
            format!("{value:.1}%")
        }
    } else if label.contains("Gold") {
        format!("{value:.0}")
    } else if label.contains("Vision")
        || label.contains("CS per")
        || label.contains("KDA")
        || label.contains("Deaths")
        || label.contains("wards")
    {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    }
}

fn cs_chart(you: &[GameRecord], them: &[GameRecord]) -> CsChart {
    let you_curve = average_curve(you);
    let them_curve = if them.is_empty() {
        Vec::new()
    } else {
        average_curve(them)
    };
    let you_end = you_curve.last().map(|pt| pt.value).unwrap_or(0.0);
    let challenger_end = them_curve.last().map(|pt| pt.value).unwrap_or(0.0);
    CsChart {
        you: you_curve,
        challenger: them_curve,
        you_end,
        challenger_end,
        y_max: (you_end.max(challenger_end) * 1.15).max(100.0),
    }
}

fn average_curve(games: &[GameRecord]) -> Vec<ChartPoint> {
    let marks = [0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0];
    marks
        .iter()
        .map(|minute| {
            let mut total = 0.0;
            let mut n = 0.0;
            for game in games {
                if let Some(value) = value_at(&game.cs_curve, *minute) {
                    total += value;
                    n += 1.0;
                }
            }
            ChartPoint {
                minute: *minute,
                value: if n > 0.0 { total / n } else { 0.0 },
            }
        })
        .collect()
}

fn value_at(curve: &[ChartPoint], minute: f64) -> Option<f64> {
    curve
        .iter()
        .rev()
        .find(|point| point.minute <= minute + 0.01)
        .map(|point| point.value)
}

fn start_notes(you: &Averages, them: &Averages, challenger_ready: bool) -> Vec<StartNote> {
    if !challenger_ready {
        return vec![
            StartNote {
                tone: "next".into(),
                title: "Control wards".into(),
                body: format!(
                    "You buy {:.1} a game. Challenger comparison needs stored match data for this champion and role.",
                    you.control_wards
                ),
            },
            StartNote {
                tone: "fix".into(),
                title: "First 10 minutes of farm".into(),
                body: format!(
                    "You average {:.0} CS at 10 minutes. Challenger games for this champion and role are not available.",
                    you.cs_at_10
                ),
            },
            StartNote {
                tone: "keep".into(),
                title: "Keep fighting the way you do".into(),
                body: format!(
                    "You deal {:.1}% of your team's damage. Challenger damage share is unavailable until those matches load.",
                    you.damage_share * 100.0
                ),
            },
        ];
    }
    vec![
        StartNote {
            tone: "next".into(),
            title: "Control wards".into(),
            body: format!(
                "You buy {:.1} a game and they buy {:.1}. This is usually the cheapest gap to close, at 75 gold each.",
                you.control_wards, them.control_wards
            ),
        },
        StartNote {
            tone: "fix".into(),
            title: "First 10 minutes of farm".into(),
            body: format!(
                "You average {:.0} CS at 10 minutes. Challenger games on this champion average {:.0}.",
                you.cs_at_10, them.cs_at_10
            ),
        },
        StartNote {
            tone: "keep".into(),
            title: "Keep fighting the way you do".into(),
            body: format!(
                "You deal {:.1}% of your team's damage. Challenger players on this champion deal {:.1}%.",
                you.damage_share * 100.0,
                them.damage_share * 100.0
            ),
        },
    ]
}

fn recent_game(game: &GameRecord) -> RecentGame {
    RecentGame {
        champion: game.champion.clone(),
        result: if game.won {
            "Win".into()
        } else {
            "Loss".into()
        },
        won: game.won,
        kda: format!("{} / {} / {}", game.kills, game.deaths, game.assists),
        cs_per_min: format_one(per_min(game.cs as f64, game.duration_secs)),
        vision_per_min: format_two(per_min(game.vision as f64, game.duration_secs)),
        gold_per_min: format!("{:.0}", per_min(game.gold as f64, game.duration_secs)),
        length: format_duration(game.duration_secs),
        played: played_label(game.ended_at_ms),
    }
}

fn change_notes(
    sample: &[GameRecord],
    recent: &Averages,
    previous: &Averages,
    chall: &Averages,
) -> Vec<ChangeNote> {
    let mut notes = Vec::new();
    if recent.vision_min + 0.01 < previous.vision_min || previous.games == 0 {
        notes.push(ChangeNote {
            tone: "fix".into(),
            title: "Vision keeps slipping".into(),
            body: format!(
                "{:.2} a minute over your last 10 games. Work on this one next.",
                recent.vision_min
            ),
        });
    }
    if recent.deaths <= previous.deaths || previous.games == 0 {
        notes.push(ChangeNote {
            tone: "keep".into(),
            title: "You are dying less".into(),
            body: if chall.games > 0 {
                format!(
                    "{:.1} deaths a game over your last 10. Challenger players average {:.1}.",
                    recent.deaths, chall.deaths
                )
            } else {
                format!("{:.1} deaths a game over your last 10.", recent.deaths)
            },
        });
    }
    notes.push(ChangeNote {
        tone: "keep".into(),
        title: "Your farming is improving".into(),
        body: if chall.games > 0 {
            format!(
                "{:.1} CS a minute over the latest games. Challenger players are at {:.1}.",
                recent.cs_min, chall.cs_min
            )
        } else {
            format!("{:.1} CS a minute over the latest games.", recent.cs_min)
        },
    });
    if let Some(best) = strongest_pick(sample) {
        notes.push(best);
    }
    notes
}

fn strongest_pick(sample: &[GameRecord]) -> Option<ChangeNote> {
    let mut counts: Vec<(String, usize, usize)> = Vec::new();
    for game in sample {
        if let Some(row) = counts.iter_mut().find(|row| row.0 == game.champion) {
            row.1 += 1;
            if game.won {
                row.2 += 1;
            }
        } else {
            counts.push((game.champion.clone(), 1, if game.won { 1 } else { 0 }));
        }
    }
    counts.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)));
    let (champ, games, wins) = counts.first()?;
    Some(ChangeNote {
        tone: "next".into(),
        title: format!("{champ} is your strongest pick"),
        body: format!("You won {wins} of {games} on {champ} in this sample."),
    })
}

fn gold_chart(game: &GameRecord) -> GoldLeadChart {
    let points = if game.gold_lead.is_empty() {
        vec![ChartPoint {
            minute: 0.0,
            value: 0.0,
        }]
    } else {
        game.gold_lead.clone()
    };
    let y_max = points
        .iter()
        .map(|point| point.value.abs())
        .fold(1000.0, f64::max)
        * 1.15;
    let deaths = game
        .death_minutes
        .iter()
        .map(|minute| DeathMarker {
            minute: *minute,
            value: value_at(&points, *minute).unwrap_or(0.0),
        })
        .collect();
    GoldLeadChart {
        points,
        deaths,
        y_max,
    }
}

fn key_moments(game: &GameRecord) -> Vec<KeyMoment> {
    let mut moments = Vec::new();
    if let Some(minute) = game.first_kill_minute {
        moments.push(KeyMoment {
            time: format_clock(minute),
            tone: "good".into(),
            text: format!("First kill on {}", game.opponent),
        });
    }
    if let Some(text) = &game.dragon_fight {
        moments.push(KeyMoment {
            time: "".into(),
            tone: "good".into(),
            text: text.clone(),
        });
    }
    for minute in &game.death_minutes {
        moments.push(KeyMoment {
            time: format_clock(*minute),
            tone: "bad".into(),
            text: "Died".into(),
        });
    }
    if moments.is_empty() {
        moments.push(KeyMoment {
            time: format_duration(game.duration_secs),
            tone: if game.won {
                "good".into()
            } else {
                "bad".into()
            },
            text: if game.won {
                "Game won".into()
            } else {
                "Game lost".into()
            },
        });
    }
    moments
}

fn summary_title(game: &GameRecord) -> String {
    if game.won && game.death_minutes.iter().any(|minute| *minute >= 18.0) {
        "You won lane, then later deaths nearly handed it back".into()
    } else if game.won {
        format!("You closed the {} game", game.champion)
    } else {
        format!("The {} game got away", game.champion)
    }
}

fn summary_body(game: &GameRecord) -> String {
    let lead15 = value_at(&game.gold_lead, 15.0).unwrap_or(0.0);
    format!(
        "Gold lead over {} at 15 minutes was {:+.0}. You finished {} / {} / {} in {}.",
        game.opponent,
        lead15,
        game.kills,
        game.deaths,
        game.assists,
        format_duration(game.duration_secs)
    )
}

fn death_ward_body(game: &GameRecord) -> String {
    if game.death_minutes.len() >= 2 {
        format!(
            "You died at {} and {}. Check whether a ward was down before each of those deaths.",
            format_clock(game.death_minutes[0]),
            format_clock(game.death_minutes[1])
        )
    } else {
        "Review the deaths in this game and place vision before walking into river.".into()
    }
}

fn delta_text(delta: f64, suffix: &str, per_min: bool) -> String {
    let amount = if per_min && suffix.contains("average") && !suffix.starts_with("per") {
        format!("{:.1} {suffix}", delta.abs())
    } else if suffix.contains("your average") {
        format!("{:.1} {suffix}", delta.abs())
    } else {
        format!("{:.0} {suffix}", delta.abs())
    };
    if delta >= 0.0 {
        format!("{amount} above")
    } else {
        format!("{amount} below")
    }
}

fn delta_points(delta: f64) -> String {
    let points = (delta * 100.0).abs().round() as i32;
    if delta >= 0.0 {
        format!("{points} points above average")
    } else {
        format!("{points} points below average")
    }
}

fn trend_delta(delta: f64, one_decimal: bool, range: u32) -> String {
    let window = if range <= 10 {
        "your last 10".to_string()
    } else {
        format!("your last {range}")
    };
    let amount = if one_decimal {
        format!("{:.1}", delta.abs())
    } else {
        format!("{:.0}", delta.abs())
    };
    if delta >= 0.0 {
        format!("up {amount} in {window}")
    } else {
        format!("down {amount} in {window}")
    }
}

fn tone_higher(value: f64, baseline: f64) -> String {
    if value + 0.0001 >= baseline {
        "good".into()
    } else {
        "bad".into()
    }
}

fn ended_ago(ended_at_ms: i64) -> String {
    if ended_at_ms <= 0 {
        return "recently".into();
    }
    let now = Local::now().timestamp_millis();
    let mins = ((now - ended_at_ms) / 60000).max(0);
    if mins < 60 {
        format!("ended {mins} minutes ago")
    } else if mins < 60 * 24 {
        format!("ended {} hours ago", mins / 60)
    } else {
        "ended earlier".into()
    }
}

fn played_label(ended_at_ms: i64) -> String {
    if ended_at_ms <= 0 {
        return "".into();
    }
    let Some(dt) = Local.timestamp_millis_opt(ended_at_ms).single() else {
        return "".into();
    };
    let now = Local::now();
    let days = (now.date_naive() - dt.date_naive()).num_days();
    if days <= 0 {
        if (now - dt).num_minutes() < 60 {
            format!("{} min ago", (now - dt).num_minutes().max(1))
        } else {
            "Today".into()
        }
    } else if days == 1 {
        "Yesterday".into()
    } else {
        dt.format("%b %-d").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_game(index: usize) -> GameRecord {
        let older = index >= 20;
        GameRecord {
            match_id: format!("NA1_{index}"),
            champion: if older {
                "Orianna".into()
            } else {
                "Ahri".into()
            },
            opponent: "Syndra".into(),
            role: "Mid lane".into(),
            queue: "Ranked Solo/Duo".into(),
            won: !older,
            kills: if older { 2 } else { 8 },
            deaths: if older { 8 } else { 3 },
            assists: if older { 4 } else { 11 },
            cs: if older { 140 } else { 241 },
            gold: if older { 9000 } else { 13470 },
            vision: if older { 10 } else { 22 },
            damage_share: 0.25,
            kill_participation: 0.6,
            control_wards: 2,
            cs_at_10: Some(if older { 55 } else { 78 }),
            duration_secs: 1800,
            ended_at_ms: 1_800_000_000_000 - (index as i64) * 3_600_000,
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
        }
    }

    fn game(champion: &str, role: &str, cs: i32, cs_at_10: i32) -> GameRecord {
        GameRecord {
            match_id: format!("{champion}-{role}-{cs}"),
            champion: champion.into(),
            opponent: "Jinx".into(),
            role: role.into(),
            queue: "Ranked Solo/Duo".into(),
            won: true,
            kills: 6,
            deaths: 2,
            assists: 7,
            cs,
            gold: 13000,
            vision: 18,
            damage_share: 0.27,
            kill_participation: 0.55,
            control_wards: 2,
            cs_at_10: Some(cs_at_10),
            duration_secs: 1800,
            ended_at_ms: 1,
            items: vec![],
            gold_lead: vec![],
            death_minutes: vec![],
            cs_curve: vec![
                ChartPoint {
                    minute: 0.0,
                    value: 0.0,
                },
                ChartPoint {
                    minute: 10.0,
                    value: cs_at_10 as f64,
                },
                ChartPoint {
                    minute: 30.0,
                    value: cs as f64,
                },
            ],
            wards_before_deaths: vec![],
            first_kill_minute: None,
            dragon_fight: None,
            enemies: Vec::new(),
        }
    }

    fn sample_games(count: usize) -> Vec<GameRecord> {
        (0..count).map(sample_game).collect()
    }

    #[test]
    fn last_20_and_last_50_differ_when_more_than_20_games_exist() {
        let games = sample_games(50);
        let last20 = trends_view(&games, &[], 20);
        let last50 = trends_view(&games, &[], 50);

        assert_eq!(last20.range, 20);
        assert_eq!(last50.range, 50);
        assert_eq!(last20.title, "Your last 20 games");
        assert_eq!(last50.title, "Your last 50 games");
        assert_eq!(last20.games.len(), 20);
        assert_eq!(last50.games.len(), 50);
        assert_eq!(last20.subtitle, "20 wins, 0 losses.");
        assert_eq!(last50.subtitle, "20 wins, 30 losses.");
        assert_ne!(last20.cards[0].value, last50.cards[0].value);
        assert_ne!(last20.cards[0].series, last50.cards[0].series);
        assert_eq!(last20.cards[0].series.len(), 20);
        assert_eq!(last50.cards[0].series.len(), 50);
        assert_ne!(last20.cards[1].value, last50.cards[1].value);
    }

    #[test]
    fn last_20_and_last_50_share_the_loaded_games_when_only_20_exist() {
        let games = sample_games(20);
        let last20 = trends_view(&games, &[], 20);
        let last50 = trends_view(&games, &[], 50);

        assert_eq!(last20.games.len(), 20);
        assert_eq!(last50.games.len(), 20);
        assert_eq!(last20.cards[0].value, last50.cards[0].value);
        assert_eq!(last20.subtitle, "20 wins, 0 losses.");
        assert_eq!(last50.subtitle, "20 wins, 0 losses. 20 games available.");
        assert_eq!(last50.title, "Your last 50 games");
    }

    #[test]
    fn versus_heading_follows_the_selected_role() {
        let you = vec![game("Kaisa", "Bot", 208, 69)];
        let view = versus_view(&you, &[], "Kaisa", "Bot", "Last 9 games");
        assert_eq!(view.title, "Kaisa bot, you and Challenger");
        assert_eq!(view.role, "Bot");
    }

    #[test]
    fn missing_challenger_games_are_not_shown_as_zero_averages() {
        let you = vec![game("Kaisa", "Bot", 208, 69)];
        let view = versus_view(&you, &[], "Kaisa", "Bot", "Last 9 games");
        assert_eq!(view.summary, "Challenger match data is not available");
        let row = &view.groups[0].rows[0];
        assert_eq!(row.you, "69");
        assert_eq!(row.challenger, "—");
        assert_eq!(row.difference, "—");
        assert!(view.cs_chart.challenger.is_empty());
        assert!(view
            .start_notes
            .iter()
            .all(|note| !note.body.contains("average 0")));
    }

    #[test]
    fn versus_compares_challenger_games_for_the_selected_champion_and_role() {
        let you = vec![game("Kaisa", "Bot", 208, 69)];
        let challenger = vec![
            game("Kaisa", "Bot", 260, 84),
            game("Kaisa", "Mid lane", 240, 80),
            game("Ahri", "Bot", 200, 70),
        ];
        let view = versus_view(&you, &challenger, "Kaisa", "Bot", "Last 9 games");
        assert_eq!(view.title, "Kaisa bot, you and Challenger");
        assert!(view.subtitle.contains("1 Kaisa games from stored Challenger"));
        assert_eq!(view.groups[0].rows[0].challenger, "84");
        assert_ne!(view.groups[0].rows[0].challenger, "0");
        assert!(!view.cs_chart.challenger.is_empty());
        assert!(view.cs_chart.challenger_end > 0.0);
    }

    fn line(
        champion: &str,
        role: &str,
        kills: i32,
        deaths: i32,
        assists: i32,
        cs: i32,
        gold: i32,
        vision: i32,
        kp: f64,
    ) -> ParticipantLine {
        ParticipantLine {
            champion: champion.into(),
            role: role.into(),
            kills,
            deaths,
            assists,
            cs,
            gold,
            vision,
            kill_participation: kp,
        }
    }

    fn comparison_game(
        champion: &str,
        role: &str,
        opponent: &str,
        kills: i32,
        deaths: i32,
        assists: i32,
        cs: i32,
        gold: i32,
        vision: i32,
        kp: f64,
        enemies: Vec<ParticipantLine>,
    ) -> GameRecord {
        GameRecord {
            match_id: "NA1_LAST".into(),
            champion: champion.into(),
            opponent: opponent.into(),
            role: role.into(),
            queue: "Ranked Solo/Duo".into(),
            won: true,
            kills,
            deaths,
            assists,
            cs,
            gold,
            vision,
            damage_share: 0.27,
            kill_participation: kp,
            control_wards: 0,
            cs_at_10: Some(83),
            duration_secs: 1768,
            ended_at_ms: 1,
            items: vec![],
            gold_lead: vec![ChartPoint {
                minute: 15.0,
                value: 201.0,
            }],
            death_minutes: vec![2.4, 3.59, 13.54, 21.57, 26.31],
            cs_curve: vec![],
            wards_before_deaths: vec![false, false, true, true, true],
            first_kill_minute: Some(6.54),
            dragon_fight: None,
            enemies,
        }
    }

    fn bar<'a>(card: &'a StatCard, key: &str) -> &'a StatBar {
        card.graph
            .bars
            .iter()
            .find(|bar| bar.key == key)
            .unwrap_or_else(|| panic!("missing {key} bar"))
    }

    #[test]
    fn last_game_compares_lane_opponent_enemy_team_and_challenger() {
        let last = comparison_game(
            "Kaisa",
            "Bot",
            "Tristana",
            5,
            5,
            11,
            239,
            14254,
            28,
            0.48,
            vec![
                line("Tristana", "Bot", 4, 6, 7, 210, 12800, 18, 0.41),
                line("Nautilus", "Support", 1, 7, 12, 32, 7800, 62, 0.48),
                line("LeeSin", "Jungle", 6, 5, 8, 160, 12100, 22, 0.52),
                line("Ahri", "Mid lane", 5, 4, 6, 220, 13100, 20, 0.44),
                line("Gnar", "Top", 3, 5, 4, 198, 11900, 16, 0.33),
            ],
        );
        let recent = comparison_game(
            "Kaisa",
            "Bot",
            "Jinx",
            8,
            3,
            10,
            250,
            15000,
            30,
            0.62,
            vec![],
        );
        let challenger = vec![
            comparison_game(
                "Kaisa",
                "Bot",
                "Ezreal",
                7,
                3,
                8,
                270,
                15500,
                24,
                0.61,
                vec![],
            ),
            comparison_game(
                "Kaisa",
                "Bot",
                "Jhin",
                6,
                4,
                9,
                260,
                14900,
                22,
                0.58,
                vec![],
            ),
            comparison_game(
                "Ahri",
                "Mid lane",
                "Syndra",
                9,
                2,
                8,
                240,
                14800,
                21,
                0.66,
                vec![],
            ),
        ];
        let review = last_game_review(&[last, recent], &challenger).unwrap();
        assert_eq!(review.stats.len(), 5);
        assert!(review.stats[0].comparison.contains("your average"));

        let kda = &review.stats[0];
        assert_eq!(bar(kda, "you").display, "3.2");
        assert!(bar(kda, "average").available);
        assert_eq!(bar(kda, "lane").label, "Tristana");
        assert_eq!(bar(kda, "lane").display, "1.8");
        assert!(bar(kda, "enemy").available);
        assert!(bar(kda, "challenger").available);
        let chall_kda = bar(kda, "challenger").value.unwrap();
        assert!((chall_kda - 4.375).abs() < 0.01);

        let cs = &review.stats[1];
        assert_eq!(bar(cs, "you").display, "8.1");
        assert_eq!(bar(cs, "lane").display, "7.1");
        assert!(bar(cs, "enemy").value.unwrap() > 0.0);
        assert!(bar(cs, "challenger").value.unwrap() > 8.5);

        let gold = &review.stats[2];
        assert_eq!(bar(gold, "lane").label, "Tristana");
        assert!(bar(gold, "enemy").available);

        let vision = &review.stats[3];
        assert!(bar(vision, "enemy").value.unwrap() > bar(vision, "lane").value.unwrap());

        let kp = &review.stats[4];
        assert_eq!(bar(kp, "you").display, "48%");
        assert_eq!(bar(kp, "lane").display, "41%");
        assert!(review
            .takeaways
            .iter()
            .any(|row| row.body.contains("Challenger Kaisa bot")));
        assert!(review
            .stats
            .iter()
            .all(|card| card.graph.missing_note.is_none()));
    }

    #[test]
    fn missing_challenger_or_enemy_data_is_unavailable_not_zero() {
        let last = comparison_game(
            "Kaisa",
            "Bot",
            "Tristana",
            5,
            5,
            11,
            239,
            14254,
            28,
            0.48,
            vec![],
        );
        let wrong_role = comparison_game(
            "Kaisa",
            "Mid lane",
            "Syndra",
            9,
            1,
            4,
            220,
            14000,
            18,
            0.7,
            vec![],
        );
        let review = last_game_review(&[last], &[wrong_role]).unwrap();
        for card in &review.stats {
            let challenger = bar(card, "challenger");
            assert!(!challenger.available);
            assert_eq!(challenger.value, None);
            assert_eq!(challenger.display, "Unavailable");
            let lane = bar(card, "lane");
            assert!(!lane.available);
            assert_eq!(lane.value, None);
            let enemy = bar(card, "enemy");
            assert!(!enemy.available);
            assert_eq!(enemy.value, None);
            assert!(card
                .graph
                .missing_note
                .as_deref()
                .unwrap()
                .contains("unavailable"));
            assert!(!card
                .graph
                .bars
                .iter()
                .any(|bar| bar.available && bar.value == Some(0.0) && bar.key != "you"));
        }
        assert!(review.takeaways.iter().any(|row| {
            row.body
                .contains("Challenger data for Kaisa bot is unavailable")
        }));
        assert!(review.stats[1].comparison.contains("average"));
    }

    #[test]
    fn enemy_team_comparison_does_not_wait_for_challenger_data() {
        let last = comparison_game(
            "Kaisa",
            "Bot",
            "Tristana",
            5,
            5,
            11,
            239,
            14254,
            28,
            0.48,
            vec![line("Tristana", "Bot", 4, 6, 7, 210, 12800, 18, 0.41)],
        );
        let review = last_game_review(&[last], &[]).unwrap();
        assert!(bar(&review.stats[0], "lane").available);
        assert!(bar(&review.stats[0], "enemy").available);
        assert!(!bar(&review.stats[0], "challenger").available);
        assert_eq!(bar(&review.stats[1], "lane").display, "7.1");
    }
}
