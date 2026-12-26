//! Masks: how much of one is where, and the light and colour of the photo with it.
//!
//! Every kind of mask is drawn into a small picture of its own once, so what looks pixels up needs to know only that. Its
//! cells are too large to be seen since no mask has an edge harder than one of them; the hard edges are those of the
//! photo, which a brightness range follows.
#![expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "places in a picture and parts of 1"
)]

use std::sync::Arc;

use elea_protocol::{Adjustments, BrightnessRange, BrushStroke, Mask, MaskCircle, MaskGradient};

use crate::brightness::{BrightnessMap, Range, SIDE};
use crate::cube::Cube;
use crate::develop::{Develop, UnknownLook};
use crate::grid::{cells_of, row_of, sides};
use crate::lut::Lut;
use crate::space::Space;

/// The least way over which a mask fades, in parts of the longer side: one cell.
const SHARPEST: f64 = 1.0 / SIDE as f64;

/// How much of a mask is where, without its brightness range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coverage {
    size: (usize, usize),
    cells: Vec<u8>,
}

/// A mask of a photo, made ready to be drawn.
#[derive(Debug, Clone)]
pub struct MaskLayer {
    pub(crate) adjustments: Adjustments,
    pub(crate) lut: Arc<Lut>,
    pub(crate) coverage: Arc<Coverage>,
    pub(crate) range: Option<Range>,
}

impl MaskLayer {
    /// One of a photo with the light and colour `photo`, of parts that were made before. `lut` is the table of
    /// [`MaskAdjustments::on`](elea_protocol::MaskAdjustments::on) that, and `coverage` that of the mask.
    #[must_use]
    pub fn new(mask: &Mask, photo: &Adjustments, lut: Arc<Lut>, coverage: Arc<Coverage>) -> Self {
        Self { adjustments: mask.adjustments.on(photo), lut, coverage, range: mask.brightness.map(Range::from) }
    }

    /// The table of the photo where all of the mask is.
    #[must_use]
    pub fn lut(&self) -> &Lut {
        &self.lut
    }

    /// Those of `masks` that change something, on a photo of `full` pixels with the light and colour `photo`, their tables
    /// with `steps` samples along each side. `imported` is the table of the look of `photo`.
    pub fn all(
        masks: &[Mask],
        photo: &Adjustments,
        imported: Option<&Arc<Cube>>,
        space: Space,
        steps: usize,
        full: (u32, u32),
    ) -> Result<Vec<Self>, UnknownLook> {
        let layer = |mask: &Mask| {
            let lut = Lut::new(&Develop::new(&mask.adjustments.on(photo), imported.cloned())?, space, steps);
            Ok(Self::new(mask, photo, Arc::new(lut), Arc::new(Coverage::new(mask, full))))
        };
        masks.iter().filter(|mask| !mask.adjustments.is_neutral()).map(layer).collect()
    }
}

impl Coverage {
    /// For a photo of `full` pixels across and down as its file is displayed.
    #[must_use]
    pub fn new(mask: &Mask, full: (u32, u32)) -> Self {
        let size = cells_of(sides(full), SIDE);
        let cell = cell_of(size, full);
        let place =
            |index: usize| [((index % size.0) as f64 + 0.5) * cell[0], ((index / size.0) as f64 + 0.5) * cell[1]];
        let count = size.0 * size.1;
        let mut parts: Vec<f64> = match (&mask.gradient, &mask.circle) {
            (Some(gradient), _) => (0..count).map(place).map(along(gradient)).collect(),
            (_, Some(circle)) => (0..count).map(place).map(inside(circle)).collect(),
            (None, None) => vec![0.0; count],
        };
        for stroke in &mask.strokes {
            paint(&mut parts, size, cell, stroke);
        }
        Self { size, cells: stored(parts, mask.inverted) }
    }

