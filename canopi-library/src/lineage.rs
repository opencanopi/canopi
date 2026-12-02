//! Item lineage leaf (ADR 0023, contracts §7; `2.1-M4`, `2.1-M488`).
//!
//! `lineage` replaces 2.0's `LibraryItemRole` and `provenance` split:
//! `Source`, `Analysis`, or `External`. Out-of-date and Refresh exist only for
//! `Analysis`.

use canopi_types::library::Lineage;
use serde::{Deserialize, Serialize};

use crate::error::LibraryFailure;

/// Parses a stored `library_items.lineage_tag` literal into [`Lineage`].
pub fn parse_lineage(literal: &str) -> Result<Lineage, LibraryFailure> {
    for lineage in Lineage::ALL {
        if lineage.literal() == literal {
            return Ok(lineage);
        }
    }
    Err(LibraryFailure::UnknownLineage {
        literal: literal.to_string(),
    })
}

/// Metadata recorded for an [`ItemLineage::External`] item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalLineage {
    /// Name of the external tool that produced the item.
    pub tool: String,
    /// Optional production date string.
    pub date: Option<String>,
    /// Optional user notes.
    pub notes: Option<String>,
    /// Optional reference links.
    pub links: Vec<String>,
}

/// Domain lineage for a decoded library item (contracts §7 Lineage).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemLineage {
    /// Imported by the user from a file.
    Source,
    /// Produced by a registered analysis; carries its definition id.
    Analysis {
        /// The analysis definition id in `library_analysis_definitions`.
        definition_id: String,
    },
    /// Produced by an external tool.
    External(ExternalLineage),
}

impl ItemLineage {
    /// Returns the stored [`Lineage`] tag for this domain lineage.
    #[must_use]
    pub const fn tag(&self) -> Lineage {
        match self {
            Self::Source => Lineage::Source,
            Self::Analysis { .. } => Lineage::Analysis,
            Self::External(_) => Lineage::External,
        }
    }

    /// Whether this lineage can become out of date and be refreshed.
    #[must_use]
    pub const fn can_refresh(&self) -> bool {
        matches!(self, Self::Analysis { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lineage_round_trips_all_variants_and_refuses_unknown() {
        for lineage in Lineage::ALL {
            assert_eq!(parse_lineage(lineage.literal()), Ok(lineage));
        }
        assert_eq!(
            parse_lineage("derived"),
            Err(LibraryFailure::UnknownLineage {
                literal: "derived".to_string()
            })
        );
    }

    #[test]
    fn only_analysis_lineage_can_refresh() {
        assert!(!ItemLineage::Source.can_refresh());
        assert!(
            ItemLineage::Analysis {
                definition_id: "adef-1".to_string()
            }
            .can_refresh()
        );
        assert!(
            !ItemLineage::External(ExternalLineage {
                tool: "QGIS".to_string(),
                date: None,
                notes: None,
                links: Vec::new(),
            })
            .can_refresh()
        );
    }
}
