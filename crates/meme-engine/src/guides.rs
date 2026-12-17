//! Canvas-relative editing guides and magnetic alignment for moving captions.

use crate::{MemeDoc, Rect};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Vertical,
    Horizontal,
}

impl Axis {
    pub fn index(self) -> usize {
        match self {
            Self::Vertical => 0,
            Self::Horizontal => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub axis: Axis,
    /// Fraction of canvas width from the left, or height from the top.
    pub position: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuideSettings {
    pub grid: bool,
    pub divisions: u8,
    pub rulers: bool,
    pub custom: bool,
    pub snapping: bool,
    pub snap_image: bool,
    pub snap_boxes: bool,
    pub snap_custom: bool,
    pub snap_grid: bool,
}

impl Default for GuideSettings {
    fn default() -> Self {
        Self {
            grid: false,
            divisions: 10,
            rulers: false,
            custom: true,
            snapping: true,
            snap_image: true,
            snap_boxes: true,
            snap_custom: true,
            snap_grid: false,
        }
    }
}

/// Edges and centers of the visible (axis-aligned) bounds, even after rotation.
fn anchors(rect: Rect, rotation: f32, pixels: [f32; 2]) -> [[f32; 3]; 2] {
    let (sin, cos) = rotation.to_radians().sin_cos();
    std::array::from_fn(|i| {
        let j = 1 - i;
        let center = rect[i] + rect[i + 2] / 2.0;
        let half =
            (rect[i + 2] * cos.abs() + rect[j + 2] * sin.abs() * pixels[j] / pixels[i]) / 2.0;
        [center, center - half, center + half]
    })
}

impl GuideSettings {
    /// Snap the proposed position, not the last snapped position: dragging out
    /// of the six-pixel capture radius always releases the box.
    pub fn snap(
        &self,
        doc: &MemeDoc,
        id: u32,
        rect: &mut Rect,
        image: Rect,
        pixels: [f32; 2],
    ) -> [Option<Guide>; 2] {
        let mut matches = [None; 2];
        let Some(layer) = doc.text_layer(id) else {
            return matches;
        };
        if !self.snapping || pixels.iter().any(|&v| v <= 0.0) {
            return matches;
        }
        let moving = anchors(*rect, layer.rotation_deg, pixels);
        let mut shifts = [0.0; 2];
        let mut consider = |axis: Axis, position: f32| {
            let i = axis.index();
            if !(0.0..=1.0).contains(&position) {
                return;
            }
            for point in moving[i] {
                let delta = position - point;
                let start = rect[i] + delta;
                if delta.abs() * pixels[i] <= 6.0
                    && start >= -1e-6
                    && start + rect[i + 2] <= 1.0 + 1e-6
                    && (matches[i].is_none() || delta.abs() < f32::abs(shifts[i]))
                {
                    matches[i] = Some(Guide { axis, position });
                    shifts[i] = delta;
                }
            }
        };
        let axes = [Axis::Vertical, Axis::Horizontal];
        if self.snap_image {
            for axis in axes {
                let i = axis.index();
                consider(axis, image[i] + image[i + 2] / 2.0);
            }
        }
        if self.snap_custom {
            for guide in &doc.guides {
                consider(guide.axis, guide.position);
            }
        }
        if self.snap_boxes {
            for other in doc.text_layers().filter(|l| l.id != id) {
                let targets = anchors(other.rect, other.rotation_deg, pixels);
                for axis in axes {
                    for point in targets[axis.index()] {
                        consider(axis, point);
                    }
                }
            }
        }
        if self.snap_grid && self.divisions > 0 {
            for axis in axes {
                for n in 0..=self.divisions {
                    consider(axis, n as f32 / self.divisions as f32);
                }
            }
        }
        for i in 0..2 {
            rect[i] = (rect[i] + shifts[i]).clamp(0.0, (1.0 - rect[i + 2]).max(0.0));
        }
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Geometry, edit};

    #[test]
    fn centerlines_and_guides_follow_the_image_inside_padding() {
        let mut doc = edit::blank("");
        let base = [800, 600];
        doc.guides.push(Guide {
            axis: Axis::Horizontal,
            position: 0.25,
        });
        edit::add_caption_bar(&mut doc, base);
        let image = Geometry::new(base, doc.canvas.pad).base_rect();
        let y = image[1] + image[3] / 2.0;
        let mut rect = [0.41, y - 0.09, 0.2, 0.2];
        let hits = GuideSettings::default().snap(&doc, 0, &mut rect, image, [400.0, 390.0]);
        assert_eq!(hits[1].unwrap().position, y);
        assert!((rect[1] + 0.1 - y).abs() < 1e-6 && y > 0.6);
        assert!((doc.guides[0].position - (image[1] + 0.25 * image[3])).abs() < 1e-6);
        edit::remove_caption_bar(&mut doc, base);
        assert!((doc.guides[0].position - 0.25).abs() < 1e-6);
    }

    #[test]
    fn nearest_target_per_axis_uses_screen_distance_and_rotated_edges() {
        let mut doc = edit::blank("");
        let id = edit::add_text(&mut doc, "classic");
        edit::set_rect(&mut doc, id, [0.5, 0.35, 0.2, 0.2], 90.0);
        doc.guides.push(Guide {
            axis: Axis::Vertical,
            position: 0.56,
        });
        let image = [0.0, 0.0, 1.0, 1.0];
        let pixels = [800.0, 400.0];
        let mut rect = [0.354, 0.316, 0.2, 0.2];
        let hits = GuideSettings::default().snap(&doc, 0, &mut rect, image, pixels);
        // The rotated neighbor's left edge is at .55, closer than the guide.
        assert!((hits[0].unwrap().position - 0.55).abs() < 1e-6);
        assert!(hits[1].is_none());
        let grid = GuideSettings {
            snap_grid: true,
            snap_boxes: false,
            ..Default::default()
        };
        rect = [0.356, 0.312, 0.2, 0.2];
        grid.snap(&doc, 0, &mut rect, image, pixels);
        assert!((rect[0] - 0.36).abs() < 1e-6 && (rect[1] - 0.3).abs() < 1e-6);
    }
}