    /// With one more stroke of its mask, which is inverted or not, on the same photo: for showing a stroke while it is
    /// drawn. Rounded once more, so not for what comes of it.
    #[must_use]
    pub fn with_stroke(&self, stroke: &BrushStroke, inverted: bool, full: (u32, u32)) -> Self {
        let part = |cell: &u8| f64::from(if inverted { u8::MAX - cell } else { *cell }) / 255.0;
        let mut parts: Vec<f64> = self.cells.iter().map(part).collect();
        paint(&mut parts, self.size, cell_of(self.size, full), stroke);
        Self { size: self.size, cells: stored(parts, inverted) }
    }

    /// With what a range leaves of each cell, to show where the mask is; `map` is that of the same photo.
    #[must_use]
    pub fn within(&self, range: BrightnessRange, map: &BrightnessMap) -> Self {
        let range = Range::from(range);
        let left = |(cell, brightness): (&u8, &u8)| {
            (f32::from(*cell) * range.leaves(f32::from(*brightness) / 255.0) + 0.5) as u8
        };
        Self { size: self.size, cells: self.cells.iter().zip(map.brightness()).map(left).collect() }
    }

    /// How many cells there are across and down.
    #[must_use]
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    /// The cells row by row, 0 to 255, for drawing on a graphics card.
    #[must_use]
    pub fn cells(&self) -> &[u8] {
        &self.cells
    }

    pub(crate) fn row(&self, row: usize, rows: usize) -> Vec<f32> {
        let cells: &[[u8; 1]] = self.cells.as_chunks().0;
        row_of(cells, self.size, row, rows).into_iter().map(|[part]| part / 255.0).collect()
    }
}

/// How large each of so many cells of a photo is, in parts of its longer side.
fn cell_of(size: (usize, usize), full: (u32, u32)) -> [f64; 2] {
    let long = f64::from(full.0.max(full.1));
    [f64::from(full.0) / long / size.0 as f64, f64::from(full.1) / long / size.1 as f64]
}

fn stored(parts: Vec<f64>, inverted: bool) -> Vec<u8> {
    let whole = |part: f64| if inverted { 1.0 - part } else { part };
    parts.into_iter().map(|part| (whole(part) * 255.0 + 0.5) as u8).collect()
}

fn smooth(value: f64) -> f64 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

/// What a gradient has at each place.
fn along(&MaskGradient { from, to }: &MaskGradient) -> impl Fn([f64; 2]) -> f64 {
    let way = [to[0] - from[0], to[1] - from[1]];
    let length = way[0] * way[0] + way[1] * way[1];
    move |[x, y]| 1.0 - smooth(((x - from[0]) * way[0] + (y - from[1]) * way[1]) / length)
}

/// What a circle has at each place.
fn inside(&MaskCircle { centre, radii, angle, feather }: &MaskCircle) -> impl Fn([f64; 2]) -> f64 {
    let (sin, cos) = angle.to_radians().sin_cos();
    move |[x, y]| {
        let (x, y) = (x - centre[0], y - centre[1]);
        let (across, down) = ((x * cos + y * sin) / radii[0], (y * cos - x * sin) / radii[1]);
        // Not `hypot`, which takes several times as long, and this is asked for every cell while a finger drags it.
        let off = (across * across + down * down).sqrt();
        faded(off, feather, radii[0].min(radii[1]))
    }
}

/// What a round thing of this radius has at a place, `off` radii from its middle, that fades on `soft` percent of them.
fn faded(off: f64, soft: f64, radius: f64) -> f64 {
    let width = (soft / 100.0).max(SHARPEST / radius).min(1.0);
    1.0 - smooth((off - 1.0 + width) / width)
}

/// For so many pairs of a cell and a stretch of a stroke it is not worth dividing a block any further.
const FEW_PAIRS: usize = 4096;

/// From one point of a stroke to the next.
#[derive(Clone, Copy)]
struct Stretch {
    from: [f64; 2],
    way: [f64; 2],
    /// The square of its length.
    length: f64,
}

impl Stretch {
    fn new([ax, ay]: [f64; 2], [bx, by]: [f64; 2]) -> Self {
        let way = [bx - ax, by - ay];
        Self { from: [ax, ay], way, length: way[0] * way[0] + way[1] * way[1] }
    }

