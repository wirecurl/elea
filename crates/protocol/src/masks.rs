//! Masks: parts of a photo with light and colour of their own.

use serde::{Deserialize, Deserializer, Serialize};
use utoipa::ToSchema;

use crate::adjustments::{Adjustments, MAX_AMOUNT, MAX_EXPOSURE};

/// The most masks of a photo.
pub const MAX_MASKS: usize = 8;
/// The most strokes of a mask, and the most points all strokes of a photo have together.
pub const MAX_STROKES: usize = 100;
pub const MAX_STROKE_POINTS: usize = 3000;
/// The least distance from where a gradient is whole to where it ends.
pub const MIN_GRADIENT: f64 = 0.001;
/// The least and the largest half axis of a circle.
pub const CIRCLE_RADII: [f64; 2] = [0.005, 2.0];
/// The least and the largest radius of a brush.
pub const BRUSH_RADII: [f64; 2] = [0.002, 0.25];
/// How far a point of a mask may lie from the upper left corner, either way.
pub const MASK_REACH: f64 = 3.0;

/// A part of a photo that gets light and colour beside those of the whole photo.
///
/// It lies in the photo as its file is displayed, before the perspective, turn and crop of the edit, so it stays on
/// what it was made for. All lengths are parts of the longer side of that picture, and points are `[x, y]` from its
/// upper left corner, `x` to the right and `y` down. They may lie outside.
///
/// How much of the mask a place has, from 0 to 1, is worked out in this order:
///
/// 1. The gradient or the circle, else 0.
/// 2. Each stroke in turn: with `p` what the brush gives, `c + p (1 - c)` where it adds and `c (1 - p)` where it erases.
/// 3. `1 - c` if the mask is inverted.
/// 4. Times what the brightness range leaves of it.
///
/// What a mask does to a pixel is defined in the crate `elea-color`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Mask {
    /// No mask has both a gradient and a circle, and one that has neither has strokes.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub gradient: Option<MaskGradient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub circle: Option<MaskCircle>,
    /// At most 100, and at most 3000 points in all strokes of a photo.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(max_items = 100)]
    pub strokes: Vec<BrushStroke>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub inverted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub brightness: Option<BrightnessRange>,
    #[serde(skip_serializing_if = "MaskAdjustments::is_neutral")]
    pub adjustments: MaskAdjustments,
}

/// Whole up to a line and fading to nothing at another one, both at right angles to the way between two points: with `t`
/// how far along that way a place is, `1 - t² (3 - 2t)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MaskGradient {
    /// Up to here it is whole.
    pub from: [f64; 2],
    /// From here on there is nothing of it. At least 0.001 away from the other.
    pub to: [f64; 2],
}

/// An ellipse.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MaskCircle {
    pub centre: [f64; 2],
    /// Half its width and half its height before it is turned, 0.005 to 2.
    pub radii: [f64; 2],
    /// How far it is turned clockwise, -180 to 180 degrees.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub angle: f64,
    /// On how much of the way from its edge to its centre it fades, 0 to 100 percent.
    pub feather: f64,
}

/// A line drawn with a round brush. A stroke that crosses itself is no stronger there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrushStroke {
    /// 0.002 to 0.25.
    pub radius: f64,
    /// On how much of the way from its edge to its middle it fades, 0 to 100 percent.
    pub softness: f64,
    /// Whether it takes away from the mask.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub erases: bool,
    /// At least one.
    #[schema(min_items = 1)]
    pub points: Vec<[f64; 2]>,
}

/// Leaves a mask only where the photo is this bright, as its file has it, whatever the edit does to its light.
///
/// Brightness is the root of light: 0 for black, 100 for white and about 46 for middle grey. What is brighter or darker
/// fades within 20. It is not that of each pixel but of the brightest thing right around it, so that thin twigs are
/// part of the sky behind them; the crate `elea-color` defines it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrightnessRange {
    /// 0 to 100, and not above `high`. At 0 nothing is too dark.
    pub low: f64,
    /// At 100 nothing is too bright.
    pub high: f64,
}

/// What a mask adds to the light and colour of the photo. Neither gets past the end of a slider together. Everything is
/// neutral at 0 and left out then, and all amounts go from -100 to 100 unless they say otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct MaskAdjustments {
    /// In stops, -5 to 5.
    #[serde(skip_serializing_if = "is_zero")]
    pub exposure: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub contrast: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub highlights: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub shadows: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub whites: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub blacks: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub temperature: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub tint: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub saturation: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub texture: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub clarity: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub dehaze: f64,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes a reference")]
fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

/// Comparisons with NaN are false, so none gets past these.
fn is_part(value: f64) -> bool {
    (0.0..=MAX_AMOUNT).contains(&value)
}

fn is_place(point: [f64; 2]) -> bool {
    point.iter().all(|value| (-MASK_REACH..=MASK_REACH).contains(value))
}

fn is_within(value: f64, [least, most]: [f64; 2]) -> bool {
    (least..=most).contains(&value)
}

impl Mask {
    /// Whether its numbers are in their ranges and it covers a part at all.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let shaped = match (&self.gradient, &self.circle) {
            (Some(gradient), None) => gradient.is_valid(),
            (None, Some(circle)) => circle.is_valid(),
            (None, None) => !self.strokes.is_empty(),
            (Some(_), Some(_)) => false,
        };
        shaped
            && self.strokes.len() <= MAX_STROKES
            && self.strokes.iter().all(BrushStroke::is_valid)
            && self.brightness.is_none_or(BrightnessRange::is_valid)
            && self.adjustments.is_valid()
    }

    /// Those of an edit if this version knows all there is about them.
    pub fn all_known<'de, D: Deserializer<'de>>(masks: D) -> Option<Vec<Self>> {
        strict(masks).ok().flatten().filter(|masks| Self::are_valid(masks))
    }

    /// Whether these may be the masks of a photo.
    #[must_use]
    pub fn are_valid(masks: &[Self]) -> bool {
        let points: usize = masks.iter().flat_map(|mask| &mask.strokes).map(|stroke| stroke.points.len()).sum();
        masks.len() <= MAX_MASKS && points <= MAX_STROKE_POINTS && masks.iter().all(Self::is_valid)
    }
}

impl MaskGradient {
    fn is_valid(self) -> bool {
        let [[x, y], [to_x, to_y]] = [self.from, self.to];
        is_place(self.from) && is_place(self.to) && (to_x - x).hypot(to_y - y) >= MIN_GRADIENT
    }
}

impl MaskCircle {
    fn is_valid(self) -> bool {
        is_place(self.centre)
            && self.radii.into_iter().all(|radius| is_within(radius, CIRCLE_RADII))
            && is_within(self.angle, [-180.0, 180.0])
            && is_part(self.feather)
    }
}

impl BrushStroke {
    fn is_valid(&self) -> bool {
        is_within(self.radius, BRUSH_RADII)
            && is_part(self.softness)
            && !self.points.is_empty()
            && self.points.iter().copied().all(is_place)
    }
}

impl BrightnessRange {
    fn is_valid(self) -> bool {
        is_part(self.low) && is_part(self.high) && self.low <= self.high
    }
}

impl MaskAdjustments {
    #[must_use]
    pub fn is_neutral(&self) -> bool {
        *self == Self::default()
    }

    fn is_valid(&self) -> bool {
        self.on(&Adjustments::default()) == Adjustments::default().with(self)
    }

    /// The light and colour of a photo that has `photo` where all of this mask is.
    #[must_use]
    pub fn on(&self, photo: &Adjustments) -> Adjustments {
        let mut result = photo.with(self);
        result.exposure = result.exposure.clamp(-MAX_EXPOSURE, MAX_EXPOSURE);
        for amount in result.masked_mut() {
            *amount = amount.clamp(-MAX_AMOUNT, MAX_AMOUNT);
        }
        result
    }
}

impl Adjustments {
    /// The sliders with ends at 100 that a mask has, too.
    fn masked_mut(&mut self) -> [&mut f64; 11] {
        [
            &mut self.contrast,
            &mut self.highlights,
            &mut self.shadows,
            &mut self.whites,
            &mut self.blacks,
            &mut self.temperature,
            &mut self.tint,
            &mut self.saturation,
            &mut self.texture,
            &mut self.clarity,
            &mut self.dehaze,
        ]
    }

