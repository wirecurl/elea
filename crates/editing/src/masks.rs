//! Masks while they are made. One lies in the photo as its file is, in parts of its longer side; whoever moves it sees it
//! in the frame of the crop, which is turned, straightened and tilted against that.

use elea_protocol::{
    BrightnessRange, CIRCLE_RADII, CropArea, MASK_REACH, MAX_AMOUNT, MIN_GRADIENT, Mask, MaskAdjustments, MaskCircle,
    MaskGradient, PhotoEdit, Projection,
};

use crate::colour::Setting;

/// Where a new gradient begins and ends in what the crop leaves, from its top, and how large a new circle is and how
/// softly it ends.
const NEW_GRADIENT: [f64; 2] = [0.15, 0.6];
const NEW_CIRCLE: f64 = 0.25;
const NEW_FEATHER: f64 = 50.0;
const HALF_TURN: f64 = 180.0;

/// What a mask can change, in the order in which it is offered.
pub const MASK_SETTINGS: [Setting; 12] = [
    Setting::Exposure,
    Setting::Contrast,
    Setting::Highlights,
    Setting::Shadows,
    Setting::Whites,
    Setting::Blacks,
    Setting::Temperature,
    Setting::Tint,
    Setting::Saturation,
    Setting::Texture,
    Setting::Clarity,
    Setting::Dehaze,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskKind {
    Gradient,
    Circle,
    Brush,
}

/// What a mask of a photo is called: its kind, and its number among those of that kind, from 1 on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaskName {
    pub kind: MaskKind,
    pub number: usize,
}

/// The two ends of a gradient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GradientEnd {
    /// Up to where it is whole.
    From,
    /// From where on there is nothing of it.
    To,
}

/// The two radii of a circle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Radius {
    Width,
    Height,
}

/// Leads from a place of a mask to the frame of the crop, in pixels of the photo, and back.
#[derive(Debug, Clone, Copy)]
pub struct MaskMap {
    there: Projection,
    back: Projection,
    /// The longer side of the photo.
    long: f64,
}

impl MaskMap {
    /// Of a photo of `width` x `height` pixels as displayed that is turned and tilted as in `edit`.
    #[must_use]
    pub fn of(edit: &PhotoEdit, width: f64, height: f64) -> Self {
        Self { there: edit.projection(width, height), back: edit.source(width, height), long: width.max(height) }
    }

    /// Where a place of a mask is in the frame.
    #[must_use]
    pub fn to_frame(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        self.there.point(x * self.long, y * self.long).into()
    }

    /// The place at a point of the frame, no further away than one may lie.
    #[must_use]
    pub fn to_photo(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        within_reach(<[f64; 2]>::from(self.back.point(x, y)).map(|side| side / self.long))
    }

    /// How many pixels of the frame the longer side of the photo would have if it were as large everywhere as at this
    /// point.
    #[must_use]
    pub fn scale_at(&self, [x, y]: [f64; 2]) -> f64 {
        let [across, down] = self.back.slopes(x, y);
        self.long / (across[0] * down[1] - across[1] * down[0]).abs().sqrt()
    }

    /// Two points of the frame on the line at right angles to a gradient, as it is in the photo, through a `place` there,
    /// `reach` away from that to either side.
    #[must_use]
    pub fn line_across(&self, MaskGradient { from, to }: &MaskGradient, place: [f64; 2], reach: f64) -> [[f64; 2]; 2] {
        // Beside the place, since a perspective has no points far away.
        let length = (to[0] - from[0]).hypot(to[1] - from[1]) * 100.0;
        let beside = [place[0] + (from[1] - to[1]) / length, place[1] + (to[0] - from[0]) / length];
        let ([x, y], [beside_x, beside_y]) = (self.to_frame(place), self.to_frame(beside));
        let part = reach / (beside_x - x).hypot(beside_y - y);
        [-part, part].map(|part| [x + (beside_x - x) * part, y + (beside_y - y) * part])
    }
}

/// What the masks of a photo are called.
#[must_use]
pub fn mask_name(masks: &[Mask], index: usize) -> Option<MaskName> {
    let kind = kind_of(masks.get(index)?);
    let number = masks[..=index].iter().filter(|mask| kind_of(mask) == kind).count();
    Some(MaskName { kind, number })
}

