//! Strokes of a brush as they are drawn: how large the brush is on the screen, and the few points of what a pointer did
//! that tell where it went.

use elea_protocol::{BRUSH_RADII, BrushStroke, MAX_STROKE_POINTS, MAX_STROKES, Mask};

use crate::masks::within_reach;

/// The radius of the smallest and the largest brush in pixels of the screen.
const RADII: [f64; 2] = [2.0, 200.0];
/// The least and the largest [`Brush::size`].
pub const BRUSH_SIZES: [f64; 2] = [1.0, 100.0];
/// How far a stroke may run beside where the pointer went, in parts of its radius, and at least in the longer side.
const LOOSE: f64 = 0.03;
const FINE: f64 = 0.0003;
/// What the points are rounded to: a tenth of a pixel of a photo of 100 megapixels.
const DIGITS: f64 = 1e5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brush {
    /// 1 to 100, each step the same part larger than the one before.
    pub size: f64,
    /// 0 to 100 percent.
    pub softness: f64,
    pub erases: bool,
}

impl Default for Brush {
    fn default() -> Self {
        Self { size: 50.0, softness: 50.0, erases: false }
    }
}

impl Brush {
    /// Its radius in parts of the longer side of a photo, which is `long` pixels of the screen where it paints.
    #[must_use]
    pub fn radius_on(&self, long: f64) -> f64 {
        let [least, most] = BRUSH_SIZES;
        let pixels = RADII[0] * (RADII[1] / RADII[0]).powf(self.size.clamp(least, most) / most);
        (pixels / long).clamp(BRUSH_RADII[0], BRUSH_RADII[1])
    }

    /// The stroke that goes where the pointer went, in no more than `most` points and with a radius from
    /// [`Self::radius_on`]; `None` without any.
    #[must_use]
    pub fn stroke_along(&self, path: &[[f64; 2]], radius: f64, most: usize) -> Option<BrushStroke> {
        if path.is_empty() || most == 0 {
            return None;
        }
        let path: Vec<_> = path.iter().copied().map(within_reach).collect();
        let mut loose = (radius * LOOSE).max(FINE);
        let mut points = simplified(&path, loose);
        while points.len() > most.max(2) {
            loose *= 1.5;
            points = simplified(&path, loose);
        }
        points.truncate(most);
        let points = points.into_iter().map(|point| point.map(|side| (side * DIGITS).round() / DIGITS)).collect();
        Some(BrushStroke { radius, softness: self.softness, erases: self.erases, points })
    }
}

/// How many points a further stroke of the mask at `index` may have; one that is not there yet is a new one.
#[must_use]
pub fn room_in(masks: &[Mask], index: usize) -> usize {
    if masks.get(index).is_some_and(|mask| mask.strokes.len() >= MAX_STROKES) {
        return 0;
    }
    let points: usize = masks.iter().flat_map(|mask| &mask.strokes).map(|stroke| stroke.points.len()).sum();
    MAX_STROKE_POINTS.saturating_sub(points)
}

/// Without the points that lie so close to the line between those around them. There is at least one.
fn simplified(path: &[[f64; 2]], loose: f64) -> Vec<[f64; 2]> {
    let last = path.len() - 1;
    let mut kept = vec![false; path.len()];
    (kept[0], kept[last]) = (true, true);
    let mut open = vec![(0, last)];
    while let Some((first, last)) = open.pop() {
        let mut furthest = None;
        let mut distance = loose;
        for index in first + 1..last {
            let off = off_line(path[index], path[first], path[last]);
            if off > distance {
                (furthest, distance) = (Some(index), off);
            }
        }
        if let Some(furthest) = furthest {
            kept[furthest] = true;
            open.extend([(first, furthest), (furthest, last)]);
        }
    }
    let mut points: Vec<_> = path.iter().zip(kept).filter(|(_, kept)| *kept).map(|(point, _)| *point).collect();
    // Of a dab, one is enough.
    if let [[x, y], [to_x, to_y]] = points[..]
        && (to_x - x).hypot(to_y - y) <= loose
    {
        points.truncate(1);
    }
    points
}

/// How far a point is from the stretch between two others.
fn off_line([x, y]: [f64; 2], [from_x, from_y]: [f64; 2], [to_x, to_y]: [f64; 2]) -> f64 {
    let (across, down) = (to_x - from_x, to_y - from_y);
    let length = across * across + down * down;
    let along = (x - from_x) * across + (y - from_y) * down;
    let part = if length > 0.0 { (along / length).clamp(0.0, 1.0) } else { 0.0 };
    (x - from_x - part * across).hypot(y - from_y - part * down)
}

#[cfg(test)]
mod tests {
    use std::iter::repeat_n;

    use elea_protocol::MASK_REACH;

    use super::*;

    const RADIUS: f64 = 0.02;

