//! Item kind parsing leaf (ADR 0023, contracts §7; `2.1-Q10`, `2.1-Q79`, `2.1-Q100`).
//!
//! `canopi-types::library::LibraryItemKind` is the closed enum with its stored
//! literals (`literal()`, `ALL`). This leaf owns `parse_kind`, the only parse
//! of the stored literal in the library.

use canopi_types::library::LibraryItemKind;

use crate::error::LibraryFailure;

/// Parses a stored `library_items.kind` literal into [`LibraryItemKind`].
///
/// Unknown literals are refused with [`LibraryFailure::UnknownKind`]; they are
/// never defaulted to `Raster`.
pub fn parse_kind(literal: &str) -> Result<LibraryItemKind, LibraryFailure> {
    for kind in LibraryItemKind::ALL {
        if kind.literal() == literal {
            return Ok(kind);
        }
    }
    Err(LibraryFailure::UnknownKind {
        literal: literal.to_string(),
    })
}

/// Capabilities of an item kind for display and profiling (`2.1-Q79`, `2.1-Q100`).
///
/// Exhaustive match on [`LibraryItemKind`] with no wildcard arm so adding a
/// future `PointCloud` variant produces a compiler checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KindCapabilities {
    /// Whether the item can be drawn on the map.
    pub drawable: bool,
    /// Whether the item supports elevation/value profiling along a line.
    pub profilable: bool,
}

/// Returns the capabilities for a [`LibraryItemKind`].
#[must_use]
pub const fn capabilities(kind: LibraryItemKind) -> KindCapabilities {
    match kind {
        LibraryItemKind::Raster => KindCapabilities {
            drawable: true,
            profilable: true,
        },
        LibraryItemKind::Vector => KindCapabilities {
            drawable: true,
            profilable: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_kind_round_trips_all_variants_and_refuses_unknown() {
        for kind in LibraryItemKind::ALL {
            assert_eq!(parse_kind(kind.literal()), Ok(kind));
        }
        assert_eq!(
            parse_kind("point_cloud"),
            Err(LibraryFailure::UnknownKind {
                literal: "point_cloud".to_string()
            })
        );
        assert_eq!(
            parse_kind(""),
            Err(LibraryFailure::UnknownKind {
                literal: String::new()
            })
        );
    }

    #[test]
    fn capabilities_match_raster_and_vector() {
        assert_eq!(
            capabilities(LibraryItemKind::Raster),
            KindCapabilities {
                drawable: true,
                profilable: true,
            }
        );
        assert_eq!(
            capabilities(LibraryItemKind::Vector),
            KindCapabilities {
                drawable: true,
                profilable: false,
            }
        );
    }
}