#[must_use]
pub fn kind_of(mask: &Mask) -> MaskKind {
    match (&mask.gradient, &mask.circle) {
        (Some(_), _) => MaskKind::Gradient,
        (_, Some(_)) => MaskKind::Circle,
        _ => MaskKind::Brush,
    }
}

/// A gradient that changes nothing yet, downwards in the middle of what `edit` shows of a photo of this size.
#[must_use]
pub fn new_gradient(edit: &PhotoEdit, size: (u32, u32)) -> Mask {
    let ([left, top, width, height], map) = shown(edit, size);
    let [from, to] = NEW_GRADIENT.map(|part| map.to_photo([left + width / 2.0, top + part * height]));
    Mask { gradient: Some(MaskGradient { from, to }), ..Mask::default() }
}

/// A circle that changes nothing yet, in the middle of what `edit` shows of a photo of this size.
#[must_use]
pub fn new_circle(edit: &PhotoEdit, size: (u32, u32)) -> Mask {
    let ([left, top, width, height], map) = shown(edit, size);
    let middle = [left + width / 2.0, top + height / 2.0];
    let radius = limited(NEW_CIRCLE * width.min(height) / map.scale_at(middle), CIRCLE_RADII);
    let circle = MaskCircle { centre: map.to_photo(middle), radii: [radius; 2], angle: 0.0, feather: NEW_FEATHER };
    Mask { circle: Some(circle), ..Mask::default() }
}

/// The left, the top, the width and the height of the crop in the frame, and the way there.
fn shown(edit: &PhotoEdit, (width, height): (u32, u32)) -> ([f64; 4], MaskMap) {
    let frame = edit.turned(width, height);
    let (across, down) = (f64::from(frame.0), f64::from(frame.1));
    let CropArea { left, top, width: part_across, height: part_down } = edit.crop;
    let crop = [left * across, top * down, part_across * across, part_down * down];
    (crop, MaskMap::of(edit, f64::from(width), f64::from(height)))
}

/// The middle of the shape of a mask; `None` for one of strokes alone.
#[must_use]
pub fn middle_of(mask: &Mask) -> Option<[f64; 2]> {
    let of_gradient = |MaskGradient { from, to }: &MaskGradient| [0, 1].map(|axis| f64::midpoint(from[axis], to[axis]));
    mask.gradient.as_ref().map(of_gradient).or(mask.circle.map(|circle| circle.centre))
}

/// The mask with the middle of its shape somewhere else, as far as all of it may lie there.
#[must_use]
pub fn moved_to(mut mask: Mask, place: [f64; 2]) -> Mask {
    if let Some(circle) = &mut mask.circle {
        circle.centre = within_reach(place);
    }
    if let (Some(middle), Some(MaskGradient { from, to })) = (middle_of(&mask), &mut mask.gradient) {
        for axis in 0..2 {
            let (least, most) = (from[axis].min(to[axis]), from[axis].max(to[axis]));
            let way = limited(place[axis] - middle[axis], [-MASK_REACH - least, MASK_REACH - most]);
            from[axis] += way;
            to[axis] += way;
        }
    }
    mask
}

/// The mask with one end of its gradient somewhere else, but never on the other one.
#[must_use]
pub fn with_end(mut mask: Mask, end: GradientEnd, place: [f64; 2]) -> Mask {
    if let Some(gradient) = &mut mask.gradient {
        let (moved, other) = match end {
            GradientEnd::From => (&mut gradient.from, gradient.to),
            GradientEnd::To => (&mut gradient.to, gradient.from),
        };
        let place = within_reach(place);
        if (place[0] - other[0]).hypot(place[1] - other[1]) >= MIN_GRADIENT {
            *moved = place;
        }
    }
    mask
}

/// The way from the centre of a circle to a place, along its width and along its height.
fn own(circle: &MaskCircle, [x, y]: [f64; 2]) -> [f64; 2] {
    let (sin, cos) = circle.angle.to_radians().sin_cos();
    let (right, below) = (x - circle.centre[0], y - circle.centre[1]);
    [right * cos + below * sin, below * cos - right * sin]
}