    fn dabs(count: usize) -> Mask {
        let dab = BrushStroke { radius: RADIUS, softness: 50.0, erases: false, points: vec![[0.5, 0.5]] };
        Mask { strokes: repeat_n(dab, count).collect(), ..Mask::default() }
    }

    fn along(path: &[[f64; 2]], most: usize) -> Vec<[f64; 2]> {
        Brush::default().stroke_along(path, RADIUS, most).expect("a stroke").points
    }

    fn line() -> Vec<[f64; 2]> {
        (0..200).map(|index| [0.1 + f64::from(index) / 1000.0, 0.3]).collect()
    }

    #[test]
    fn a_brush_is_finer_on_the_photo_the_closer_that_is() {
        let brush = Brush::default();
        assert!((brush.radius_on(1000.0) - 0.02).abs() < 1e-9);
        assert!((brush.radius_on(4000.0) - 0.005).abs() < 1e-9);
        assert_eq!(Brush { size: 100.0, ..brush }.radius_on(100.0), BRUSH_RADII[1]);
        assert_eq!(Brush { size: 1.0, ..brush }.radius_on(100_000.0), BRUSH_RADII[0]);
    }

    #[test]
    fn a_line_is_its_two_ends() {
        let brush = Brush { softness: 20.0, erases: true, ..Brush::default() };
        let points = vec![[0.1, 0.3], [0.299, 0.3]];
        let expected = BrushStroke { radius: RADIUS, softness: 20.0, erases: true, points };
        assert_eq!(brush.stroke_along(&line(), RADIUS, 3000), Some(expected));
        assert_eq!((brush.stroke_along(&[], RADIUS, 3000), brush.stroke_along(&line(), RADIUS, 0)), (None, None));
    }

    #[test]
    fn a_stroke_ends_where_masks_do() {
        assert_eq!(along(&[[0.5, 0.5], [0.5, 1e4]], 3000), [[0.5, 0.5], [0.5, MASK_REACH]]);
    }

    #[test]
    fn a_stroke_keeps_its_corners_and_turns_back_where_the_pointer_did() {
        let path: Vec<_> = line().into_iter().chain([[0.299, 0.499]]).chain(line().into_iter().rev()).collect();
        assert_eq!(along(&path, 3000), [[0.1, 0.3], [0.299, 0.3], [0.299, 0.499], [0.299, 0.3], [0.1, 0.3]]);
    }

    #[test]
    fn a_stroke_runs_nowhere_far_beside_a_curve() {
        let at = |index: i32| {
            let (sin, cos) = (f64::from(index) / 499.0 * std::f64::consts::TAU).sin_cos();
            [0.5 + 0.2 * cos, 0.4 + 0.2 * sin]
        };
        let points = along(&(0..500).map(at).collect::<Vec<_>>(), 3000);
        assert!(points.len() < 80, "{}", points.len());
        for pair in points.windows(2) {
            let [x, y] = [0, 1].map(|axis| f64::midpoint(pair[0][axis], pair[1][axis]));
            let off = ((x - 0.5).hypot(y - 0.4) - 0.2).abs();
            assert!(off < LOOSE * RADIUS + 1e-4, "{off}");
        }
    }

    #[test]
    fn a_pointer_that_went_nowhere_leaves_one_point() {
        let still = [[0.123_456_789, 0.5], [0.1235, 0.5], [0.123_456_789, 0.5001]];
        assert_eq!(along(&still, 3000), [[0.12346, 0.5]]);
        assert_eq!(along(&still[..1], 3000), [[0.12346, 0.5]]);
    }

    #[test]
    fn a_stroke_has_no_more_points_than_there_is_room_for() {
        let wild: Vec<_> =
            (0..900).map(|index| [(f64::from(index) * 0.37).fract(), (f64::from(index) * 0.61).fract()]).collect();
        assert!(along(&wild, 3000).len() > 800);
        assert!(along(&wild, 50).len() <= 50);
        assert_eq!(along(&wild, 1).len(), 1);
    }

    #[test]
    fn the_room_for_strokes_is_what_all_masks_leave() {
        assert_eq!(room_in(&[], 0), MAX_STROKE_POINTS);
        assert_eq!(room_in(&[dabs(3), dabs(2)], 0), MAX_STROKE_POINTS - 5);
        let full = [dabs(MAX_STROKES), dabs(1)];
        assert!(Mask::are_valid(&full));
        assert_eq!((room_in(&full, 0), room_in(&full, 2)), (0, MAX_STROKE_POINTS - MAX_STROKES - 1));
        let winding = BrushStroke { points: vec![[0.5, 0.5]; MAX_STROKE_POINTS], ..dabs(1).strokes[0].clone() };
        assert_eq!(room_in(&[Mask { strokes: vec![winding], ..Mask::default() }], 1), 0);
    }
}
