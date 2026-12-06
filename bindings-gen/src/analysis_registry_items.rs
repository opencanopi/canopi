//! Item-type schema helpers for `bindings-gen/src/analysis_registry.rs`.

use canopi_types::library::{RasterQuantity, VectorFeature};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum ItemTypeSchema {
    Raster { quantity: String },
    Vector { feature: String },
}

pub(super) fn is_importable_item(id: &str, item: &ItemTypeSchema) -> Result<bool, String> {
    match item {
        ItemTypeSchema::Raster { quantity } => RasterQuantity::from_key(quantity)
            .map(|q| q.is_importable())
            .ok_or_else(|| format!("{id}: unknown quantity '{quantity}'")),
        ItemTypeSchema::Vector { feature } => VectorFeature::from_key(feature)
            .map(|_| false)
            .ok_or_else(|| format!("{id}: unknown vector feature '{feature}'")),
    }
}

pub(super) fn validate_item(id: &str, item: &ItemTypeSchema) -> Result<(), String> {
    is_importable_item(id, item).map(|_| ())
}

pub(super) fn rust_item(id: &str, item: &ItemTypeSchema) -> Result<String, String> {
    match item {
        ItemTypeSchema::Raster { quantity } => {
            let q = RasterQuantity::from_key(quantity)
                .ok_or_else(|| format!("{id}: unknown quantity '{quantity}'"))?;
            Ok(format!(
                "LibraryItemType::Raster {{ quantity: RasterQuantity::{} }}",
                q.variant_name()
            ))
        }
        ItemTypeSchema::Vector { feature } => {
            let f = VectorFeature::from_key(feature)
                .ok_or_else(|| format!("{id}: unknown vector feature '{feature}'"))?;
            Ok(format!(
                "LibraryItemType::Vector {{ feature: VectorFeature::{} }}",
                f.variant_name()
            ))
        }
    }
}

pub(super) fn ts_item(id: &str, item: &ItemTypeSchema) -> Result<String, String> {
    match item {
        ItemTypeSchema::Raster { quantity } => {
            let q = RasterQuantity::from_key(quantity)
                .ok_or_else(|| format!("{id}: unknown quantity '{quantity}'"))?;
            Ok(format!(
                "{{ kind: 'Raster', quantity: {:?} }}",
                q.variant_name()
            ))
        }
        ItemTypeSchema::Vector { feature } => {
            let f = VectorFeature::from_key(feature)
                .ok_or_else(|| format!("{id}: unknown vector feature '{feature}'"))?;
            Ok(format!(
                "{{ kind: 'Vector', feature: {:?} }}",
                f.variant_name()
            ))
        }
    }
}
