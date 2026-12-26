//! What an editor shows of a photo while its light and colour change.

use std::convert::Infallible;
use std::sync::{Arc, OnceLock};

use elea_color::{BrightnessMap, Coverage, DetailMap, LightMap, Lut, Maps, MaskLayer, Needs, Space};
use elea_protocol::{Adjustments, BrushStroke, MAX_AMOUNT, MAX_MASKS, Mask, MaskAdjustments, PhotoEdit};
use image::imageops;

use crate::draw::{self, Recipe};
use crate::raster::{Image, SizeMismatch, bounded, raster};
use crate::recent::Recent;

/// Of the pictures the server makes.
const SPACE: Space = Space::Srgb;
/// The longer side of what is drawn without a graphics card, so that a change stays quick.
const PLAIN_SIDE: u32 = 1_152;
/// About as many pixels are enough to count.
const COUNTED: u32 = 20_000;
/// How many bars a histogram has.
const BINS: usize = 64;
/// How many masks it is kept of where they are: those of the photo and as many from before the last changes.
const COVERAGES: usize = 2 * MAX_MASKS;

/// Where the masks of a photo are.
#[derive(Debug)]
pub struct Coverages {
    full: (u32, u32),
    known: Recent<Mask, Coverage>,
}

impl Coverages {
    /// For a photo of `full` pixels across and down as its file is displayed.
    #[must_use]
    pub fn new(full: (u32, u32)) -> Self {
        Self { full, known: Recent::new(COVERAGES) }
    }

    /// How much of a mask is where, without its brightness range.
    #[must_use]
    pub fn of(&self, mask: &Mask) -> Arc<Coverage> {
        let place = Mask { brightness: None, adjustments: MaskAdjustments::default(), ..mask.clone() };
        let Ok(coverage) = self.known.get(place, |place| Ok::<_, Infallible>(Coverage::new(place, self.full)));
        coverage
    }

    /// The same with a stroke that is still being drawn.
    #[must_use]
    pub fn with_stroke(&self, mask: &Mask, stroke: &BrushStroke) -> Coverage {
        self.of(mask).with_stroke(stroke, mask.inverted, self.full)
    }
}

/// The picture a photo is edited on, without its edit.
#[derive(Debug)]
pub struct Darkroom {
    picture: Image,
    small: OnceLock<Image>,
    tiny: OnceLock<Image>,
    map: OnceLock<LightMap>,
    detail: OnceLock<DetailMap>,
    brightness: OnceLock<BrightnessMap>,
    coverages: Coverages,
}

/// Light and colour, ready to be drawn with: without masks on any photo, else on the one these are of.
#[derive(Debug, Clone)]
pub struct Development {
    adjustments: Adjustments,
    lut: Arc<Lut>,
    masks: Vec<MaskLayer>,
    needs: Needs,
    /// Whether the look of the light and colour is in it.
    pub complete: bool,
}

impl Darkroom {
    #[must_use]
    pub fn new(picture: Image) -> Self {
        Self {
            coverages: Coverages::new((picture.width, picture.height)),
            picture,
            small: OnceLock::new(),
            tiny: OnceLock::new(),
            map: OnceLock::new(),
            detail: OnceLock::new(),
            brightness: OnceLock::new(),
        }
    }

    #[must_use]
    pub fn picture(&self) -> &Image {
        &self.picture
    }

    /// What is where in the photo, for evening out its light. The first call takes a while.
    #[must_use]
    pub fn map(&self) -> &LightMap {
        self.map.get_or_init(|| draw::light_map(&self.picture, SPACE))
    }

    /// As [`map`](Self::map), for its texture, its clarity and its haze.
    #[must_use]
    pub fn detail(&self) -> &DetailMap {
        self.detail.get_or_init(|| draw::detail_map(&self.picture, SPACE))
    }

