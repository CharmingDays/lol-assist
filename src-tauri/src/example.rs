#![allow(dead_code)]

use crate::models::*;

pub fn dashboard(riot_id: &str, region: &str) -> Dashboard {
    Dashboard {
        player: PlayerIdentity {
            riot_id: riot_id.to_string(),
            region: region.to_string(),
        },
        status: DataStatus {
            source: "example".into(),
            source_label: "Example data".into(),
            mongodb_configured: false,
            mongodb_connected: false,
            challenger_matches: 0,
            player_matches: 0,
            config_path: None,
            detail: "No MongoDB data source is configured. These screens use labeled example games so the layout can be reviewed.".into(),
        },
        last_game: last_game(),
        trends: trends(20),
        versus: versus("Ahri", "Mid lane", "Last 9 games"),
    }
}

pub fn last_game() -> LastGameReview {
    LastGameReview {
        result: "Victory".into(),
        won: true,
        champion: "Ahri".into(),
        role: "mid lane".into(),
        opponent: "Syndra".into(),
        queue: "Ranked Solo/Duo".into(),
        duration: "31:42".into(),
        ended_ago: "ended 4 minutes ago".into(),
        kda: "8 / 3 / 11".into(),
        items: vec![6655, 3020, 4645, 3157, 3089, 3135],
        stats: vec![
            StatCard {
                label: "KDA ratio".into(),
                value: "6.3".into(),
                detail: "8 / 3 / 11".into(),
                comparison: "3.1 above your average".into(),
                tone: "good".into(),
            },
            StatCard {
                label: "CS".into(),
                value: "241".into(),
                detail: "7.6 per min".into(),
                comparison: "0.4 per min above average".into(),
                tone: "good".into(),
            },
            StatCard {
                label: "Gold".into(),
                value: "13,470".into(),
                detail: "425 per min".into(),
                comparison: "29 per min above average".into(),
                tone: "good".into(),
            },
            StatCard {
                label: "Vision score".into(),
                value: "19".into(),
                detail: "0.60 per min".into(),
                comparison: "0.13 per min below average".into(),
                tone: "bad".into(),
            },
            StatCard {
                label: "Kill participation".into(),
                value: "61%".into(),
                detail: "19 of 31 kills".into(),
                comparison: "4 points above average".into(),
                tone: "good".into(),
            },
        ],
        summary_title: "You won lane, then two river deaths nearly handed it back".into(),
        summary_body: "You led Syndra by 1,240 gold at 15 minutes. Two of your three deaths came between 20 and 24 minutes and cut that lead to 520. The teamfight win at 28:30 put the game away.".into(),
        takeaways: vec![
            Takeaway {
                kind: "fix".into(),
                label: "Fix first".into(),
                title: "Place a ward before you walk into river".into(),
                body: "You died there at 20:49 and 23:12. You had not placed a ward in the two minutes before either death.".into(),
            },
            Takeaway {
                kind: "keep".into(),
                label: "Keep doing".into(),
                title: "Your early farming".into(),
                body: "You had 78 CS at 10 minutes, 7 more than your Ahri average. That is where the gold lead started.".into(),
            },
            Takeaway {
                kind: "next".into(),
                label: "Next game".into(),
                title: "Buy two control wards before 15 minutes".into(),
                body: "You bought one this game. Challenger Ahri players average 2.6 a game.".into(),
            },
        ],
        gold_lead: GoldLeadChart {
            points: vec![
                pt(0.0, 0.0),
                pt(3.0, 80.0),
                pt(6.0, 220.0),
                pt(9.0, 410.0),
                pt(12.0, 780.0),
                pt(15.0, 1240.0),
                pt(18.0, 1380.0),
                pt(20.0, 1460.0),
                pt(20.8, 1180.0),
                pt(22.0, 980.0),
                pt(23.2, 720.0),
                pt(24.0, 520.0),
                pt(26.0, 860.0),
                pt(28.5, 1380.0),
                pt(30.0, 1680.0),
                pt(31.7, 1920.0),
            ],
            deaths: vec![
                DeathMarker { minute: 20.8, value: 1180.0 },
                DeathMarker { minute: 23.2, value: 720.0 },
            ],
            y_max: 2000.0,
        },
        key_moments: vec![
            KeyMoment { time: "06:20".into(), tone: "good".into(), text: "First kill on Syndra".into() },
            KeyMoment { time: "14:05".into(), tone: "good".into(), text: "Dragon fight, 2 kills and 1 assist".into() },
            KeyMoment { time: "20:48".into(), tone: "bad".into(), text: "Died alone in top river".into() },
            KeyMoment { time: "23:12".into(), tone: "bad".into(), text: "Died in river, Baron lost 28 seconds later".into() },
            KeyMoment { time: "28:30".into(), tone: "good".into(), text: "Teamfight won, 3 kills for you".into() },
        ],
    }
}