    /// The square of how far a place is from it.
    fn off(&self, [x, y]: [f64; 2]) -> f64 {
        let (x, y) = (x - self.from[0], y - self.from[1]);
        let along = x * self.way[0] + y * self.way[1];
        let part = if self.length > 0.0 { (along / self.length).clamp(0.0, 1.0) } else { 0.0 };
        let (x, y) = (x - part * self.way[0], y - part * self.way[1]);
        x * x + y * y
    }
}

/// Lays a stroke over what is there. `cell` is the size of a cell.
fn paint(parts: &mut [f64], size: (usize, usize), cell: [f64; 2], stroke: &BrushStroke) {
    let points = &stroke.points;
    let first = points.first().map(|first| Stretch::new(*first, *first));
    let stretches: Vec<_> =
        first.into_iter().chain(points.windows(2).map(|pair| Stretch::new(pair[0], pair[1]))).collect();
    Brush { parts, size, cell, stroke }.block([0, 0], SIDE.next_power_of_two(), &stretches);
}

struct Brush<'a> {
    parts: &'a mut [f64],
    size: (usize, usize),
    cell: [f64; 2],
    stroke: &'a BrushStroke,
}

impl Brush<'_> {
    /// Paints a square of cells. It is divided into ever smaller ones, each of which looks only at the stretches that
    /// can be the nearest one of any of its cells: all cells looking at all of a long stroke would take seconds.
    fn block(&mut self, [left, top]: [usize; 2], side: usize, near: &[Stretch]) {
        let (width, height) = self.size;
        let (right, bottom) = ((left + side).min(width), (top + side).min(height));
        if left >= right || top >= bottom {
            return;
        }
        let [across, down] = self.cell;
        let middle = [(left + right) as f64 / 2.0 * across, (top + bottom) as f64 / 2.0 * down];
        let reach = ((right - left) as f64 * across).hypot((bottom - top) as f64 * down) / 2.0;
        let far: Vec<f64> = near.iter().map(|stretch| stretch.off(middle).sqrt()).collect();
        let least = far.iter().copied().fold(f64::INFINITY, f64::min);
        let BrushStroke { radius, softness, erases, .. } = *self.stroke;
        if least > radius + reach {
            return;
        }
        // No cell is further than `reach` from the middle, so what is further there by twice that is so everywhere.
        let most = least + 2.0 * reach + 1e-9;
        let kept: Vec<_> = near.iter().zip(far).filter(|(_, far)| *far <= most).map(|(stretch, _)| *stretch).collect();
        if side > 1 && side * side * kept.len() > FEW_PAIRS {
            let half = side / 2;
            for corner in [[left, top], [left + half, top], [left, top + half], [left + half, top + half]] {
                self.block(corner, half, &kept);
            }
            return;
        }
        for row in top..bottom {
            for column in left..right {
                let place = [(column as f64 + 0.5) * across, (row as f64 + 0.5) * down];
                let nearest = kept.iter().map(|stretch| stretch.off(place)).fold(f64::INFINITY, f64::min);
                if nearest < radius * radius {
                    let brush = faded(nearest.sqrt() / radius, softness, radius);
                    let part = &mut self.parts[row * width + column];
                    *part = if erases { *part * (1.0 - brush) } else { *part + brush * (1.0 - *part) };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::brightness::BrightnessSurvey;

    /// What a mask has at a place, 0 to 1, on a photo of these pixels.
    fn at(mask: Value, full: (u32, u32), [x, y]: [f64; 2]) -> f64 {
        let mask: Mask = serde_json::from_value(mask).expect("a mask");
        assert!(mask.is_valid(), "{mask:?}");
        let coverage = Coverage::new(&mask, full);
        let (width, height) = coverage.size();
        let long = f64::from(full.0.max(full.1));
        let cell =
            |at: f64, side: u32, cells: usize| ((at * long / f64::from(side) * cells as f64) as usize).min(cells - 1);
        f64::from(coverage.cells()[cell(y, full.1, height) * width + cell(x, full.0, width)]) / 255.0
    }

    fn assert_near(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 0.02, "{actual} is not {expected}");
    }

    #[test]
    fn lengths_are_parts_of_the_longer_side_whatever_the_shape_of_the_photo() {
        for full in [(4000, 3000), (3000, 4000), (500, 500), (6000, 1000)] {
            let round = json!({ "circle": { "centre": [0.1, 0.08], "radii": [0.12, 0.12], "feather": 100 } });
            for place in [[0.16, 0.08], [0.04, 0.08], [0.1, 0.02], [0.1, 0.14]] {
                assert_near(at(round.clone(), full, place), 0.5);
            }
        }
    }

    #[test]
    fn a_gradient_fades_from_one_line_to_the_other() {
        let mask = json!({ "gradient": { "from": [0.2, 0.2], "to": [0.6, 0.2] } });
        for (x, part) in [(0.05, 1.0), (0.2, 1.0), (0.3, 0.844), (0.4, 0.5), (0.6, 0.0), (0.9, 0.0)] {
            assert_near(at(mask.clone(), (4000, 3000), [x, 0.1]), part);
            assert_near(at(mask.clone(), (4000, 3000), [x, 0.7]), part);
        }
    }

    #[test]
    fn a_circle_is_turned_clockwise() {
        let mask = json!({ "circle": { "centre": [0.5, 0.4], "radii": [0.3, 0.05], "angle": 45, "feather": 0 } });
        assert_near(at(mask.clone(), (1000, 800), [0.65, 0.55]), 1.0);
        assert_near(at(mask, (1000, 800), [0.65, 0.25]), 0.0);
    }

    #[test]
    fn strokes_add_and_erase_in_turn_and_do_not_add_up_with_themselves() {
        let stroke =
            |erases: bool, points: Value| json!({ "radius": 0.1, "softness": 100, "erases": erases, "points": points });
        let line = json!([[0.2, 0.3], [0.6, 0.3]]);
        let there_and_back = json!([[0.2, 0.3], [0.6, 0.3], [0.2, 0.3]]);
        let painted = |strokes: Value| at(json!({ "strokes": strokes }), (1000, 800), [0.4, 0.35]);
        assert_near(painted(json!([stroke(false, line.clone())])), 0.5);
        assert_near(painted(json!([stroke(false, there_and_back)])), 0.5);
        assert_near(painted(json!([stroke(false, line.clone()), stroke(false, line.clone())])), 0.75);
        assert_near(painted(json!([stroke(false, line.clone()), stroke(true, line.clone())])), 0.25);
        assert_near(painted(json!([stroke(true, line.clone()), stroke(false, line.clone())])), 0.5);
        let dot = json!({ "strokes": [stroke(false, json!([[0.4, 0.4]]))] });
        assert_near(at(dot.clone(), (1000, 800), [0.45, 0.4]), 0.5);
        assert_near(at(dot, (1000, 800), [0.55, 0.4]), 0.0);
        let inverted = json!({ "strokes": [stroke(false, line)], "inverted": true });
        assert_near(at(inverted.clone(), (1000, 800), [0.4, 0.3]), 0.0);
        assert_near(at(inverted, (1000, 800), [0.4, 0.7]), 1.0);
    }

    #[test]
    fn a_brush_changes_a_shape_and_may_lie_outside_the_photo() {
        let erased = json!({
            "gradient": { "from": [0.0, 0.1], "to": [0.0, 0.15] },
            "strokes": [
                { "radius": 0.1, "softness": 0, "erases": true, "points": [[0.5, 0.0]] },
                { "radius": 0.2, "softness": 0, "points": [[-1.0, 2.2], [2.8, -1.6], [-0.5, 0.2]] },
            ],
        });
        assert_near(at(erased.clone(), (1000, 800), [0.5, 0.05]), 0.0);
        assert_near(at(erased, (1000, 800), [0.8, 0.2]), 1.0);
    }

    #[test]
    fn a_stroke_that_is_drawn_shows_as_it_will_be() {
        let full = (1000, 800);
        for inverted in [false, true] {
            let mut mask: Mask = serde_json::from_value(json!({
                "circle": { "centre": [0.4, 0.4], "radii": [0.2, 0.2], "feather": 60 }, "inverted": inverted,
            }))
            .expect("a mask");
            let before = Coverage::new(&mask, full);
            for erases in [false, true] {
                let stroke = BrushStroke { radius: 0.1, softness: 50.0, erases, points: vec![[0.3, 0.4], [0.7, 0.5]] };
                let shown = before.with_stroke(&stroke, inverted, full);
                mask.strokes = vec![stroke];
                let drawn = Coverage::new(&mask, full);
                assert_ne!(drawn, before);
                assert_eq!(shown.size(), drawn.size());
                assert!(shown.cells().iter().zip(drawn.cells()).all(|(shown, drawn)| shown.abs_diff(*drawn) <= 1));
            }
        }
    }

    #[test]
    fn a_range_leaves_the_cells_that_are_so_bright() {
        let full = (400, 300);
        let mut survey = BrightnessSurvey::new(full, Space::Srgb);
        let pixel = |at: u32| if at % full.0 < 200 { [40, 40, 40] } else { [220, 220, 220] };
        survey.add_8(&(0..full.0 * full.1).flat_map(pixel).collect::<Vec<u8>>());
        let whole: Mask =
            serde_json::from_value(json!({ "gradient": { "from": [2, 0], "to": [3, 0] } })).expect("a mask");
        let coverage = Coverage::new(&whole, full);
        let bright = coverage.within(BrightnessRange { low: 60.0, high: 100.0 }, &survey.map());
        let row = &bright.cells()[150 * 400..151 * 400];
        assert_eq!((row[20], row[380], coverage.cells()[20]), (0, 255, 255));
    }

    /// Even the hardest edge leaves no steps between cells as large as many pixels.
    #[test]
    fn no_edge_is_harder_than_a_cell() {
        let mask = json!({ "circle": { "centre": [0.5, 0.35], "radii": [0.2, 0.2], "feather": 0 } });
        let coverage = Coverage::new(&serde_json::from_value(mask).expect("a mask"), (12_000, 8000));
        assert_eq!(coverage.size(), (1024, 682));
        assert!(coverage.cells().iter().any(|part| (30..225).contains(part)));
    }

    #[test]
    fn only_masks_that_change_something_are_drawn() {
        let shape = json!({ "gradient": { "from": [0, 0], "to": [1, 0] } });
        let masks: Vec<Mask> = [json!({}), json!({ "exposure": 1 })]
            .into_iter()
            .map(|adjustments| {
                let mut mask = shape.clone();
                mask["adjustments"] = adjustments;
                serde_json::from_value(mask).expect("a mask")
            })
            .collect();
        let photo = Adjustments { exposure: 0.5, ..Adjustments::default() };
        let layers = MaskLayer::all(&masks, &photo, None, Space::Srgb, 17, (40, 30)).expect("no look");
        assert_eq!(layers.iter().map(|layer| layer.adjustments.exposure).collect::<Vec<_>>(), [1.5]);
        assert_eq!(layers[0].coverage.size(), (40, 30));
    }

    #[test]
    fn a_long_stroke_is_as_wide_everywhere_as_its_nearest_stretch_makes_it() {
        // Back and forth across itself, with stretches of all lengths.
        let points: Vec<_> =
            (0..400_u32).map(f64::from).map(|n| [0.5 + 0.4 * (n * 1.7).sin(), 0.4 + 0.3 * n.cos()]).collect();
        for (radius, softness) in [(0.02, 50.0), (0.25, 100.0)] {
            let stroke = json!({ "radius": radius, "softness": softness, "points": points });
            let mask: Mask = serde_json::from_value(json!({ "strokes": [stroke] })).expect("a mask");
            let coverage = Coverage::new(&mask, (1000, 800));
            for (index, cell) in coverage.cells().iter().enumerate().step_by(97) {
                let place = [((index % 1000) as f64 + 0.5) / 1000.0, ((index / 1000) as f64 + 0.5) / 1000.0];
                let near = points.windows(2).map(|pair| Stretch::new(pair[0], pair[1]).off(place));
                let part = faded(near.fold(f64::INFINITY, f64::min).sqrt() / radius, softness, radius);
                assert_near(f64::from(*cell) / 255.0, part);
            }
        }
    }
}