    /// As [`map`](Self::map), for the brightness ranges of its masks.
    #[must_use]
    pub fn brightness(&self) -> &BrightnessMap {
        self.brightness.get_or_init(|| draw::brightness_map(&self.picture, SPACE))
    }

    #[must_use]
    pub fn coverages(&self) -> &Coverages {
        &self.coverages
    }

    fn maps(&self, needs: Needs) -> Maps<'_> {
        Maps {
            light: needs.light.then(|| self.map()),
            detail: needs.detail.then(|| self.detail()),
            brightness: needs.brightness.then(|| self.brightness()),
        }
    }

    /// The photo with light and colour but no vignette and no grain, no larger than is quick without a graphics card.
    #[must_use]
    pub fn drawn(&self, development: &Development) -> Image {
        self.developed(self.small.get_or_init(|| self.shrunk(PLAIN_SIDE)).clone(), development)
    }

    /// How much of the photo is how bright in red, green and blue, from dark to bright as parts of the fullest bar. A
    /// vignette lies around the whole of it, and grain is left out.
    #[must_use]
    pub fn histogram(&self, development: &Development) -> [Vec<f32>; 3] {
        let (long, short) =
            (self.picture.width.max(self.picture.height), self.picture.width.min(self.picture.height).max(1));
        let side = (u64::from(COUNTED) * u64::from(long) / u64::from(short)).isqrt();
        let tiny = || self.shrunk(u32::try_from(side).unwrap_or(u32::MAX));
        let mut picture = self.developed(self.tiny.get_or_init(tiny).clone(), development);
        draw::vignette(&mut picture, &development.adjustments.vignette);
        let mut bins = [[0_u16; BINS]; 3];
        for pixel in picture.pixels.as_chunks::<4>().0 {
            for (bins, channel) in bins.iter_mut().zip(pixel) {
                let bin = &mut bins[usize::from(*channel) * BINS / 256];
                *bin = bin.saturating_add(1);
            }
        }
        // What is all black or all white would press everything else flat.
        let most = bins.iter().flat_map(|bins| &bins[1..BINS - 1]).max().copied().unwrap_or(0).max(1);
        bins.map(|bins| bins.iter().map(|count| (f32::from(*count) / f32::from(most)).min(1.0)).collect())
    }

    fn shrunk(&self, side: u32) -> Image {
        // The picture has as many pixels as its size says, or there would be none to shrink.
        bounded(self.picture.clone(), Some(side)).unwrap_or_else(|_| self.picture.clone())
    }

    /// The photo, shrunk so far that the shorter side of what `edit` shows of it is about `side` pixels long.
    pub(crate) fn for_squares(&self, edit: &PhotoEdit, side: u32) -> Image {
        let Image { width, height, .. } = self.picture;
        let turned = if edit.quarter_turns.is_multiple_of(2) { (width, height) } else { (height, width) };
        let shown = edit.crop_of(turned.0, turned.1);
        let edge = u64::from(shown.width.min(shown.height).max(1));
        let long = u64::from(width.max(height));
        self.shrunk(u32::try_from((long * u64::from(side)).div_ceil(edge).min(long)).unwrap_or(u32::MAX))
    }

    /// Gives a copy of the whole photo of any size the light and colour.
    fn developed(&self, mut picture: Image, development: &Development) -> Image {
        let Development { adjustments, lut, masks, needs, .. } = development;
        draw::develop(&mut picture, Recipe { adjustments, space: SPACE, lut, masks, maps: self.maps(*needs) });
        picture
    }

    /// The middle of what `edit` shows of `picture`, which is all of the photo in any size, as a square of `side` pixels.
    pub(crate) fn square(
        &self,
        picture: Image,
        edit: &PhotoEdit,
        development: &Development,
        side: u32,
    ) -> Result<Image, SizeMismatch> {
        let mut shown = draw::cropped(self.developed(picture, development), edit)?;
        draw::finish(&mut shown, &development.adjustments);
        let shown = raster(shown)?;
        let edge = shown.width().min(shown.height());
        let (left, top) = ((shown.width() - edge) / 2, (shown.height() - edge) / 2);
        let square = imageops::crop_imm(&shown, left, top, edge, edge).to_image();
        Ok(imageops::thumbnail(&square, side, side).into())
    }
}