pub fn trends(range: u32) -> TrendsView {
    let games = recent_games();
    let take = range.clamp(10, 50) as usize;
    let visible: Vec<RecentGame> = games.into_iter().take(take.min(8)).collect();
    let (wins, losses, title, subtitle, cards, changes) = match range {
        10 => (
            6,
            4,
            "Your last 10 games",
            "6 wins, 4 losses. Mid lane, Ranked Solo/Duo.",
            vec![
                trend_card("CS per minute", "7.4", "up 0.2 in your last 10", "good", &[7.1, 7.0, 7.3, 7.2, 7.5, 7.4, 7.6, 7.5, 7.7, 7.6], 8.3, "Challenger mid 8.3"),
                trend_card("Deaths per game", "4.6", "down 0.5 in your last 10", "good", &[5.0, 6.0, 4.0, 5.0, 3.0, 6.0, 4.0, 5.0, 3.0, 5.0], 4.4, "Challenger mid 4.4"),
                trend_card("Vision score per minute", "0.70", "down 0.06 in your last 10", "bad", &[0.78, 0.76, 0.74, 0.73, 0.72, 0.71, 0.70, 0.69, 0.68, 0.70], 0.92, "Challenger mid 0.92"),
                trend_card("Gold per minute", "409", "up 13 in your last 10", "good", &[390.0, 388.0, 396.0, 401.0, 405.0, 398.0, 412.0, 418.0, 409.0, 425.0], 438.0, "Challenger mid 438"),
            ],
            last10_changes(),
        ),
        50 => (
            27,
            23,
            "Your last 50 games",
            "27 wins, 23 losses. Mid lane, Ranked Solo/Duo.",
            vec![
                trend_card("CS per minute", "7.0", "up 0.2 in your last 10", "good", &series_cs_50(), 8.3, "Challenger mid 8.3"),
                trend_card("Deaths per game", "5.4", "down 0.4 in your last 10", "good", &series_deaths_50(), 4.4, "Challenger mid 4.4"),
                trend_card("Vision score per minute", "0.76", "down 0.04 in your last 10", "bad", &series_vision_50(), 0.92, "Challenger mid 0.92"),
                trend_card("Gold per minute", "388", "up 8 in your last 10", "good", &series_gold_50(), 438.0, "Challenger mid 438"),
            ],
            last50_changes(),
        ),
        _ => (
            11,
            9,
            "Your last 20 games",
            "11 wins, 9 losses. Mid lane, Ranked Solo/Duo.",
            vec![
                trend_card("CS per minute", "7.2", "up 0.4 in your last 10", "good", &[6.8, 6.9, 7.0, 6.7, 7.1, 7.0, 7.2, 6.9, 7.3, 7.1, 7.4, 7.2, 7.5, 7.3, 7.6, 7.2, 7.5, 7.4, 7.6, 7.6], 8.3, "Challenger mid 8.3"),
                trend_card("Deaths per game", "5.1", "down 1.0 in your last 10", "good", &[6.0, 5.0, 7.0, 4.0, 6.0, 5.0, 6.0, 4.0, 7.0, 5.0, 6.0, 4.0, 5.0, 7.0, 3.0, 6.0, 5.0, 4.0, 6.0, 3.0], 4.4, "Challenger mid 4.4"),
                trend_card("Vision score per minute", "0.73", "down 0.06 in your last 10", "bad", &[0.80, 0.79, 0.78, 0.77, 0.76, 0.78, 0.75, 0.74, 0.76, 0.73, 0.74, 0.72, 0.75, 0.71, 0.70, 0.74, 0.69, 0.70, 0.66, 0.60], 0.92, "Challenger mid 0.92"),
                trend_card("Gold per minute", "396", "up 13 in your last 10", "good", &[378.0, 382.0, 380.0, 386.0, 384.0, 390.0, 388.0, 393.0, 391.0, 397.0, 394.0, 400.0, 398.0, 405.0, 402.0, 409.0, 418.0, 381.0, 372.0, 425.0], 438.0, "Challenger mid 438"),
            ],
            last20_changes(),
        ),
    };
    let _ = (wins, losses);
    TrendsView {
        title: title.into(),
        subtitle: subtitle.into(),
        range: if range == 10 || range == 50 { range } else { 20 },
        cards,
        games: visible,
        changes,
    }
}

