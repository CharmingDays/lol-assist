/// Extract a comparable patch label from a Match-V5 `info.gameVersion`.
/// `"15.24.123.4567"` becomes `"15.24"`.
pub fn patch_from_game_version(game_version: &str) -> Option<String> {
    let trimmed = game_version.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split('.');
    let major = parts.next()?.trim();
    let minor = parts.next()?.trim();
    if major.is_empty() || minor.is_empty() {
        return None;
    }
    if !major.chars().all(|ch| ch.is_ascii_digit()) || !minor.chars().all(|ch| ch.is_ascii_digit())
    {
        return None;
    }
    Some(format!("{major}.{minor}"))
}

pub fn current_patch_from_versions(versions: &[String]) -> Option<String> {
    versions.iter().find_map(|version| {
        patch_from_game_version(version).or_else(|| {
            let trimmed = version.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        })
    })
}

pub fn game_version_from_match(doc: &serde_json::Value) -> Option<String> {
    doc.pointer("/info/gameVersion")
        .and_then(|value| value.as_str())
        .map(|value| value.to_string())
        .or_else(|| {
            doc.get("gameVersion")
                .and_then(|value| value.as_str())
                .map(|value| value.to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_patch_from_match_game_version() {
        assert_eq!(
            patch_from_game_version("15.24.123.4567").as_deref(),
            Some("15.24")
        );
        assert_eq!(patch_from_game_version("14.1").as_deref(), Some("14.1"));
        assert_eq!(patch_from_game_version(""), None);
    }

    #[test]
    fn current_patch_prefers_first_ddragon_version() {
        let versions = vec!["15.24.1".into(), "15.23.1".into()];
        assert_eq!(
            current_patch_from_versions(&versions).as_deref(),
            Some("15.24")
        );
    }
}