    /// These with what a mask adds, wherever that leads.
    fn with(&self, mask: &MaskAdjustments) -> Self {
        let MaskAdjustments {
            exposure,
            contrast,
            highlights,
            shadows,
            whites,
            blacks,
            temperature,
            tint,
            saturation,
            texture,
            clarity,
            dehaze,
        } = *mask;
        let amounts =
            [contrast, highlights, shadows, whites, blacks, temperature, tint, saturation, texture, clarity, dehaze];
        let mut result = self.clone();
        result.exposure += exposure;
        result.masked_mut().into_iter().zip(amounts).for_each(|(amount, more)| *amount += more);
        result
    }
}

/// Masks that refuse fields they do not know, which responses may have.
pub(crate) fn strict<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Vec<Mask>>, D::Error> {
    let masks = Vec::<StrictMask>::deserialize(deserializer)?;
    Ok(Some(masks.into_iter().map(|StrictMask(mask)| mask).collect()))
}

struct StrictMask(Mask);

impl<'de> Deserialize<'de> for StrictMask {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase", default, deny_unknown_fields)]
        struct Fields {
            #[serde(deserialize_with = "present::<_, StrictGradient, _>")]
            gradient: Option<MaskGradient>,
            #[serde(deserialize_with = "present::<_, StrictCircle, _>")]
            circle: Option<MaskCircle>,
            strokes: Vec<StrictStroke>,
            inverted: bool,
            #[serde(deserialize_with = "present::<_, StrictRange, _>")]
            brightness: Option<BrightnessRange>,
            #[serde(with = "StrictAdjustments")]
            adjustments: MaskAdjustments,
        }
        let Fields { gradient, circle, strokes, inverted, brightness, adjustments } =
            Fields::deserialize(deserializer)?;
        let strokes = strokes.into_iter().map(BrushStroke::from).collect();
        Ok(Self(Mask { gradient, circle, strokes, inverted, brightness, adjustments }))
    }
}

/// A field that is there, which may not be null.
fn present<'de, D: Deserializer<'de>, S: Deserialize<'de> + Into<T>, T>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    S::deserialize(deserializer).map(|value| Some(value.into()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StrictGradient {
    from: [f64; 2],
    to: [f64; 2],
}