pub fn versus(champion: &str, role: &str, sample: &str) -> VersusView {
    let champion = if champion.is_empty() { "Ahri" } else { champion };
    let role = if role.is_empty() { "Mid lane" } else { role };
    let sample = if sample.is_empty() { "Last 9 games" } else { sample };
    let (you_games, chall_games) = match sample {
        "Last 5 games" => (5, 22),
        "Last 20 games" => (18, 64),
        _ => (9, 38),
    };

    VersusView {
        title: format!(
            "{champion} {}, you and Challenger",
            if role == "Mid lane" {
                "mid".to_string()
            } else {
                role.to_lowercase()
            }
        ),
        subtitle: format!("Your last {you_games} {champion} games beside {chall_games} {champion} games from NA Challenger players."),
        summary: "You are ahead in 2 stats and behind in 7".into(),
        champion: champion.into(),
        role: role.into(),
        sample: sample.into(),
        champions: vec!["Ahri".into(), "Orianna".into(), "Syndra".into(), "Viktor".into()],
        roles: vec!["Mid lane".into(), "Top".into(), "Jungle".into(), "Bot".into(), "Support".into()],
        samples: vec!["Last 5 games".into(), "Last 9 games".into(), "Last 20 games".into()],
        groups: vec![
            CompareGroup {
                title: "Farming and gold".into(),
                rows: vec![
                    row("CS at 10 minutes", "71", "82", "13% behind", 0.72, false),
                    row("CS per minute", "7.3", "8.4", "13% behind", 0.70, false),
                    row("Gold per minute", "409", "441", "7% behind", 0.48, false),
                ],
            },
            CompareGroup {
                title: "Fighting".into(),
                rows: vec![
                    row("Share of team damage", "28.4%", "27.0%", "5% ahead", 0.28, true),
                    row("Kill participation", "64%", "62%", "3% ahead", 0.22, true),
                    row("KDA ratio", "3.9", "4.1", "5% behind", 0.30, false),
                    row("Deaths", "4.6", "4.2", "10% more", 0.42, false),
                ],
            },
            CompareGroup {
                title: "Vision".into(),
                rows: vec![
                    row("Vision score per minute", "0.68", "0.95", "28% behind", 0.78, false),
                    row("Control wards bought", "1.1", "2.6", "58% behind", 1.0, false),
                ],
            },
        ],
        cs_chart: CsChart {
            you: vec![pt(0.0, 0.0), pt(5.0, 32.0), pt(10.0, 71.0), pt(15.0, 108.0), pt(20.0, 146.0), pt(25.0, 182.0), pt(30.0, 219.0)],
            challenger: vec![pt(0.0, 0.0), pt(5.0, 38.0), pt(10.0, 82.0), pt(15.0, 124.0), pt(20.0, 168.0), pt(25.0, 210.0), pt(30.0, 252.0)],
            you_end: 219.0,
            challenger_end: 252.0,
            y_max: 280.0,
        },
        start_notes: vec![
            StartNote {
                tone: "next".into(),
                title: "Control wards".into(),
                body: "You buy 1.1 a game and they buy 2.6. This is your widest gap and the cheapest to close, at 75 gold each.".into(),
            },
            StartNote {
                tone: "fix".into(),
                title: "First 10 minutes of farm".into(),
                body: "You are 11 CS down by 10 minutes, and the gap grows to 33 by 30 minutes.".into(),
            },
            StartNote {
                tone: "keep".into(),
                title: "Keep fighting the way you do".into(),
                body: "You deal 28.4% of your team's damage, a little more than Challenger Ahri players.".into(),
            },
        ],
    }
}

fn recent_games() -> Vec<RecentGame> {
    vec![
        game("Ahri", true, "8 / 3 / 11", "7.6", "0.60", "425", "31:42", "4 min ago"),
        game("Orianna", false, "3 / 6 / 7", "7.2", "0.74", "372", "34:10", "Today"),
        game("Ahri", true, "7 / 4 / 9", "7.5", "0.66", "418", "28:55", "Today"),
        game("Syndra", false, "5 / 7 / 4", "6.9", "0.70", "381", "30:21", "Yesterday"),
        game("Ahri", true, "9 / 2 / 8", "7.9", "0.64", "447", "26:48", "Yesterday"),
        game("Viktor", true, "6 / 5 / 10", "7.5", "0.75", "409", "35:36", "Dec 24"),
        game("Ahri", false, "4 / 6 / 6", "6.8", "0.69", "377", "29:14", "Dec 24"),
        game("Orianna", true, "5 / 3 / 13", "7.5", "0.81", "402", "33:02", "Dec 23"),
    ]
}