impl Development {
    /// `lut` makes the table of light and colour, or none when their look is not to be had. Then all else is shown.
    ///
    /// # Panics
    /// When there is no table without a look either.
    #[must_use]
    pub fn new(adjustments: &Adjustments, lut: impl Fn(&Adjustments) -> Option<Arc<Lut>>) -> Self {
        let of = |adjustments: Adjustments, lut, complete| {
            let needs = Needs::of(&adjustments, &[]);
            Self { adjustments, lut, masks: Vec::new(), needs, complete }
        };
        if let Some(lut) = lut(adjustments) {
            return of(adjustments.clone(), lut, true);
        }
        let adjustments = Adjustments { look: None, ..adjustments.clone() };
        let lut = lut(&adjustments).expect("only a look can be missing");
        of(adjustments, lut, false)
    }

    /// With the masks of the photo of `room`. `lut` is the one of [`Self::new`].
    #[must_use]
    pub fn masked(self, masks: &[Mask], room: &Darkroom, lut: impl Fn(&Adjustments) -> Option<Arc<Lut>>) -> Self {
        let mut complete = self.complete;
        let mut layers = Vec::new();
        for mask in masks.iter().filter(|mask| !mask.adjustments.is_neutral()) {
            match lut(&mask.adjustments.on(&self.adjustments)) {
                Some(lut) => layers.push(MaskLayer::new(mask, &self.adjustments, lut, room.coverages.of(mask))),
                // Its look was there a moment ago.
                None => complete = false,
            }
        }
        let needs = Needs::of(&self.adjustments, masks);
        Self { masks: layers, needs, complete, ..self }
    }

    #[must_use]
    pub fn lut(&self) -> &Lut {
        &self.lut
    }

    /// How far light is evened out, 0 to 1.
    #[must_use]
    pub fn even_light(&self) -> f64 {
        self.adjustments.even_light / MAX_AMOUNT
    }

    /// Texture, clarity and dehazing, -1 to 1.
    #[must_use]
    pub fn detail(&self) -> [f64; 3] {
        let Adjustments { texture, clarity, dehaze, .. } = self.adjustments;
        [texture, clarity, dehaze].map(|amount| amount / MAX_AMOUNT)
    }

    /// In stops.
    #[must_use]
    pub fn exposure(&self) -> f64 {
        self.adjustments.exposure
    }
}

#[cfg(test)]
mod tests {
    use elea_protocol::{BrightnessRange, CropArea, Look, MaskGradient, Vignette};

    use super::*;

    /// Dark on its left, bright on its right.
    fn room(width: u32, height: u32) -> Darkroom {
        let pixel = |x: u32| if x < width / 2 { [20, 24, 30, 255] } else { [200, 190, 180, 255] };
        Darkroom::new(Image { width, height, pixels: (0..width * height).flat_map(|at| pixel(at % width)).collect() })
    }

    fn table(adjustments: &Adjustments) -> Option<Arc<Lut>> {
        draw::lut(adjustments, None, SPACE, 33).map(Arc::new)
    }

    fn developed(adjustments: &Adjustments) -> Development {
        Development::new(adjustments, table)
    }

    /// The left of a photo, which it makes darker.
    fn left(to: f64) -> Mask {
        Mask {
            gradient: Some(MaskGradient { from: [to - 0.1, 0.0], to: [to, 0.0] }),
            adjustments: MaskAdjustments { exposure: -2.0, clarity: 20.0, ..MaskAdjustments::default() },
            ..Mask::default()
        }
    }

