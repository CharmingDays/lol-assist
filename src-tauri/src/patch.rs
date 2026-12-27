/// Patch parsing and relevancy for stored League matches.
///
/// Riot `gameVersion` values look like `15.24.123.4567`. Comparisons use the
/// `major.minor` patch (`15.24`). A stored match stays relevant on the current
/// patch, then the previous patch if the current sample is thin, then any
/// remaining stored patch only as a last resort.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchWindow {
    pub current: Option<String>,
    pub previous: Option<String>,
    pub used: Vec<String>,
    pub widened: bool,
    pub stale: bool,
}

pub const MIN_PATCH_SAMPLE: usize = 8;

pub fn parse_patch(game_version: &str) -> Option<String> {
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

pub fn patch_sort_key(patch: &str) -> (u32, u32) {
    let parsed = parse_patch(&format!("{patch}.0")).unwrap_or_else(|| patch.to_string());
    let mut parts = parsed.split('.');
    let major = parts
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let minor = parts
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    (major, minor)
}

pub fn newest_patch<'a, I>(patches: I) -> Option<String>
where
    I: IntoIterator<Item = &'a str>,
{
    patches
        .into_iter()
        .filter(|patch| !patch.is_empty())
        .max_by_key(|patch| patch_sort_key(patch))
        .map(|patch| patch.to_string())
}

pub fn previous_stored_patch(patches: &[String], current: &str) -> Option<String> {
    let current_key = patch_sort_key(current);
    patches
        .iter()
        .filter(|patch| patch_sort_key(patch) < current_key)
        .max_by_key(|patch| patch_sort_key(patch))
        .cloned()
}

pub fn resolve_current_patch(
    override_patch: Option<&str>,
    player_patches: &[String],
    stored_patches: &[String],
) -> Option<String> {
    if let Some(forced) = override_patch.and_then(parse_patch).or_else(|| {
        override_patch
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_string())
    }) {
        return Some(forced);
    }
    newest_patch(player_patches.iter().map(String::as_str))
        .or_else(|| newest_patch(stored_patches.iter().map(String::as_str)))
}

pub fn select_relevant_patches(
    sample_patches: &[String],
    current: Option<&str>,
    previous: Option<&str>,
    min_sample: usize,
) -> PatchWindow {
    let Some(current) = current.filter(|value| !value.is_empty()) else {
        let mut used: Vec<String> = sample_patches.to_vec();
        used.sort_by_key(|patch| patch_sort_key(patch));
        used.dedup();
        return PatchWindow {
            current: None,
            previous: previous.map(str::to_string),
            used,
            widened: true,
            stale: false,
        };
    };

    let current_count = sample_patches
        .iter()
        .filter(|patch| patch.as_str() == current)
        .count();
    if current_count >= min_sample || (current_count > 0 && previous.is_none()) {
        return PatchWindow {
            current: Some(current.to_string()),
            previous: previous.map(str::to_string),
            used: vec![current.to_string()],
            widened: false,
            stale: false,
        };
    }

    if let Some(previous) = previous.filter(|value| !value.is_empty()) {
        let recent_count = sample_patches
            .iter()
            .filter(|patch| patch.as_str() == current || patch.as_str() == previous)
            .count();
        if recent_count >= min_sample || recent_count > 0 {
            let mut used = Vec::new();
            if current_count > 0 {
                used.push(current.to_string());
            }
            if sample_patches
                .iter()
                .any(|patch| patch.as_str() == previous)
            {
                used.push(previous.to_string());
            }
            return PatchWindow {
                current: Some(current.to_string()),
                previous: Some(previous.to_string()),
                used,
                widened: current_count < min_sample,
                stale: current_count == 0,
            };
        }
    }

    let mut used: Vec<String> = sample_patches
        .iter()
        .filter(|patch| !patch.is_empty())
        .cloned()
        .collect();
    used.sort_by_key(|patch| patch_sort_key(patch));
    used.dedup();
    PatchWindow {
        current: Some(current.to_string()),
        previous: previous.map(str::to_string),
        used,
        widened: true,
        stale: true,
    }
}

pub fn patch_is_relevant(patch: &str, window: &PatchWindow) -> bool {
    if window.used.is_empty() {
        return true;
    }
    window.used.iter().any(|allowed| allowed == patch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_riot_game_version() {
        assert_eq!(parse_patch("15.24.123.4567").as_deref(), Some("15.24"));
        assert_eq!(parse_patch("15.1.1").as_deref(), Some("15.1"));
        assert_eq!(parse_patch("15.24").as_deref(), Some("15.24"));
        assert_eq!(parse_patch(""), None);
        assert_eq!(parse_patch("latest"), None);
    }

    #[test]
    fn prefers_current_patch_when_sample_is_large_enough() {
        let patches = vec!["15.24".into(); 8];
        let window = select_relevant_patches(&patches, Some("15.24"), Some("15.23"), 8);
        assert_eq!(window.used, vec!["15.24"]);
        assert!(!window.widened);
        assert!(!window.stale);
    }

    #[test]
    fn widens_to_previous_patch_when_current_sample_is_thin() {
        let mut patches = vec!["15.24".into(); 3];
        patches.extend(vec!["15.23".into(); 6]);
        let window = select_relevant_patches(&patches, Some("15.24"), Some("15.23"), 8);
        assert_eq!(window.used, vec!["15.24", "15.23"]);
        assert!(window.widened);
        assert!(!window.stale);
    }

    #[test]
    fn marks_stale_when_only_older_patches_exist() {
        let patches = vec!["15.20".into(); 4];
        let window = select_relevant_patches(&patches, Some("15.24"), Some("15.23"), 8);
        assert_eq!(window.used, vec!["15.20"]);
        assert!(window.stale);
        assert!(window.widened);
    }

    #[test]
    fn previous_patch_comes_from_stored_history() {
        let patches = vec!["15.22".into(), "15.24".into(), "15.23".into()];
        assert_eq!(
            previous_stored_patch(&patches, "15.24").as_deref(),
            Some("15.23")
        );
        assert_eq!(
            newest_patch(["15.9", "15.10", "14.24"]).as_deref(),
            Some("15.10")
        );
    }
}
