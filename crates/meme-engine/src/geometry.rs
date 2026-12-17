//! Where the base image and the layers sit on the canvas.
//!
//! The canvas is the base image plus padding. Padding is measured in base
//! image heights, so the canvas shape is independent of resolution: the
//! preview and the export use the same [`Geometry::aspect`], and text lays
//! out identically in both.

use crate::{Pad, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// Base image size in px (the template's master size).
    pub base: [u32; 2],
    pub pad: Pad,
}

impl Geometry {
    pub fn new(base: [u32; 2], pad: Pad) -> Self {
        Self { base, pad }
    }

    fn base_aspect(&self) -> f32 {
        self.base[0] as f32 / self.base[1].max(1) as f32
    }

    /// Canvas width and height in base-image heights.
    pub fn units(&self) -> (f32, f32) {
        let p = self.pad;
        (
            self.base_aspect() + p.left + p.right,
            1.0 + p.top + p.bottom,
        )
    }

    /// Canvas width / height: the aspect every layer is laid out with.
    pub fn aspect(&self) -> f32 {
        let (w, h) = self.units();
        w / h
    }

    /// The base image's rectangle, normalized to the canvas.
    pub fn base_rect(&self) -> Rect {
        let (w, h) = self.units();
        [
            self.pad.left / w,
            self.pad.top / h,
            self.base_aspect() / w,
            1.0 / h,
        ]
    }

    /// Export size in px: the base at full size plus the padding.
    pub fn export_px(&self) -> ([u32; 2], [u32; 2]) {
        let bh = self.base[1] as f32;
        let px = |v: f32| (v * bh).round() as u32;
        let (l, t) = (px(self.pad.left), px(self.pad.top));
        (
            [
                self.base[0] + l + px(self.pad.right),
                self.base[1] + t + px(self.pad.bottom),
            ],
            [l, t],
        )
    }

    /// Maps a rect normalized to this canvas onto the canvas of `other`
    /// (same base, different padding), keeping its place on the base image.
    pub fn remap(&self, rect: Rect, other: &Geometry) -> Rect {
        let (w0, h0) = self.units();
        let (w1, h1) = other.units();
        let x = rect[0] * w0 - self.pad.left + other.pad.left;
        let y = rect[1] * h0 - self.pad.top + other.pad.top;
        [x / w1, y / h1, rect[2] * w0 / w1, rect[3] * h0 / h1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_round_trip() {
        let plain = Geometry::new([800, 600], Pad::default());
        let banded = Geometry::new(
            [800, 600],
            Pad {
                top: 0.3,
                ..Pad::default()
            },
        );
        assert_eq!(plain.base_rect(), [0.0, 0.0, 1.0, 1.0]);
        let r = [0.1, 0.2, 0.5, 0.3];
        let moved = plain.remap(r, &banded);
        let back = banded.remap(moved, &plain);
        for (a, b) in r.iter().zip(back) {
            assert!((a - b).abs() < 1e-6);
        }
        // The box keeps its place on the base image.
        let base = banded.base_rect();
        assert!((moved[1] - (base[1] + r[1] * base[3])).abs() < 1e-6);
        assert_eq!(banded.export_px(), ([800, 780], [0, 180]));
    }
}
