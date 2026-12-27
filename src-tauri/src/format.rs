pub fn kda_ratio(kills: i32, deaths: i32, assists: i32) -> f64 {
    let denom = deaths.max(1) as f64;
    (kills + assists) as f64 / denom
}

pub fn per_min(total: f64, duration_secs: i32) -> f64 {
    let minutes = (duration_secs.max(1) as f64) / 60.0;
    total / minutes
}

pub fn format_duration(duration_secs: i32) -> String {
    let minutes = duration_secs / 60;
    let seconds = duration_secs % 60;
    format!("{minutes}:{seconds:02}")
}

pub fn format_clock(minute: f64) -> String {
    let total = (minute * 60.0).round() as i32;
    format_duration(total.max(0))
}

pub fn format_int(value: i32) -> String {
    let sign = if value < 0 { "-" } else { "" };
    let digits = value.abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{sign}{}", out.chars().rev().collect::<String>())
}

pub fn format_one(value: f64) -> String {
    format!("{value:.1}")
}

pub fn format_two(value: f64) -> String {
    format!("{value:.2}")
}

pub fn pct(value: f64) -> String {
    format!("{:.0}%", value * 100.0)
}

pub fn role_label(role: &str) -> String {
    match role.to_uppercase().as_str() {
        "MIDDLE" | "MID" => "mid lane".into(),
        "TOP" => "top".into(),
        "JUNGLE" => "jungle".into(),
        "BOTTOM" | "BOT" | "ADC" => "bot".into(),
        "UTILITY" | "SUPPORT" => "support".into(),
        other => other.to_lowercase(),
    }
}

pub fn role_title(role: &str) -> String {
    match role.to_uppercase().as_str() {
        "MIDDLE" | "MID" => "Mid lane".into(),
        "TOP" => "Top".into(),
        "JUNGLE" => "Jungle".into(),
        "BOTTOM" | "BOT" | "ADC" => "Bot".into(),
        "UTILITY" | "SUPPORT" => "Support".into(),
        other => other.to_string(),
    }
}

pub fn queue_label(queue_id: i32, fallback: &str) -> String {
    match queue_id {
        420 => "Ranked Solo/Duo".into(),
        440 => "Ranked Flex".into(),
        400 => "Normal Draft".into(),
        430 => "Normal Blind".into(),
        450 => "ARAM".into(),
        _ if !fallback.is_empty() => fallback.to_string(),
        _ => "Match".into(),
    }
}
