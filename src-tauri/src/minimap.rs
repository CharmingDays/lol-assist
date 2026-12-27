use crate::models::{CombatEvent, KillDeathMap, MapMarker};
use serde_json::Value;

/// Summoner's Rift timeline bounds used by Match-V5 and LCU kill events.
pub const SR_MIN_X: f64 = -120.0;
pub const SR_MIN_Y: f64 = -120.0;
pub const SR_MAX_X: f64 = 14870.0;
pub const SR_MAX_Y: f64 = 14980.0;

/// Convert a timeline position onto Data Dragon `map11.png` as percentages.
/// Game Y grows toward the top of the Rift; the minimap Y grows downward.
/// The official image is square, including the black corners outside the Rift.
pub fn map_to_minimap(x: f64, y: f64) -> (f64, f64) {
    let width = SR_MAX_X - SR_MIN_X;
    let height = SR_MAX_Y - SR_MIN_Y;
    let map_x = ((x - SR_MIN_X) / width) * 100.0;
    let map_y = (1.0 - (y - SR_MIN_Y) / height) * 100.0;
    (map_x.clamp(0.0, 100.0), map_y.clamp(0.0, 100.0))
}

pub fn event_position(event: &Value) -> Option<(f64, f64)> {
    let position = event.get("position")?;
    let x = json_coord(position, "x")?;
    let y = json_coord(position, "y")?;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    Some((x, y))
}

pub fn combat_from_timeline(
    timeline: Option<&Value>,
    participant_id: i32,
) -> (Vec<CombatEvent>, Vec<CombatEvent>) {
    let Some(timeline) = timeline else {
        return (Vec::new(), Vec::new());
    };
    let timeline = crate::organize::timeline_payload(timeline);
    let info = timeline.get("info").unwrap_or(&timeline);
    let frames = info
        .get("frames")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    let mut kills = Vec::new();
    let mut deaths = Vec::new();
    for frame in &frames {
        let Some(events) = frame.get("events").and_then(|value| value.as_array()) else {
            continue;
        };
        for event in events {
            if json_str(event, "type").as_deref() != Some("CHAMPION_KILL") {
                continue;
            }
            let minute = json_i64(event, "timestamp").unwrap_or(0) as f64 / 60000.0;
            let victim = json_i32(event, "victimId").unwrap_or(0);
            let killer = json_i32(event, "killerId").unwrap_or(0);
            let (x, y) = match event_position(event) {
                Some((x, y)) => (Some(x), Some(y)),
                None => (None, None),
            };
            let combat = CombatEvent { minute, x, y };
            if victim == participant_id {
                deaths.push(combat);
            } else if killer == participant_id {
                kills.push(combat);
            }
        }
    }
    (kills, deaths)
}

