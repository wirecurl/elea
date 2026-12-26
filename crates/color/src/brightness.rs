//! How bright a photo is around each place, for the brightness ranges of masks.
//!
//! Judged by each pixel, a range would leave out every dark twig in front of a bright sky and leave specks where it
//! ends. So a place is as bright as the brightest thing right around it. What follows from the light of a pixel by the
//! coefficients of a guided filter (He and Sun, "Fast Guided Filter") has the edges of the photo itself in every size, so
//! that nothing shines around a roof.
#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "f32 holds more than a photo does, and parts of 1 are not negative"
)]

use elea_protocol::{BrightnessRange, MAX_AMOUNT};

use crate::grid::{
    Means, cells_of, dot, guided, light_of_8, light_of_16, luminance_of, row_of, sides, smooth, softened, spread,
};
use crate::space::Space;

/// The longer side of the map, which that of a [`Coverage`](crate::Coverage) has, too.
pub const SIDE: usize = 1024;
/// How far around a place its brightest thing is looked for, and how far edges count, as parts of the longer side.
const AROUND: usize = 256;
const EDGES: usize = 120;
/// Differences below this, squared, are no edges.
const FLAT: f32 = 0.012;
/// Over how much a range fades beyond its ends.
const FADING: f32 = 0.2;

/// What a photo has where, for the masks of [`LocalLight`](crate::LocalLight).
#[derive(Debug, Clone, PartialEq)]
pub struct BrightnessMap {
    size: (usize, usize),
    /// The brightness of a place is the root of the light of the pixel there times the first plus the second.
    cells: Vec<[f32; 2]>,
    /// How bright each cell as a whole is.
    brightness: Vec<u8>,
}

/// Collects the pixels of a photo, row by row in pieces of any length, for its [`BrightnessMap`].
#[derive(Debug)]
pub struct BrightnessSurvey {
    luminance: [f32; 3],
    means: Means<1>,
}

impl BrightnessSurvey {
    /// For a photo of `full` pixels across and down, neither of which is 0.
    #[must_use]
    pub fn new(full: (u32, u32), space: Space) -> Self {
        let full = sides(full);
        Self { luminance: luminance_of(space), means: Means::new(full, cells_of(full, SIDE)) }
    }

    /// The next pixels of 8 bits per channel, red, green and blue in turn.
    pub fn add_8(&mut self, pixels: &[u8]) {
        light_of_8(pixels).for_each(|light| self.add(light));
    }

    /// The next pixels of 16 bits per channel in the byte order of this machine.
    pub fn add_16(&mut self, pixels: &[u8]) {
        light_of_16(pixels).for_each(|light| self.add(light));
    }

    fn add(&mut self, light: [f32; 3]) {
        self.means.add([dot(self.luminance, light)]);
    }

    /// The map, once all pixels were added.
    #[must_use]
    pub fn map(self) -> BrightnessMap {
        let size = self.means.size();
        let long = size.0.max(size.1);
        let roots: Vec<f32> = self.means.done().into_iter().map(|[light]| light.sqrt()).collect();
        let radius = (long / AROUND).max(1);
        let brightest = softened(&spread(&roots, size.0, radius), size.0, radius);
        let (slopes, offsets) = guided(&roots, &brightest, size.0, (long / EDGES).max(1), FLAT);
        let cells: Vec<_> = slopes.into_iter().zip(offsets).map(|(slope, offset)| [slope, offset]).collect();
        let bright =
            |([slope, offset], root): (&[f32; 2], &f32)| ((slope * root + offset).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let brightness = cells.iter().zip(&roots).map(bright).collect();
        BrightnessMap { size, cells, brightness }
    }
}

impl BrightnessMap {
    /// How many cells there are across and down.
    #[must_use]
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    /// The cells row by row, for drawing on a graphics card.
    #[must_use]
    pub fn cells(&self) -> &[[f32; 2]] {
        &self.cells
    }

    /// How bright each cell as a whole is, 0 to 255.
    pub(crate) fn brightness(&self) -> &[u8] {
        &self.brightness
    }

    pub(crate) fn row(&self, row: usize, rows: usize) -> Vec<[f32; 2]> {
        row_of(&self.cells, self.size, row, rows)
    }
}

/// The ends of a range, 0 to 1.
#[derive(Debug, Clone, Copy)]
pub struct Range {
    low: f32,
    high: f32,
}

impl From<BrightnessRange> for Range {
    fn from(BrightnessRange { low, high }: BrightnessRange) -> Self {
        let part = |amount: f64| (amount / MAX_AMOUNT) as f32;
        Self { low: part(low), high: part(high) }
    }
}

impl Range {
    /// How much is left of a mask where the photo is this bright. All of it does from black to white, whose own ends fade
    /// over nothing.
    pub fn leaves(self, brightness: f32) -> f32 {
        let brightness = brightness.clamp(0.0, 1.0);
        smooth(1.0 + (brightness - self.low) / FADING) * (1.0 - smooth((brightness - self.high) / FADING))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_whole_within_its_ends_and_fades_beyond_them() {
        let range = |low, high| Range::from(BrightnessRange { low, high });
        for brightness in [-0.1, 0.0, 0.3, 1.0, 1.2] {
            assert_eq!(range(0.0, 100.0).leaves(brightness), 1.0);
        }
        let middle = range(50.0, 70.0);
        for (brightness, left) in [(0.0, 0.0), (0.3, 0.0), (0.4, 0.5), (0.5, 1.0), (0.7, 1.0), (0.8, 0.5), (0.9, 0.0)] {
            assert!((middle.leaves(brightness) - left).abs() < 1e-5, "{brightness}");
        }
    }
}