fn last20_changes() -> Vec<ChangeNote> {
    vec![
        ChangeNote {
            tone: "fix".into(),
            title: "Vision keeps slipping".into(),
            body: "0.70 a minute over your last 10 games, down from 0.76 in the 10 before. Work on this one next.".into(),
        },
        ChangeNote {
            tone: "keep".into(),
            title: "You are dying less".into(),
            body: "4.6 deaths a game over your last 10, down from 5.6. Challenger mids average 4.4.".into(),
        },
        ChangeNote {
            tone: "keep".into(),
            title: "Your farming is improving".into(),
            body: "7.4 CS a minute, up from 7.0. You need about one more a minute to match Challenger mids.".into(),
        },
        ChangeNote {
            tone: "next".into(),
            title: "Ahri is your strongest pick".into(),
            body: "You won 6 of 9 on Ahri and 5 of 11 on everyone else.".into(),
        },
    ]
}

fn last10_changes() -> Vec<ChangeNote> {
    vec![
        ChangeNote {
            tone: "fix".into(),
            title: "Vision is still the gap".into(),
            body: "0.70 vision score a minute over these 10 games. Challenger mids sit at 0.92.".into(),
        },
        ChangeNote {
            tone: "keep".into(),
            title: "Deaths are closer to Challenger".into(),
            body: "4.6 deaths a game, against a Challenger mid average of 4.4.".into(),
        },
        ChangeNote {
            tone: "next".into(),
            title: "Keep the Ahri games coming".into(),
            body: "Most of the recent wins in this sample are Ahri games.".into(),
        },
    ]
}

fn last50_changes() -> Vec<ChangeNote> {
    vec![
        ChangeNote {
            tone: "fix".into(),
            title: "Vision never recovered".into(),
            body: "The last 10 games are still below the 50-game vision average.".into(),
        },
        ChangeNote {
            tone: "keep".into(),
            title: "The recent block is cleaner".into(),
            body: "Deaths and CS in the latest 10 games are better than the 50-game baseline.".into(),
        },
        ChangeNote {
            tone: "next".into(),
            title: "Ahri remains the best sample".into(),
            body: "Use the Versus Challenger screen on Ahri mid to see the remaining farm and ward gaps.".into(),
        },
    ]
}

fn trend_card(label: &str, value: &str, delta: &str, tone: &str, series: &[f64], challenger_mid: f64, challenger_label: &str) -> TrendCard {
    TrendCard {
        label: label.into(),
        value: value.into(),
        delta: delta.into(),
        tone: tone.into(),
        series: series.to_vec(),
        challenger_mid,
        challenger_label: challenger_label.into(),
    }
}

fn game(champion: &str, won: bool, kda: &str, cs: &str, vision: &str, gold: &str, length: &str, played: &str) -> RecentGame {
    RecentGame {
        champion: champion.into(),
        result: if won { "Win".into() } else { "Loss".into() },
        won,
        kda: kda.into(),
        cs_per_min: cs.into(),
        vision_per_min: vision.into(),
        gold_per_min: gold.into(),
        length: length.into(),
        played: played.into(),
    }
}

fn row(label: &str, you: &str, challenger: &str, difference: &str, bar: f64, ahead: bool) -> CompareRow {
    CompareRow {
        label: label.into(),
        you: you.into(),
        challenger: challenger.into(),
        difference: difference.into(),
        bar,
        ahead,
    }
}

fn pt(minute: f64, value: f64) -> ChartPoint {
    ChartPoint { minute, value }
}

fn series_cs_50() -> Vec<f64> {
    (0..20).map(|i| 6.6 + (i as f64) * 0.03).collect()
}
fn series_deaths_50() -> Vec<f64> {
    vec![6.0, 5.0, 7.0, 6.0, 5.0, 6.0, 4.0, 7.0, 5.0, 6.0, 5.0, 4.0, 6.0, 5.0, 4.0, 6.0, 5.0, 4.0, 5.0, 3.0]
}
fn series_vision_50() -> Vec<f64> {
    (0..20).map(|i| 0.82 - (i as f64) * 0.006).collect()
}
fn series_gold_50() -> Vec<f64> {
    (0..20).map(|i| 370.0 + (i as f64) * 1.8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_last_game_matches_approved_numbers() {
        let game = last_game();
        assert_eq!(game.kda, "8 / 3 / 11");
        assert_eq!(game.stats[1].value, "241");
        assert_eq!(game.gold_lead.deaths.len(), 2);
        assert!(game.takeaways.iter().any(|row| row.label == "Fix first"));
    }

    #[test]
    fn example_trends_default_to_last_20() {
        let view = trends(20);
        assert_eq!(view.title, "Your last 20 games");
        assert_eq!(view.games.len(), 8);
        assert_eq!(view.cards[0].value, "7.2");
    }
}