/// The place so many radii from the centre of a circle along its width and along its height.
#[must_use]
pub fn on_circle(circle: &MaskCircle, along: f64, beside: f64) -> [f64; 2] {
    let (sin, cos) = circle.angle.to_radians().sin_cos();
    let (right, below) = (along * circle.radii[0], beside * circle.radii[1]);
    [circle.centre[0] + right * cos - below * sin, circle.centre[1] + right * sin + below * cos]
}

/// The place on the edge of a circle on the way from its centre to a place.
#[must_use]
pub fn edge_towards(circle: &MaskCircle, place: [f64; 2]) -> [f64; 2] {
    let [along, beside] = own(circle, place);
    let (wide, high) = (along / circle.radii[0], beside / circle.radii[1]);
    let off = wide.hypot(high);
    if off == 0.0 { on_circle(circle, 1.0, 0.0) } else { on_circle(circle, wide / off, high / off) }
}

/// The mask with the edge of its circle at a place, on the side of its width or its height.
#[must_use]
pub fn with_radius(mask: Mask, radius: Radius, place: [f64; 2]) -> Mask {
    with_circle(mask, |circle| {
        let axis = match radius {
            Radius::Width => 0,
            Radius::Height => 1,
        };
        circle.radii[axis] = limited(own(circle, place)[axis].abs(), CIRCLE_RADII);
    })
}

/// The mask with its circle as much larger as brings its edge to a place, in the same shape.
#[must_use]
pub fn resized_to(mask: Mask, place: [f64; 2]) -> Mask {
    with_circle(mask, |circle| {
        let ([along, beside], [wide, high]) = (own(circle, place), circle.radii);
        let wanted = (along / wide).hypot(beside / high);
        let [least, most] = CIRCLE_RADII;
        let factor = limited(wanted, [least / wide.min(high), most / wide.max(high)]);
        circle.radii = circle.radii.map(|radius| limited(radius * factor, CIRCLE_RADII));
    })
}

/// The mask with its circle turned clockwise by so many degrees, in tenths of them and within half a turn either way.
#[must_use]
pub fn turned_by(mask: Mask, degrees: f64) -> Mask {
    with_circle(mask, |circle| {
        let angle = circle.angle + degrees;
        let whole = angle - 2.0 * HALF_TURN * (angle / (2.0 * HALF_TURN)).round();
        // Without the sign a zero may have.
        circle.angle = (whole * 10.0).round() / 10.0 + 0.0;
    })
}

/// The mask with the top of its circle towards a place.
#[must_use]
pub fn turned_to(mask: Mask, place: [f64; 2]) -> Mask {
    let Some([along, beside]) = mask.circle.map(|circle| own(&circle, place)) else { return mask };
    turned_by(mask, along.atan2(-beside).to_degrees())
}

/// The mask with an edge of its circle that fades on so many percent of the way to its centre.
#[must_use]
pub fn with_feather(mask: Mask, feather: f64) -> Mask {
    with_circle(mask, |circle| circle.feather = limited(feather, [0.0, MAX_AMOUNT]).round())
}

fn with_circle(mut mask: Mask, change: impl FnOnce(&mut MaskCircle)) -> Mask {
    mask.circle.as_mut().map(change);
    mask
}

/// The mask only where the photo is this bright, from 0 to 100. All of that is no range.
#[must_use]
pub fn with_brightness(mask: Mask, low: f64, high: f64) -> Mask {
    let [low, high] = [low, high].map(|end| limited(end, [0.0, MAX_AMOUNT]).round());
    let range = BrightnessRange { low, high: high.max(low) };
    let is_all = range == BrightnessRange { low: 0.0, high: MAX_AMOUNT };
    Mask { brightness: (!is_all).then_some(range), ..mask }
}

/// What a mask adds to a setting; 0 for one it cannot change.
#[must_use]
pub fn mask_amount(mask: &Mask, setting: Setting) -> f64 {
    let mut adjustments = mask.adjustments;
    place_of(&mut adjustments, setting).map_or(0.0, |amount| *amount)
}

/// The mask with another amount of a setting, or as far towards it as the slider goes.
#[must_use]
pub fn with_mask_amount(mut mask: Mask, setting: Setting, value: f64) -> Mask {
    if let Some(amount) = place_of(&mut mask.adjustments, setting) {
        *amount = setting.within_limits(value);
    }
    mask
}

