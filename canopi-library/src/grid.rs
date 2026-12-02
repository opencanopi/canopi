//! Raster grid geometry and join-compatibility checks leaf (ADR 0023; `canopi-f47t.52.15`).
//!
//! Grid compatibility checks live here as a pure leaf, never inside the importer.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Affine geotransform: `[origin_x, pixel_w, rot_x, origin_y, rot_y, pixel_h]`.
pub type GeoTransform = [f64; 6];

/// A georeferenced raster grid's dimensions and affine geotransform.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RasterGrid {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Six-element GDAL-style affine geotransform.
    pub geotransform: GeoTransform,
}

/// Why two raster grids are not join-compatible.
#[derive(Debug, Clone, PartialEq)]
pub enum GridCheckError {
    /// Pixel sizes differ beyond tolerance.
    PixelSizeDiffers {
        /// Expected pixel width and height.
        expected: (f64, f64),
        /// Candidate pixel width and height.
        actual: (f64, f64),
    },
    /// Rotation terms (`geotransform[2]` or `geotransform[4]`) differ.
    RotationDiffers,
    /// Candidate origin does not fall on an integer pixel offset of the layer grid.
    MisalignedOrigin,
}

impl fmt::Display for GridCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PixelSizeDiffers {
                expected: (aw, ah),
                actual: (bw, bh),
            } => write!(f, "pixel size differs: layer {aw}x{ah} vs source {bw}x{bh}"),
            Self::RotationDiffers => write!(f, "raster rotation differs from the layer grid"),
            Self::MisalignedOrigin => write!(f, "source grid is not aligned to the layer grid"),
        }
    }
}

impl std::error::Error for GridCheckError {}

impl RasterGrid {
    /// Returns `(pixel_width, abs(pixel_height))`.
    #[must_use]
    pub fn pixel_size(&self) -> (f64, f64) {
        (self.geotransform[1], self.geotransform[5].abs())
    }

    /// Returns `[min_x, min_y, max_x, max_y]` in the grid's CRS.
    #[must_use]
    pub fn bounds(&self) -> [f64; 4] {
        let gt = self.geotransform;
        let min_x = gt[0];
        let max_y = gt[3];
        let max_x = gt[0] + gt[1] * f64::from(self.width);
        let min_y = gt[3] + gt[5] * f64::from(self.height);
        [min_x, min_y, max_x, max_y]
    }

    /// Two grids are join-compatible when they share pixel size, rotation, and
    /// integer pixel alignment on the same CRS; extents may differ.
    pub fn check_compatible(&self, other: &Self) -> Result<(), GridCheckError> {
        let (aw, ah) = self.pixel_size();
        let (bw, bh) = other.pixel_size();
        if (aw - bw).abs() > 1e-9 || (ah - bh).abs() > 1e-9 {
            return Err(GridCheckError::PixelSizeDiffers {
                expected: (aw, ah),
                actual: (bw, bh),
            });
        }
        if self.geotransform[2] != other.geotransform[2]
            || self.geotransform[4] != other.geotransform[4]
        {
            return Err(GridCheckError::RotationDiffers);
        }
        let dx = other.geotransform[0] - self.geotransform[0];
        let dy = other.geotransform[3] - self.geotransform[3];
        let snap_x = dx / aw;
        let snap_y = dy / (-ah);
        if (snap_x - snap_x.round()).abs() > 1e-6 || (snap_y - snap_y.round()).abs() > 1e-6 {
            return Err(GridCheckError::MisalignedOrigin);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(ox: f64, oy: f64, px: f64, py: f64) -> RasterGrid {
        RasterGrid {
            width: 10,
            height: 10,
            geotransform: [ox, px, 0.0, oy, 0.0, -py],
        }
    }

    #[test]
    fn compatible_accepts_aligned_offset_and_rejects_mismatches() {
        let base = grid(100.0, 200.0, 1.0, 1.0);
        assert_eq!(base.check_compatible(&grid(110.0, 190.0, 1.0, 1.0)), Ok(()));
        assert!(matches!(
            base.check_compatible(&grid(100.0, 200.0, 2.0, 2.0)),
            Err(GridCheckError::PixelSizeDiffers { .. })
        ));
        let mut rotated = grid(100.0, 200.0, 1.0, 1.0);
        rotated.geotransform[2] = 0.1;
        assert_eq!(
            base.check_compatible(&rotated),
            Err(GridCheckError::RotationDiffers)
        );
        assert_eq!(
            base.check_compatible(&grid(100.5, 200.0, 1.0, 1.0)),
            Err(GridCheckError::MisalignedOrigin)
        );
    }
}