    #[test]
    fn a_small_picture_is_drawn_as_the_whole_one_would_be() {
        let room = room(2400, 40);
        let even = Adjustments { even_light: 80.0, exposure: 0.5, ..Adjustments::default() };
        let development = developed(&even);
        assert_eq!((development.even_light(), development.exposure()), (0.8, 0.5));
        let detail = Adjustments { texture: 10.0, clarity: -20.0, dehaze: 100.0, ..Adjustments::default() };
        assert_eq!(developed(&detail).detail(), [0.1, -0.2, 1.0]);
        let small = room.drawn(&development);
        assert_eq!((small.width, small.height), (1152, 19));
        let mut whole = room.picture().clone();
        let maps = draw::OwnMaps::of(&whole, Needs::of(&even, &[]), SPACE);
        let recipe = Recipe { adjustments: &even, space: SPACE, lut: development.lut(), masks: &[], maps: maps.maps() };
        draw::develop(&mut whole, recipe);
        for part in [1, 3, 5, 7] {
            let at = |picture: &Image| {
                let place = usize::try_from((picture.height / 2 * picture.width + picture.width * part / 8) * 4);
                picture.pixels[place.expect("a place")..][..4].to_vec()
            };
            let (small, whole) = (at(&small), at(&whole));
            assert!(small.iter().zip(&whole).all(|(one, other)| one.abs_diff(*other) < 3), "{small:?} {whole:?}");
        }
        assert_ne!(room.drawn(&developed(&Adjustments::default())), small, "each time from the photo itself");
    }

    #[test]
    fn a_histogram_counts_what_is_shown() {
        let room = room(1200, 800);
        let fullest = |histogram: &[f32]| (0..BINS).filter(|bin| histogram[*bin] > 0.9).collect::<Vec<_>>();
        let plain = room.histogram(&developed(&Adjustments::default()));
        assert_eq!(plain.each_ref().map(|channel| fullest(channel)), [vec![5, 50], vec![6, 47], vec![7, 45]]);
        assert!(plain.iter().all(|channel| channel.len() == BINS));
        let white = room.histogram(&developed(&Adjustments { exposure: 5.0, ..Adjustments::default() }));
        assert_eq!(fullest(&white[0]).last(), Some(&63), "what is cut off is as high as the rest at most");
        let vignette = Vignette { amount: -100.0, ..Vignette::default() };
        let framed = room.histogram(&developed(&Adjustments { vignette, ..Adjustments::default() }));
        let between = |histogram: &[Vec<f32>; 3]| histogram[0][30..40].iter().sum::<f32>();
        assert!(between(&framed) > between(&plain) + 0.5, "{} {}", between(&framed), between(&plain));
    }

    #[test]
    fn detail_is_that_of_the_whole_photo_and_a_vignette_lies_around_what_is_left_of_it() {
        let room = room(400, 200);
        let half = PhotoEdit { crop: CropArea { width: 0.5, ..CropArea::WHOLE }, ..PhotoEdit::none() };
        let square = |adjustments: Adjustments| {
            let square = room.square(room.picture().clone(), &half, &developed(&adjustments), 200).expect("a square");
            move |x: usize, y: usize| square.pixels.as_chunks::<4>().0[y * 200 + x]
        };
        // Bright enough to see it in the dark half.
        let clarity = |clarity: f64| square(Adjustments { clarity, exposure: 2.5, ..Adjustments::default() });
        let (soft, bright) = (clarity(-100.0), clarity(0.0));
        assert!(soft(199, 100)[0] > bright(199, 100)[0] + 3, "beside what the crop took away");
        assert!(soft(10, 100)[0].abs_diff(bright(10, 100)[0]) < 2);
        let plain = square(Adjustments::default());
        let vignette = Vignette { amount: 100.0, ..Vignette::default() };
        let framed = square(Adjustments { vignette, ..Adjustments::default() });
        assert_eq!(framed(100, 100), plain(100, 100));
        assert!([(0, 0), (199, 0), (0, 199), (199, 199)].iter().all(|(x, y)| framed(*x, *y)[0] > 100));
    }