fn place_of(adjustments: &mut MaskAdjustments, setting: Setting) -> Option<&mut f64> {
    Some(match setting {
        Setting::Exposure => &mut adjustments.exposure,
        Setting::Contrast => &mut adjustments.contrast,
        Setting::Highlights => &mut adjustments.highlights,
        Setting::Shadows => &mut adjustments.shadows,
        Setting::Whites => &mut adjustments.whites,
        Setting::Blacks => &mut adjustments.blacks,
        Setting::Temperature => &mut adjustments.temperature,
        Setting::Tint => &mut adjustments.tint,
        Setting::Saturation => &mut adjustments.saturation,
        Setting::Texture => &mut adjustments.texture,
        Setting::Clarity => &mut adjustments.clarity,
        Setting::Dehaze => &mut adjustments.dehaze,
        _ => return None,
    })
}

fn limited(value: f64, [least, most]: [f64; 2]) -> f64 {
    value.max(least).min(most)
}

/// The nearest place a mask may have.
pub(crate) fn within_reach(place: [f64; 2]) -> [f64; 2] {
    place.map(|side| limited(side, [-MASK_REACH, MASK_REACH]))
}

#[cfg(test)]
mod tests {
    use elea_protocol::{BrushStroke, Perspective};

    use super::*;

    const SIZE: (u32, u32) = (4000, 3000);

    fn map(edit: &PhotoEdit) -> MaskMap {
        MaskMap::of(edit, 4000.0, 3000.0)
    }

    fn gradient() -> Mask {
        let gradient = MaskGradient { from: [0.2, 0.1], to: [0.2, 0.5] };
        with_mask_amount(Mask { gradient: Some(gradient), ..Mask::default() }, Setting::Exposure, 1.0)
    }

    fn turned_circle(angle: f64) -> Mask {
        let circle = MaskCircle { centre: [0.5, 0.4], radii: [0.2, 0.1], angle, feather: 50.0 };
        Mask { circle: Some(circle), inverted: true, ..Mask::default() }
    }

    fn strokes() -> Mask {
        let stroke = BrushStroke { radius: 0.1, softness: 0.0, erases: false, points: vec![[0.5, 0.5]] };
        Mask { strokes: vec![stroke], ..Mask::default() }
    }

    fn ends(mask: &Mask) -> [[f64; 2]; 2] {
        mask.gradient.map(|MaskGradient { from, to }| [from, to]).expect("a gradient")
    }

    fn circle(mask: &Mask) -> MaskCircle {
        mask.circle.expect("a circle")
    }

    #[track_caller]
    fn assert_near(place: [f64; 2], expected: [f64; 2]) {
        let is_near = place.iter().zip(expected).all(|(one, other)| (one - other).abs() < 1e-6);
        assert!(is_near, "{place:?} is not {expected:?}");
    }

    #[test]
    fn a_mask_lies_in_the_photo_as_its_file_is_in_parts_of_the_longer_side() {
        let plain = map(&PhotoEdit::none());
        assert_near(plain.to_frame([0.5, 0.25]), [2000.0, 1000.0]);
        assert!((plain.scale_at([5.0, 5.0]) - 4000.0).abs() < 1e-6);
        // Turned to the right, its upper left corner is at the top right.
        let turned = map(&PhotoEdit::none().turned_by(1));
        assert_near(turned.to_frame([0.0, 0.0]), [3000.0, 0.0]);
        assert_near(turned.to_photo([3000.0, 0.0]), [0.0, 0.0]);
        assert_eq!(plain.to_photo([1e6, -1e6]), [MASK_REACH, -MASK_REACH]);
    }

