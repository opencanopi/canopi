//! Derived vector feature kinds for the Data library and analysis registry.

use serde::{Deserialize, Serialize};
use specta::Type;

/// What a derived vector library item represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
pub enum VectorFeature {
    /// Elevation contour lines (`elevation_m`).
    Contours,
    /// Stream network lines with Strahler order (`order`).
    Streams,
    /// Drainage catchment polygons (`outlet`, `area_m2`).
    Catchments,
}

impl VectorFeature {
    /// Every vector feature kind, in declaration order.
    pub const ALL: [Self; 3] = [Self::Contours, Self::Streams, Self::Catchments];

    /// The stable catalogue and registry key.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Contours => "contours",
            Self::Streams => "streams",
            Self::Catchments => "catchments",
        }
    }

    /// Look up a vector feature kind by its stable registry key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|feature| feature.key() == key)
    }

    /// The contract spelling, as TypeScript sees it.
    pub const fn variant_name(self) -> &'static str {
        match self {
            Self::Contours => "Contours",
            Self::Streams => "Streams",
            Self::Catchments => "Catchments",
        }
    }
}
