use super::{LibraryItemKind, LibraryJobOutcome, LibraryJobState, Lineage, RasterQuantity};

#[test]
fn quantity_keys_round_trip_and_only_sources_are_importable() {
    for quantity in RasterQuantity::ALL {
        assert_eq!(RasterQuantity::from_key(quantity.key()), Some(quantity));
    }
    assert_eq!(RasterQuantity::from_key("elevation"), None);
    assert!(RasterQuantity::GroundElevation.is_importable());
    assert!(!RasterQuantity::Slope.is_importable());
    assert!(!RasterQuantity::Aspect.is_importable());
    assert!(!RasterQuantity::FrostPockets.is_importable());
}

/// Each stored enum's `ALL` lists every variant once, and serde writes exactly its stored literal, so the
/// wire, the TypeScript union and the catalogue CHECK spell a value one way (contracts §7 Stored enums).
fn assert_stored_enum<T>(all: &[T], literal: fn(T) -> &'static str)
where
    T: Copy + std::fmt::Debug + PartialEq + serde::Serialize + serde::de::DeserializeOwned,
{
    let mut seen = std::collections::BTreeSet::new();
    for &value in all {
        assert!(seen.insert(literal(value)), "{value:?} repeats a literal");
        let wire = serde_json::to_value(value).unwrap_or_default();
        assert_eq!(wire, serde_json::json!(literal(value)), "{value:?}");
        let back: Option<T> = serde_json::from_value(wire).ok();
        assert_eq!(back, Some(value));
    }
}

#[test]
fn r2_canopi_f47t_52_271_catalogue_26_stored_enums_serialise_as_their_literals() {
    assert_stored_enum(&LibraryItemKind::ALL, LibraryItemKind::literal);
    assert_stored_enum(&Lineage::ALL, Lineage::literal);
    assert_stored_enum(&LibraryJobState::ALL, LibraryJobState::literal);
    assert_stored_enum(&LibraryJobOutcome::ALL, LibraryJobOutcome::literal);
}