    #[test]
    fn a_place_is_found_again_wherever_it_is_seen() {
        let perspective = Some(Perspective { vertical: 40.0, horizontal: -20.0 });
        let edit = PhotoEdit { mirrored: true, quarter_turns: 1, straighten: 7.0, perspective, ..PhotoEdit::none() };
        let map = map(&edit);
        for place in [[0.1, 0.1], [0.9, 0.2], [0.5, 0.7]] {
            let seen = map.to_frame(place);
            assert_near(map.to_photo(seen), place);
            // As far to the right in the frame as the scale there says.
            let step = 0.001 * map.scale_at(seen);
            let [x, y] = map.to_photo([seen[0] + step, seen[1]]);
            let [down_x, down_y] = map.to_photo([seen[0], seen[1] + step]);
            let area = (x - place[0]) * (down_y - place[1]) - (y - place[1]) * (down_x - place[0]);
            assert!((area.abs().sqrt() - 0.001).abs() < 1e-5, "{area}");
        }
        let [from, to] = map.line_across(&MaskGradient { from: [0.2, 0.2], to: [0.7, 0.4] }, [0.5, 0.5], 900.0);
        assert!(((from[0] - to[0]).hypot(from[1] - to[1]) - 1800.0).abs() < 1e-6);
        let [[x, y], [to_x, to_y]] = [from, to].map(|end| map.to_photo(end));
        assert!(((to_x - x) * 0.5 + (to_y - y) * 0.2).abs() < 1e-6, "at right angles in the photo");
        let off = (0.5 - x) * (to_y - y) - (0.5 - y) * (to_x - x);
        assert!(off.abs() < 1e-6, "through the place");
    }

    #[test]
    fn a_new_mask_is_in_the_middle_of_what_the_crop_leaves() {
        let crop = CropArea { left: 0.5, top: 0.0, width: 0.5, height: 0.5 };
        let edit = PhotoEdit { crop, ..PhotoEdit::none() };
        let [from, to] = ends(&new_gradient(&edit, SIZE));
        assert_near(from, [0.75, 0.05625]);
        assert_near(to, [0.75, 0.225]);
        let round = new_circle(&edit, SIZE);
        assert_near(circle(&round).centre, [0.75, 0.1875]);
        // A quarter of 1500 pixels.
        assert_near(circle(&round).radii, [0.09375, 0.09375]);
        assert!(Mask::are_valid(&[round, new_gradient(&edit, SIZE)]));
        // Down in a photo turned to the right is to the right in its file.
        let [from, to] = ends(&new_gradient(&PhotoEdit::none().turned_by(1), SIZE));
        assert!(to[0] > from[0] && (to[1] - from[1]).abs() < 1e-9);
        let tiny = new_circle(&PhotoEdit::none(), (4000, 20));
        assert_eq!(circle(&tiny).radii, [CIRCLE_RADII[0]; 2]);
    }

    #[test]
    fn moving_takes_all_of_the_shape_along_and_leaves_the_rest() {
        let moved = moved_to(gradient(), [0.5, 0.5]);
        let [from, to] = ends(&moved);
        assert_near(from, [0.5, 0.3]);
        assert_near(to, [0.5, 0.7]);
        assert_eq!(moved.adjustments, gradient().adjustments);
        let round = moved_to(turned_circle(0.0), [0.1, 0.2]);
        assert_eq!(circle(&round), MaskCircle { centre: [0.1, 0.2], ..circle(&turned_circle(0.0)) });
        assert_eq!((middle_of(&strokes()), moved_to(strokes(), [0.0, 0.0])), (None, strokes()));
        // As long as before at the end of where it may lie.
        let [from, to] = ends(&moved_to(gradient(), [9.0, 9.0]));
        assert_near(from, [MASK_REACH, MASK_REACH - 0.4]);
        assert_near(to, [MASK_REACH, MASK_REACH]);
    }

    #[test]
    fn the_ends_of_a_gradient_never_meet() {
        assert_eq!(ends(&with_end(gradient(), GradientEnd::To, [0.4, 0.4])), [[0.2, 0.1], [0.4, 0.4]]);
        assert_eq!(ends(&with_end(gradient(), GradientEnd::From, [0.3, 0.2])), [[0.3, 0.2], [0.2, 0.5]]);
        assert_eq!(with_end(gradient(), GradientEnd::From, [0.2, 0.5]), gradient());
        assert_eq!(with_end(turned_circle(0.0), GradientEnd::From, [0.0, 0.0]), turned_circle(0.0));
    }

