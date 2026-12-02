//! Item name normalization leaf (contracts §7 Names and coverage).
//!
//! Produces the canonical `library_items.name_key` used under the `UNIQUE` index:
//! trimmed, collapsed whitespace, and language-free lowercase folded.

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
}