    #[test]
    fn a_mask_changes_its_part_of_the_photo_alone() {
        let room = room(1200, 400);
        let plain = Adjustments { exposure: 0.5, ..Adjustments::default() };
        let masked = |mask: &Mask| developed(&plain).masked(std::slice::from_ref(mask), &room, table);
        let at = |picture: &Image, x: usize| {
            let row = usize::try_from(picture.width * (picture.height / 2)).expect("a place");
            picture.pixels.as_chunks::<4>().0[row + x][0]
        };
        let (before, after) = (room.drawn(&developed(&plain)), room.drawn(&masked(&left(0.8))));
        assert!(at(&after, 600) < at(&before, 600) - 40 && at(&after, 1100) == at(&before, 1100));
        assert_ne!(room.histogram(&masked(&left(0.8))), room.histogram(&developed(&plain)));

        let bright = Mask { brightness: Some(BrightnessRange { low: 60.0, high: 100.0 }), ..left(0.8) };
        let sky = room.drawn(&masked(&bright));
        assert_eq!((at(&sky, 700), at(&sky, 100)), (at(&after, 700), at(&before, 100)));

        let none = Mask { adjustments: MaskAdjustments::default(), ..left(0.8) };
        assert_eq!(room.drawn(&masked(&none)), before);
    }

    #[test]
    fn where_a_mask_is_is_worked_out_again_only_when_that_changes() {
        let coverages = Coverages::new((120, 80));
        let first = coverages.of(&left(0.5));
        let brightness = Some(BrightnessRange { low: 60.0, high: 100.0 });
        let changed = Mask { brightness, adjustments: MaskAdjustments::default(), ..left(0.5) };
        assert!(Arc::ptr_eq(&first, &coverages.of(&changed)));
        let inverted = coverages.of(&Mask { inverted: true, ..left(0.5) });
        assert_ne!(first, inverted);
        // One that is used stays, whatever else is looked at.
        for step in 0..40 {
            assert_ne!(coverages.of(&left(0.6 + f64::from(step) / 100.0)), first);
            assert!(Arc::ptr_eq(&first, &coverages.of(&left(0.5))));
        }
        assert!(!Arc::ptr_eq(&inverted, &coverages.of(&Mask { inverted: true, ..left(0.5) })));
    }

    #[test]
    fn a_mask_is_drawn_without_the_look_the_photo_cannot_have_either() {
        let look = Look { name: "Film".to_owned(), lut: Some("0".repeat(64)), strength: 100.0 };
        let missing = Adjustments { look: Some(look), exposure: 1.0, ..Adjustments::default() };
        let known = Adjustments { look: None, ..missing.clone() };
        let room = room(40, 40);
        let drawn = |adjustments: &Adjustments| {
            let development = developed(adjustments).masked(&[left(0.5)], &room, table);
            (room.drawn(&development), development.complete)
        };
        assert_eq!((drawn(&missing).0, drawn(&missing).1), (drawn(&known).0, false));
        assert!(drawn(&known).1);
        let gone = developed(&known).masked(&[left(0.5)], &room, |_| None);
        assert!(!gone.complete && room.drawn(&gone) == room.drawn(&developed(&known)));
    }

    #[test]
    fn without_its_look_all_else_is_shown() {
        let look = Look { name: "Film".to_owned(), lut: Some("0".repeat(64)), strength: 100.0 };
        let brighter = Adjustments { exposure: 1.0, ..Adjustments::default() };
        let missing = developed(&Adjustments { look: Some(look), ..brighter.clone() });
        assert!(!missing.complete && developed(&brighter).complete);
        let room = room(40, 40);
        assert_eq!(room.drawn(&missing), room.drawn(&developed(&brighter)));
    }
}