    #[test]
    fn the_edge_of_a_circle_turns_with_it() {
        let (upright, turned) = (circle(&turned_circle(0.0)), circle(&turned_circle(90.0)));
        assert_near(on_circle(&upright, 1.0, 0.0), [0.7, 0.4]);
        assert_near(on_circle(&turned, 1.0, 0.0), [0.5, 0.6]);
        assert_near(edge_towards(&turned, [0.5, 3.0]), [0.5, 0.6]);
        assert_near(edge_towards(&upright, upright.centre), [0.7, 0.4]);
        let radii = |mask: Mask, radius, place| circle(&with_radius(mask, radius, place)).radii;
        assert_near(radii(turned_circle(0.0), Radius::Width, [0.9, 0.9]), [0.4, 0.1]);
        assert_near(radii(turned_circle(0.0), Radius::Height, [0.9, 0.9]), [0.2, 0.5]);
        assert_near(radii(turned_circle(90.0), Radius::Width, [0.5, 0.7]), [0.3, 0.1]);
        assert_near(radii(turned_circle(0.0), Radius::Width, [0.5, 0.4]), [CIRCLE_RADII[0], 0.1]);
        for (place, expected) in
            [([0.9, 0.4], [0.4, 0.2]), ([0.5, 0.4], [0.01, 0.005]), ([-MASK_REACH, 0.4], [2.0, 1.0])]
        {
            assert_near(circle(&resized_to(turned_circle(0.0), place)).radii, expected);
        }
    }

    #[test]
    fn a_circle_turns_towards_a_place_within_half_a_turn() {
        let angle = |mask: Mask| circle(&mask).angle;
        assert_eq!(angle(turned_to(turned_circle(0.0), [0.9, 0.4])), 90.0);
        assert_eq!(angle(turned_to(turned_circle(90.0), [0.9, 0.4])), 90.0);
        assert_eq!(angle(turned_by(turned_circle(175.0), 15.0)), -170.0);
        assert_eq!(angle(turned_by(turned_circle(-175.0), -15.0)), 170.0);
        let still = turned_by(turned_circle(0.04), -0.05);
        assert!(angle(still.clone()) == 0.0 && angle(still).is_sign_positive());
    }

    #[test]
    fn what_a_circle_has_is_nothing_to_a_gradient() {
        let place = [0.0, 0.0];
        for same in [
            with_radius(gradient(), Radius::Width, place),
            resized_to(gradient(), place),
            turned_to(gradient(), place),
            with_feather(gradient(), 5.0),
        ] {
            assert_eq!(same, gradient());
        }
    }

    #[test]
    fn numbers_stay_within_their_limits() {
        assert_eq!(circle(&with_feather(turned_circle(0.0), 140.2)).feather, 100.0);
        let range = |low, high| with_brightness(gradient(), low, high).brightness.map(|range| (range.low, range.high));
        assert_eq!(range(20.4, 60.0), Some((20.0, 60.0)));
        assert_eq!(range(60.0, 20.0), Some((60.0, 60.0)));
        assert_eq!((range(-5.0, 105.0), range(0.0, 99.0)), (None, Some((0.0, 99.0))));
        let mut mask = gradient();
        for setting in MASK_SETTINGS {
            mask = with_mask_amount(mask, setting, 1000.0);
            assert_eq!(mask_amount(&mask, setting), setting.limits().1);
        }
        assert!(mask.is_valid());
        assert_eq!(mask_amount(&with_mask_amount(mask.clone(), Setting::Tint, f64::NAN), Setting::Tint), 0.0);
        assert_eq!(with_mask_amount(mask.clone(), Setting::Vibrance, 5.0), mask, "no mask has it");
        assert_eq!(mask_amount(&mask, Setting::Vibrance), 0.0);
    }

    #[test]
    fn masks_are_counted_by_their_kind() {
        let masks = [gradient(), turned_circle(0.0), gradient(), strokes()];
        let names = [0, 1, 2, 3].map(|index| mask_name(&masks, index).map(|name| (name.kind, name.number)));
        let expected = [(MaskKind::Gradient, 1), (MaskKind::Circle, 1), (MaskKind::Gradient, 2), (MaskKind::Brush, 1)];
        assert_eq!(names, expected.map(Some));
        assert_eq!(mask_name(&masks, 4), None);
    }
}
