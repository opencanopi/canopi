//! Item name normalization and allocation leaf (contracts §7 Names and coverage; `2.1-Q98`).
//!
//! Produces the canonical `library_items.name_key` used under the `UNIQUE` index:
//! trimmed, collapsed whitespace, and language-free lowercase folded, and
//! allocates unique display names with deterministic `(2)`, `(3)`, ... suffixes.

use std::collections::HashSet;

/// Returned when a caller explicitly requests a name that already exists in the
/// library, offering the next free suggestion (contracts §7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameConflict {
    /// Suggested non-colliding display name.
    pub suggestion: String,
}

/// Normalizes a library item display name into its `UNIQUE` `name_key`.
#[must_use]
pub fn normalize_name_key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut prev_space = true;
    for ch in name.trim().chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            prev_space = false;
        }
    }
    out
}

/// Allocates a unique `(display_name, name_key)` against `existing_keys`
/// (`2.1-Q98`: one name allocator for import, rename, recovery, and derived
/// results in the calculation language).
#[must_use]
pub fn allocate_unique_name(desired: &str, existing_keys: &HashSet<String>) -> (String, String) {
    let trimmed = desired.trim();
    let base_display = if trimmed.is_empty() {
        "Untitled"
    } else {
        trimmed
    };
    let base_key = normalize_name_key(base_display);
    if !existing_keys.contains(&base_key) {
        return (base_display.to_string(), base_key);
    }
    let mut suffix: usize = 2;
    loop {
        let candidate_display = format!("{base_display} ({suffix})");
        let candidate_key = normalize_name_key(&candidate_display);
        if !existing_keys.contains(&candidate_key) {
            return (candidate_display, candidate_key);
        }
        suffix += 1;
    }
}

/// Checks whether `desired` collides with `existing_keys`; if so, returns
/// `Err(NameConflict { suggestion })` with the next free display name.
pub fn check_unique_name(
    desired: &str,
    existing_keys: &HashSet<String>,
) -> Result<(String, String), NameConflict> {
    let trimmed = desired.trim();
    let key = normalize_name_key(trimmed);
    if existing_keys.contains(&key) {
        let (suggestion, _) = allocate_unique_name(trimmed, existing_keys);
        return Err(NameConflict { suggestion });
    }
    Ok((trimmed.to_string(), key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_name_key_trims_collapses_and_lowercases() {
        assert_eq!(
            normalize_name_key("  Orchard   Terrain "),
            "orchard terrain"
        );
        assert_eq!(normalize_name_key("Hedge\tLines"), "hedge lines");
        assert_eq!(normalize_name_key("Slope"), "slope");
    }

    #[test]
    fn allocate_and_check_unique_name_suggests_next_free_suffix() {
        let mut used = HashSet::new();
        used.insert(normalize_name_key("Orchard slope"));
        used.insert(normalize_name_key("Orchard slope (2)"));

        let (display, key) = allocate_unique_name("  Orchard slope  ", &used);
        assert_eq!(display, "Orchard slope (3)");
        assert_eq!(key, "orchard slope (3)");

        assert_eq!(
            check_unique_name("ORCHARD   SLOPE", &used),
            Err(NameConflict {
                suggestion: "ORCHARD   SLOPE (3)".to_string()
            })
        );
    }
}