pub fn kill_death_map(kills: &[CombatEvent], deaths: &[CombatEvent]) -> KillDeathMap {
    let mut markers = Vec::new();
    let mut unplotted = 0;
    for event in kills {
        push_marker(&mut markers, &mut unplotted, "kill", event);
    }
    for event in deaths {
        push_marker(&mut markers, &mut unplotted, "death", event);
    }
    markers.sort_by(|a, b| {
        a.minute
            .partial_cmp(&b.minute)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    KillDeathMap { markers, unplotted }
}

fn push_marker(
    markers: &mut Vec<MapMarker>,
    unplotted: &mut usize,
    kind: &str,
    event: &CombatEvent,
) {
    match (event.x, event.y) {
        (Some(x), Some(y)) => {
            let (map_x, map_y) = map_to_minimap(x, y);
            markers.push(MapMarker {
                kind: kind.into(),
                time: crate::format::format_clock(event.minute),
                minute: event.minute,
                map_x,
                map_y,
            });
        }
        _ => *unplotted += 1,
    }
}

fn json_coord(value: &Value, key: &str) -> Option<f64> {
    let found = value.get(key)?;
    found
        .as_f64()
        .or_else(|| found.as_i64().map(|num| num as f64))
        .or_else(|| found.as_u64().map(|num| num as f64))
}

fn json_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(|item| item.as_str())
        .map(|text| text.to_string())
}

fn json_i32(value: &Value, key: &str) -> Option<i32> {
    json_i64(value, key).map(|num| num as i32)
}

fn json_i64(value: &Value, key: &str) -> Option<i64> {
    let found = value.get(key)?;
    found
        .as_i64()
        .or_else(|| found.as_f64().map(|num| num as i64))
        .or_else(|| found.as_str().and_then(|text| text.parse().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn blue_side_low_coordinates_map_to_the_bottom_left() {
        let (x, y) = map_to_minimap(400.0, 400.0);
        assert!(x < 10.0, "blue fountain x should sit on the left, got {x}");
        assert!(
            y > 90.0,
            "blue fountain y should sit at the bottom, got {y}"
        );
    }

    #[test]
    fn red_side_high_coordinates_map_to_the_top_right() {
        let (x, y) = map_to_minimap(14340.0, 14391.0);
        assert!(x > 90.0, "red fountain x should sit on the right, got {x}");
        assert!(y < 10.0, "red fountain y should sit at the top, got {y}");
    }

    #[test]
    fn mid_lane_maps_near_the_center() {
        let (x, y) = map_to_minimap(7400.0, 7400.0);
        assert!(
            (x - 50.0).abs() < 4.0,
            "mid x should be near center, got {x}"
        );
        assert!(
            (y - 50.0).abs() < 4.0,
            "mid y should be near center, got {y}"
        );
    }

    #[test]
    fn higher_game_y_moves_up_the_minimap() {
        let (_, low) = map_to_minimap(7000.0, 2000.0);
        let (_, high) = map_to_minimap(7000.0, 12000.0);
        assert!(
            high < low,
            "larger game y should appear higher on the minimap"
        );
    }

    #[test]
    fn missing_position_is_not_invented() {
        let event = json!({ "type": "CHAMPION_KILL", "killerId": 1, "victimId": 6 });
        assert!(event_position(&event).is_none());
        let partial = json!({ "position": { "x": 7000 } });
        assert!(event_position(&partial).is_none());
    }

    #[test]
    fn timeline_kills_and_deaths_keep_positions_when_present() {
        let timeline = json!({
            "info": {
                "frames": [
                    {
                        "events": [
                            {
                                "type": "CHAMPION_KILL",
                                "timestamp": 414000,
                                "killerId": 1,
                                "victimId": 6,
                                "position": { "x": 7005, "y": 6937 }
                            },
                            {
                                "type": "CHAMPION_KILL",
                                "timestamp": 144000,
                                "killerId": 6,
                                "victimId": 1
                            },
                            {
                                "type": "CHAMPION_KILL",
                                "timestamp": 834000,
                                "killerId": 7,
                                "victimId": 2,
                                "position": { "x": 1000, "y": 1000 }
                            }
                        ]
                    }
                ]
            }
        });
        let (kills, deaths) = combat_from_timeline(Some(&timeline), 1);
        assert_eq!(kills.len(), 1);
        assert_eq!(deaths.len(), 1);
        assert_eq!(kills[0].x, Some(7005.0));
        assert_eq!(kills[0].y, Some(6937.0));
        assert!(deaths[0].x.is_none());
        assert!(deaths[0].y.is_none());

        let map = kill_death_map(&kills, &deaths);
        assert_eq!(map.markers.len(), 1);
        assert_eq!(map.markers[0].kind, "kill");
        assert_eq!(map.unplotted, 1);
        let (expected_x, expected_y) = map_to_minimap(7005.0, 6937.0);
        assert!((map.markers[0].map_x - expected_x).abs() < 0.001);
        assert!((map.markers[0].map_y - expected_y).abs() < 0.001);
    }

    #[test]
    fn bundled_minimap_is_the_official_square_png() {
        let path =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../public/maps/map11.png");
        let bytes = std::fs::read(&path).expect("official minimap should be bundled with the app");
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        assert_eq!((width, height), (512, 512));
    }
}