impl From<StrictGradient> for MaskGradient {
    fn from(StrictGradient { from, to }: StrictGradient) -> Self {
        Self { from, to }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StrictCircle {
    centre: [f64; 2],
    radii: [f64; 2],
    #[serde(default)]
    angle: f64,
    feather: f64,
}

impl From<StrictCircle> for MaskCircle {
    fn from(StrictCircle { centre, radii, angle, feather }: StrictCircle) -> Self {
        Self { centre, radii, angle, feather }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StrictStroke {
    radius: f64,
    softness: f64,
    #[serde(default)]
    erases: bool,
    points: Vec<[f64; 2]>,
}

impl From<StrictStroke> for BrushStroke {
    fn from(StrictStroke { radius, softness, erases, points }: StrictStroke) -> Self {
        Self { radius, softness, erases, points }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StrictRange {
    low: f64,
    high: f64,
}

impl From<StrictRange> for BrightnessRange {
    fn from(StrictRange { low, high }: StrictRange) -> Self {
        Self { low, high }
    }
}

#[derive(Deserialize)]
#[serde(remote = "MaskAdjustments", rename_all = "camelCase", deny_unknown_fields)]
struct StrictAdjustments {
    #[serde(default)]
    exposure: f64,
    #[serde(default)]
    contrast: f64,
    #[serde(default)]
    highlights: f64,
    #[serde(default)]
    shadows: f64,
    #[serde(default)]
    whites: f64,
    #[serde(default)]
    blacks: f64,
    #[serde(default)]
    temperature: f64,
    #[serde(default)]
    tint: f64,
    #[serde(default)]
    saturation: f64,
    #[serde(default)]
    texture: f64,
    #[serde(default)]
    clarity: f64,
    #[serde(default)]
    dehaze: f64,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[derive(Debug, Deserialize)]
    struct Request {
        #[serde(default, deserialize_with = "strict")]
        masks: Option<Vec<Mask>>,
    }

    fn read(mask: &Value) -> Result<Mask, serde_json::Error> {
        let request = serde_json::from_value::<Request>(json!({ "masks": [mask] }))?;
        Ok(request.masks.and_then(|mut masks| masks.pop()).expect("one mask"))
    }

    /// `mask` with `value` in the place that `path` leads to.
    fn with(mask: &Value, path: &str, value: Value) -> Value {
        let mut mask = mask.clone();
        *mask.pointer_mut(path).unwrap_or_else(|| panic!("nothing at {path}")) = value;
        mask
    }

    fn full() -> Value {
        json!({
            "gradient": { "from": [0.5, 0.1], "to": [0.5, 0.4] },
            "strokes": [{ "radius": 0.05, "softness": 50.0, "erases": true, "points": [[0.1, 0.2], [0.3, 0.2]] }],
            "inverted": true,
            "brightness": { "low": 40.0, "high": 100.0 },
            "adjustments": { "exposure": -1.0, "contrast": 1.0, "highlights": 2.0, "shadows": 3.0, "whites": 4.0,
                "blacks": 5.0, "temperature": 6.0, "tint": 7.0, "saturation": 8.0, "texture": 9.0, "clarity": 10.0,
                "dehaze": 11.0 },
        })
    }

    fn circle() -> Value {
        json!({ "circle": { "centre": [0.5, 0.3], "radii": [0.2, 0.1], "angle": 30.0, "feather": 50.0 } })
    }

    #[test]
    fn a_mask_is_written_as_it_was_read_and_leaves_out_what_it_has_not() {
        for mask in [full(), circle()] {
            let known = read(&mask).expect("known fields only");
            assert!(known.is_valid());
            assert_eq!(serde_json::to_value(&known).expect("JSON"), mask);
            assert_eq!(serde_json::from_value::<Mask>(mask).expect("a mask"), known);
        }
        assert_eq!(serde_json::from_value::<Request>(json!({})).expect("no masks").masks, None);
        assert!(serde_json::from_value::<Request>(json!({ "masks": null })).is_err());
    }

    #[test]
    fn fields_of_a_later_version_are_refused_only_in_requests() {
        let full = full();
        for path in ["", "/gradient", "/strokes/0", "/brightness", "/adjustments"] {
            let mut later = full.clone();
            later.pointer_mut(path).expect("a place")["later"] = json!(1);
            assert!(serde_json::from_value::<Mask>(later.clone()).is_ok(), "{path}");
            assert!(read(&later).is_err(), "{path}");
        }
        let mut later = circle();
        later["circle"]["later"] = json!(1);
        assert!(serde_json::from_value::<Mask>(later.clone()).is_ok());
        assert!(read(&later).is_err());
        for path in ["/gradient", "/brightness", "/adjustments", "/strokes", "/strokes/0/points/0/1"] {
            assert!(read(&with(&full, path, Value::Null)).is_err(), "{path}");
        }
        assert!(read(&with(&full, "/gradient/from", json!([0.1, 0.2, 0.3]))).is_err());
    }

    #[test]
    fn numbers_out_of_their_ranges_are_not_valid() {
        let (full, circle) = (full(), circle());
        for (mask, path, value) in [
            (&full, "/gradient/from/0", json!(3.1)),
            (&full, "/gradient/to/1", json!(-3.1)),
            (&full, "/gradient/to", json!([0.5, 0.1005])),
            (&circle, "/circle/centre/1", json!(-3.1)),
            (&circle, "/circle/radii/0", json!(0.004)),
            (&circle, "/circle/radii/1", json!(2.1)),
            (&circle, "/circle/angle", json!(180.5)),
            (&circle, "/circle/feather", json!(-1)),
            (&circle, "/circle/feather", json!(100.5)),
            (&full, "/strokes/0/radius", json!(0.001)),
            (&full, "/strokes/0/radius", json!(0.26)),
            (&full, "/strokes/0/softness", json!(101)),
            (&full, "/strokes/0/points", json!([])),
            (&full, "/strokes/0/points/1/0", json!(4)),
            (&full, "/brightness/low", json!(-1)),
            (&full, "/brightness/high", json!(101)),
            (&full, "/brightness/high", json!(39)),
            (&full, "/adjustments/exposure", json!(5.5)),
            (&full, "/adjustments/contrast", json!(-100.5)),
            (&full, "/adjustments/dehaze", json!(100.5)),
        ] {
            assert!(!read(&with(mask, path, value.clone())).expect("a mask").is_valid(), "{path}: {value}");
        }
    }

    #[test]
    fn no_number_that_is_none_is_valid() {
        let circle = read(&circle()).expect("a mask").circle.expect("a circle");
        let gradient = MaskGradient { from: [0.0, 0.0], to: [1.0, 0.0] };
        let stroke = BrushStroke { radius: 0.1, softness: 0.0, erases: false, points: vec![[0.0, 0.0]] };
        let range = BrightnessRange { low: 0.0, high: 100.0 };
        for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!MaskGradient { from: [number, 0.0], ..gradient }.is_valid());
            assert!(!MaskGradient { to: [0.0, number], ..gradient }.is_valid());
            assert!(!MaskCircle { centre: [number, 0.0], ..circle }.is_valid());
            assert!(!MaskCircle { radii: [0.1, number], ..circle }.is_valid());
            assert!(!MaskCircle { angle: number, ..circle }.is_valid());
            assert!(!MaskCircle { feather: number, ..circle }.is_valid());
            assert!(!BrushStroke { radius: number, ..stroke.clone() }.is_valid());
            assert!(!BrushStroke { softness: number, ..stroke.clone() }.is_valid());
            assert!(!BrushStroke { points: vec![[0.0, 0.0], [0.0, number]], ..stroke.clone() }.is_valid());
            assert!(!BrightnessRange { low: number, ..range }.is_valid());
            assert!(!BrightnessRange { high: number, ..range }.is_valid());
            assert!(!MaskAdjustments { exposure: number, ..MaskAdjustments::default() }.is_valid());
            assert!(!MaskAdjustments { clarity: number, ..MaskAdjustments::default() }.is_valid());
        }
    }

    #[test]
    fn a_mask_covers_a_part_of_one_shape() {
        assert!(!Mask::default().is_valid(), "nothing");
        assert!(!Mask { inverted: true, ..Mask::default() }.is_valid(), "the whole photo");
        let mut both = full();
        both["circle"] = circle()["circle"].clone();
        assert!(!read(&both).expect("a mask").is_valid());
        let painted = Mask { strokes: read(&full()).expect("a mask").strokes, ..Mask::default() };
        assert!(painted.is_valid());
        let many = |count| Mask { strokes: vec![painted.strokes[0].clone(); count], ..Mask::default() };
        assert!(many(MAX_STROKES).is_valid() && !many(MAX_STROKES + 1).is_valid());
    }

    #[test]
    fn a_photo_has_a_few_masks_and_their_strokes_some_points_together() {
        let circle = read(&circle()).expect("a mask");
        assert!(Mask::are_valid(&[]) && Mask::are_valid(&vec![circle.clone(); MAX_MASKS]));
        assert!(!Mask::are_valid(&vec![circle.clone(); MAX_MASKS + 1]));
        assert!(!Mask::are_valid(&[circle, Mask::default()]));
        let painted = |points| {
            let stroke = BrushStroke { radius: 0.1, softness: 0.0, erases: false, points: vec![[0.5, 0.5]; points] };
            Mask { strokes: vec![stroke], ..Mask::default() }
        };
        assert!(Mask::are_valid(&[painted(MAX_STROKE_POINTS - 1), painted(1)]));
        assert!(!Mask::are_valid(&[painted(MAX_STROKE_POINTS - 1), painted(2)]));
    }

    #[test]
    fn a_mask_adds_to_the_photo_up_to_the_ends_of_the_sliders() {
        let photo = Adjustments { exposure: 1.0, contrast: 80.0, vibrance: 5.0, ..Adjustments::default() };
        let mask = MaskAdjustments { exposure: 0.5, contrast: 40.0, dehaze: -20.0, ..MaskAdjustments::default() };
        let expected = Adjustments { exposure: 1.5, contrast: 100.0, dehaze: -20.0, ..photo.clone() };
        assert_eq!(mask.on(&photo), expected);
        let dark = MaskAdjustments { exposure: -5.0, ..MaskAdjustments::default() };
        assert_eq!(dark.on(&Adjustments { exposure: -3.0, ..photo.clone() }).exposure, -5.0);
        assert_eq!(MaskAdjustments::default().on(&photo), photo);
        let all = read(&full()).expect("a mask").adjustments.on(&Adjustments::default());
        let sliders = json!({ "exposure": -1.0, "contrast": 1.0, "highlights": 2.0, "shadows": 3.0, "whites": 4.0,
            "blacks": 5.0, "temperature": 6.0, "tint": 7.0, "saturation": 8.0, "texture": 9.0, "clarity": 10.0,
            "dehaze": 11.0 });
        assert_eq!(serde_json::to_value(all).expect("JSON"), sliders);
    }
}
