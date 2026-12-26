//! What the Android app has Rust compute, so that it finds the numbers of the server and the desktop app. Kotlin calls it
//! through `elea.engine.Native`.
//!
//! Pixels are RGBA with 8 bits each and come as some rows of a photo, for an app gets little memory for arrays.

mod codes;
mod colour;
mod export;
mod held;
mod history;
mod looks;
mod masks;

use std::iter;
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use elea_color::{
    BrightnessMap, BrightnessSurvey, Corners, Cube, DetailMap, DetailSurvey, GrainPattern, LightMap, Lut, Maps,
    MaskLayer, Needs, Space, Survey, built_in_look_keys,
};
use elea_editing::FittingProblem;
use elea_editing::draw::{self, Recipe};
use elea_protocol::{Adjustments, Mask};
use half::f16;
use jni::Env;
use jni::objects::{JByteArray, JFloatArray, JString};
use jni::sys::{jboolean, jdouble, jint, jlong};

use export::exported;
use held::Held;
use masks::PLACES;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Java(#[from] jni::errors::Error),
    #[error("no such rows of a photo")]
    Rows,
    #[error("no such setting")]
    Setting,
    #[error("no such look")]
    Look,
    #[error("no such edit")]
    Edit,
    #[error("no such history")]
    History,
    #[error("no such mask")]
    Mask,
    #[error("it was closed")]
    Closed,
}

/// What a photo has where, which is known once all of it was seen.
struct Seen<S, M> {
    survey: Mutex<Option<S>>,
    map: OnceLock<M>,
    finish: fn(S) -> M,
}

/// Where a photo is how bright, for evening out its light.
type Light = Seen<Survey, LightMap>;
/// For its texture, its clarity and its haze.
type Detail = Seen<DetailSurvey, DetailMap>;
/// For the brightness ranges of its masks.
type Brightness = Seen<BrightnessSurvey, BrightnessMap>;

/// Light and colour, ready to be drawn with.
struct Development {
    adjustments: Adjustments,
    space: Space,
    lut: Lut,
    masks: Vec<MaskLayer>,
    needs: Needs,
    light: Option<Arc<Light>>,
    detail: Option<Arc<Detail>>,
    brightness: Option<Arc<Brightness>>,
}

/// The vignette of a picture of this size.
struct Vignette {
    corners: Corners,
    full: (u32, u32),
}

/// The grain of a picture of this size.
struct Grain {
    pattern: GrainPattern,
    full: (u32, u32),
}

/// That of an imported look, under its SHA-256.
struct Table {
    name: String,
    cube: Arc<Cube>,
}

static LIGHTS: Held<Light> = Held::new();
static DETAILS: Held<Detail> = Held::new();
static BRIGHTNESSES: Held<Brightness> = Held::new();
static TABLES: Held<Table> = Held::new();
static DEVELOPMENTS: Held<Development> = Held::new();
static VIGNETTES: Held<Vignette> = Held::new();
static GRAINS: Held<Grain> = Held::new();

impl<S, M> Seen<S, M> {
    fn new(survey: S, finish: fn(S) -> M) -> Self {
        Self { survey: Mutex::new(Some(survey)), map: OnceLock::new(), finish }
    }

    fn look(&self, at: impl FnOnce(&mut S)) -> Result<(), Error> {
        let mut survey = self.survey.lock().unwrap_or_else(PoisonError::into_inner);
        at(survey.as_mut().ok_or(Error::Closed)?);
        Ok(())
    }

    /// The first call ends the survey.
    fn map(&self) -> Result<&M, Error> {
        // Whoever else asks meanwhile waits for the map.
        let mut survey = self.survey.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(survey) = survey.take() {
            return Ok(self.map.get_or_init(|| (self.finish)(survey)));
        }
        self.map.get().ok_or(Error::Closed)
    }
}

impl Development {
    /// The maps it was given, as far as it needs them.
    fn maps(&self) -> Result<Maps<'_>, Error> {
        let Needs { light, detail, brightness, .. } = self.needs;
        Ok(Maps {
            light: self.light.as_ref().filter(|_| light).map(|light| light.map()).transpose()?,
            detail: self.detail.as_ref().filter(|_| detail).map(|detail| detail.map()).transpose()?,
            brightness: self.brightness.as_ref().filter(|_| brightness).map(|map| map.map()).transpose()?,
        })
    }
}

/// None at all when these are no adjustments this version can read.
fn needs(adjustments: &str) -> Needs {
    Needs::of(&serde_json::from_str(adjustments).unwrap_or_default(), &[])
}

/// The table under a SHA-256, if that is what is `held`.
fn table_named(name: &str, held: jlong) -> Result<Arc<Cube>, FittingProblem> {
    let table = TABLES.get(held).ok().filter(|table| table.name == name).ok_or(FittingProblem::Offline)?;
    Ok(Arc::clone(&table.cube))
}

/// The table the look of `adjustments` needs, if it needs one.
fn table_for(adjustments: &Adjustments, held: jlong) -> Result<Option<Arc<Cube>>, FittingProblem> {
    let name = adjustments.look.as_ref().and_then(|look| look.lut.as_ref());
    name.map(|name| table_named(name, held)).transpose()
}

/// Rows of a photo that Kotlin has the pixels of.
struct Rows {
    first: usize,
    full: (u32, u32),
    bytes: usize,
}

impl Rows {
    fn new(rows: Range<jint>, width: jint, height: jint) -> Result<Self, Error> {
        let positive = |number: jint| u32::try_from(number).ok().filter(|number| *number > 0).ok_or(Error::Rows);
        let full = (positive(width)?, positive(height)?);
        if rows.start < 0 || rows.end > height {
            return Err(Error::Rows);
        }
        let count = positive(rows.end.saturating_sub(rows.start))?;
        let bytes = (full.0 as usize).checked_mul(count as usize * 4).ok_or(Error::Rows)?;
        Ok(Self { first: usize::try_from(rows.start).map_err(|_| Error::Rows)?, full, bytes })
    }

    /// The array may be longer.
    fn read(&self, env: &mut Env, pixels: &JByteArray) -> Result<Vec<u8>, Error> {
        if pixels.len(env)? < self.bytes {
            return Err(Error::Rows);
        }
        let mut bytes = vec![0_u8; self.bytes];
        pixels.get_region(env, 0, bytemuck::cast_slice_mut(&mut bytes))?;
        Ok(bytes)
    }
}

/// Texels as four halves each, in rows of `width` that are filled up to the end of the last.
fn texture(texels: impl Iterator<Item = [f32; 4]>, width: usize) -> Vec<u8> {
    let mut halves: Vec<f16> = texels.flatten().map(f16::from_f32).collect();
    halves.resize(halves.len().next_multiple_of(width * 4), f16::ONE);
    halves.into_iter().flat_map(f16::to_ne_bytes).collect()
}

const fn opaque([red, green, blue]: [f32; 3]) -> [f32; 4] {
    [red, green, blue, 1.0]
}

const fn space(is_display_p3: jboolean) -> Space {
    if is_display_p3 { Space::DisplayP3 } else { Space::Srgb }
}

exported! { "elea.engine.Native"
    /// Begins to look at a photo of this size.
    fn light<'local>(_env, width: jint, height: jint, is_display_p3: jboolean) -> jlong {
        let Rows { full, .. } = Rows::new(0..height, width, height)?;
        Ok(LIGHTS.keep(Light::new(Survey::new(full, space(is_display_p3)), Survey::map)))
    }

    /// Its next rows, from the first to the last.
    fn survey<'local>(
        env,
        light: jlong,
        pixels: JByteArray<'local>,
        row: jint,
        rows: jint,
        width: jint,
        height: jint,
    ) -> () {
        let bytes = Rows::new(row..row.saturating_add(rows), width, height)?.read(env, &pixels)?;
        LIGHTS.get(light)?.look(|survey| draw::survey(survey, &bytes))
    }

    /// How many cells the map of a photo has across, once it is known whole.
    fn map_width<'local>(_env, light: jlong) -> jint {
        jint::try_from(LIGHTS.get(light)?.map()?.size().0).map_err(|_| Error::Rows)
    }

    /// The map as a texture.
    fn map<'local>(env, light: jlong) -> JByteArray<'local> {
        let light = LIGHTS.get(light)?;
        let map = light.map()?;
        Ok(env.byte_array_from_slice(&texture(map.cells().iter().copied().map(opaque), map.size().0))?)
    }

    fn close_light<'local>(_env, light: jlong) -> () {
        LIGHTS.close(light);
        Ok(())
    }

    /// Begins to look at how bright a photo of this size is around each place.
    fn brightness<'local>(_env, width: jint, height: jint, is_display_p3: jboolean) -> jlong {
        let Rows { full, .. } = Rows::new(0..height, width, height)?;
        let survey = BrightnessSurvey::new(full, space(is_display_p3));
        Ok(BRIGHTNESSES.keep(Brightness::new(survey, BrightnessSurvey::map)))
    }

    /// Its next rows, from the first to the last.
    fn survey_brightness<'local>(
        env,
        brightness: jlong,
        pixels: JByteArray<'local>,
        row: jint,
        rows: jint,
        width: jint,
        height: jint,
    ) -> () {
        let bytes = Rows::new(row..row.saturating_add(rows), width, height)?.read(env, &pixels)?;
        BRIGHTNESSES.get(brightness)?.look(|survey| draw::survey_brightness(survey, &bytes))
    }

    /// How many cells its map has across, once it is known whole.
    fn brightness_width<'local>(_env, brightness: jlong) -> jint {
        jint::try_from(BRIGHTNESSES.get(brightness)?.map()?.size().0).map_err(|_| Error::Rows)
    }

    /// The map as a texture.
    fn brightness_map<'local>(env, brightness: jlong) -> JByteArray<'local> {
        let brightness = BRIGHTNESSES.get(brightness)?;
        let map = brightness.map()?;
        let texels = map.cells().iter().map(|[slope, offset]| opaque([*slope, *offset, 0.0]));
        Ok(env.byte_array_from_slice(&texture(texels, map.size().0))?)
    }

    fn close_brightness<'local>(_env, brightness: jlong) -> () {
        BRIGHTNESSES.close(brightness);
        Ok(())
    }

    /// Begins to look at the detail of a photo of this size.
    fn detail<'local>(_env, width: jint, height: jint, is_display_p3: jboolean) -> jlong {
        let Rows { full, .. } = Rows::new(0..height, width, height)?;
        Ok(DETAILS.keep(Detail::new(DetailSurvey::new(full, space(is_display_p3)), DetailSurvey::map)))
    }

    /// Its next rows, from the first to the last.
    fn survey_detail<'local>(
        env,
        detail: jlong,
        pixels: JByteArray<'local>,
        row: jint,
        rows: jint,
        width: jint,
        height: jint,
    ) -> () {
        let bytes = Rows::new(row..row.saturating_add(rows), width, height)?.read(env, &pixels)?;
        DETAILS.get(detail)?.look(|survey| draw::survey_detail(survey, &bytes))
    }

    /// How many cells the map of areas has across, once it is known whole.
    fn areas_width<'local>(_env, detail: jlong) -> jint {
        jint::try_from(DETAILS.get(detail)?.map()?.size().0).map_err(|_| Error::Rows)
    }

    /// The map of areas as a texture.
    fn areas<'local>(env, detail: jlong) -> JByteArray<'local> {
        let detail = DETAILS.get(detail)?;
        let map = detail.map()?;
        Ok(env.byte_array_from_slice(&texture(map.cells().iter().copied(), map.size().0))?)
    }

    /// How many cells the finer map has across.
    fn fine_width<'local>(_env, detail: jlong) -> jint {
        jint::try_from(DETAILS.get(detail)?.map()?.fine().size.0).map_err(|_| Error::Rows)
    }

    /// The finer map as RGBA with 8 bits each: texture is red and skin green.
    fn fine<'local>(env, detail: jlong) -> JByteArray<'local> {
        let detail = DETAILS.get(detail)?;
        let cells = &detail.map()?.fine().cells;
        let bytes: Vec<u8> = cells.iter().flat_map(|[texture, skin]| [*texture, *skin, 0, u8::MAX]).collect();
        Ok(env.byte_array_from_slice(&bytes)?)
    }

    /// The light in the haze, red, green and blue, and how many stops the photo gets darker without it.
    fn haze<'local>(env, detail: jlong) -> JFloatArray<'local> {
        let ([red, green, blue], lost) = DETAILS.get(detail)?.map()?.haze();
        let haze = env.new_float_array(4)?;
        haze.set_region(env, 0, &[red, green, blue, lost])?;
        Ok(haze)
    }

    fn close_detail<'local>(_env, detail: jlong) -> () {
        DETAILS.close(detail);
        Ok(())
    }

    /// Whether light is evened out, for which a photo has to be looked at first.
    fn needs_light<'local>(env, adjustments: JString<'local>) -> jboolean {
        Ok(needs(&adjustments.try_to_string(env)?).light)
    }

    /// The same for its detail.
    fn needs_detail<'local>(env, adjustments: JString<'local>) -> jboolean {
        Ok(needs(&adjustments.try_to_string(env)?).detail)
    }

    /// Whether this version knows their look, and with an imported one can draw it once it has the table.
    fn knows<'local>(env, adjustments: JString<'local>) -> jboolean {
        let adjustments: Option<Adjustments> = serde_json::from_str(&adjustments.try_to_string(env)?).ok();
        Ok(adjustments.is_some_and(|adjustments| {
            adjustments.look.is_none_or(|look| look.lut.is_some() || built_in_look_keys().contains(&look.name))
        }))
    }

    /// Keeps the table of an imported look; 0 when these are not the bytes of one.
    fn look_table<'local>(env, name: JString<'local>, bytes: JByteArray<'local>) -> jlong {
        let name = name.try_to_string(env)?;
        let cube = Cube::from_bytes(&env.convert_byte_array(&bytes)?);
        Ok(cube.map_or(0, |cube| TABLES.keep(Table { name, cube: Arc::new(cube) })))
    }

    fn close_look_table<'local>(_env, table: jlong) -> () {
        TABLES.close(table);
        Ok(())
    }

    /// The SHA-256 of the table the look in these needs; null when it needs none.
    fn table_name<'local>(env, adjustments: JString<'local>) -> JString<'local> {
        let adjustments: Option<Adjustments> = serde_json::from_str(&adjustments.try_to_string(env)?).ok();
        match adjustments.and_then(|adjustments| adjustments.look?.lut) {
            Some(name) => Ok(env.new_string(name)?),
            None => Ok(JString::null()),
        }
    }

    /// 0 with a look or a form of settings this version does not know, and without the `table` the look needs. `light`
    /// and `detail` are 0 without a survey, which leaves what goes by it as it is. With `places`, which is 0 for none, come
    /// the masks of the photo, and `brightness` where they have ranges.
    fn development<'local>(
        env,
        adjustments: JString<'local>,
        is_display_p3: jboolean,
        size: jint,
        light: jlong,
        detail: jlong,
        table: jlong,
        masks: JString<'local>,
        places: jlong,
        brightness: jlong,
    ) -> jlong {
        let Ok(adjustments) = serde_json::from_str(&adjustments.try_to_string(env)?) else { return Ok(0) };
        let Ok(cube) = table_for(&adjustments, table) else { return Ok(0) };
        let size = usize::try_from(size).ok().filter(|size| (2..=Lut::SIZE).contains(size)).ok_or(Error::Rows)?;
        let space = space(is_display_p3);
        let light = if light == 0 { None } else { Some(LIGHTS.get(light)?) };
        let detail = if detail == 0 { None } else { Some(DETAILS.get(detail)?) };
        let brightness = if brightness == 0 { None } else { Some(BRIGHTNESSES.get(brightness)?) };
        let Some(lut) = draw::lut(&adjustments, cube, space, size) else { return Ok(0) };
        let masks: Vec<Mask> = if places == 0 { Vec::new() } else { masks::read(env, &masks)? };
        let needs = Needs::of(&adjustments, &masks);
        let layers = if masks.is_empty() {
            Some(Vec::new())
        } else {
            PLACES.get(places)?.layers(&masks, &adjustments, space, size, table)
        };
        let Some(masks) = layers else { return Ok(0) };
        Ok(DEVELOPMENTS.keep(Development { adjustments, space, lut, masks, needs, light, detail, brightness }))
    }

    /// Changes rows of the photo in place.
    fn develop<'local>(
        env,
        development: jlong,
        pixels: JByteArray<'local>,
        row: jint,
        rows: jint,
        width: jint,
        height: jint,
    ) -> () {
        let rows = Rows::new(row..row.saturating_add(rows), width, height)?;
        let mut bytes = rows.read(env, &pixels)?;
        let development = DEVELOPMENTS.get(development)?;
        let Development { adjustments, space, lut, masks, .. } = &*development;
        let recipe = Recipe { adjustments, space: *space, lut, masks, maps: development.maps()? };
        draw::develop_rows(&mut bytes, rows.first, rows.full, recipe);
        pixels.set_region(env, 0, bytemuck::cast_slice(&bytes))?;
        Ok(())
    }

    /// A table as a texture, that of the photo for 0 and then those of the masks that change something: the places along a
    /// side, then the colours.
    fn table<'local>(env, development: jlong, index: jint, width: jint) -> JByteArray<'local> {
        let width = usize::try_from(width).ok().filter(|width| *width > 0).ok_or(Error::Rows)?;
        let development = DEVELOPMENTS.get(development)?;
        let mut luts = iter::once(&development.lut).chain(development.masks.iter().map(MaskLayer::lut));
        let lut = usize::try_from(index).ok().and_then(|index| luts.nth(index)).ok_or(Error::Mask)?;
        #[expect(clippy::cast_possible_truncation, reason = "halves are less exact still")]
        let shaper = lut.shaper().iter().map(|place| [*place as f32; 3]);
        let texels = shaper.chain(lut.values().iter().copied()).map(opaque);
        Ok(env.byte_array_from_slice(&texture(texels, width))?)
    }

    fn close_development<'local>(_env, development: jlong) -> () {
        DEVELOPMENTS.close(development);
        Ok(())
    }

    /// The vignette in these for what the crop leaves of a photo, in this size; 0 without one.
    fn vignette<'local>(env, adjustments: JString<'local>, width: jint, height: jint) -> jlong {
        let Rows { full, .. } = Rows::new(0..height, width, height)?;
        let adjustments: Adjustments = serde_json::from_str(&adjustments.try_to_string(env)?).unwrap_or_default();
        let corners = Corners::new(&adjustments.vignette, full);
        Ok(corners.map_or(0, |corners| VIGNETTES.keep(Vignette { corners, full })))
    }

    /// Changes rows of the picture in place.
    fn draw_vignette<'local>(
        env,
        vignette: jlong,
        pixels: JByteArray<'local>,
        row: jint,
        rows: jint,
        width: jint,
        height: jint,
    ) -> () {
        let rows = Rows::new(row..row.saturating_add(rows), width, height)?;
        let vignette = VIGNETTES.get(vignette)?;
        if rows.full != vignette.full {
            return Err(Error::Rows);
        }
        let mut bytes = rows.read(env, &pixels)?;
        vignette.corners.apply_8(&mut bytes, 4, rows.first * rows.full.0 as usize);
        pixels.set_region(env, 0, bytemuck::cast_slice(&bytes))?;
        Ok(())
    }

    /// How much of each pixel it takes, in 255 steps.
    fn veil<'local>(env, vignette: jlong) -> JByteArray<'local> {
        Ok(env.byte_array_from_slice(&VIGNETTES.get(vignette)?.corners.veil())?)
    }

    fn close_vignette<'local>(_env, vignette: jlong) -> () {
        VIGNETTES.close(vignette);
        Ok(())
    }

    /// The grain in these for what the crop leaves of a photo, in this size; 0 without any. Its amount does not matter.
    fn grain<'local>(env, adjustments: JString<'local>, width: jint, height: jint) -> jlong {
        let Rows { full, .. } = Rows::new(0..height, width, height)?;
        let adjustments: Adjustments = serde_json::from_str(&adjustments.try_to_string(env)?).unwrap_or_default();
        let pattern = GrainPattern::new(&adjustments.grain, full);
        Ok(pattern.map_or(0, |pattern| GRAINS.keep(Grain { pattern, full })))
    }

    /// Lays so much of it over rows of the picture in place.
    fn draw_grain<'local>(
        env,
        grain: jlong,
        amount: jdouble,
        pixels: JByteArray<'local>,
        row: jint,
        rows: jint,
        width: jint,
        height: jint,
    ) -> () {
        let rows = Rows::new(row..row.saturating_add(rows), width, height)?;
        let grain = GRAINS.get(grain)?;
        if rows.full != grain.full {
            return Err(Error::Rows);
        }
        let mut bytes = rows.read(env, &pixels)?;
        grain.pattern.apply_8(amount, &mut bytes, 4, rows.first * rows.full.0 as usize);
        pixels.set_region(env, 0, bytemuck::cast_slice(&bytes))?;
        Ok(())
    }

    /// The pattern as RGBA with 8 bits each.
    fn grain_texels<'local>(env, grain: jlong) -> JByteArray<'local> {
        Ok(env.byte_array_from_slice(GRAINS.get(grain)?.pattern.texels())?)
    }

    fn close_grain<'local>(_env, grain: jlong) -> () {
        GRAINS.close(grain);
        Ok(())
    }
}

#[cfg(debug_assertions)]
exported! { "elea.engine.Panics"
    /// For the test of what Kotlin gets then.
    ///
    /// # Panics
    /// Always.
    fn panic<'local>(_env) -> () {
        panic!("on purpose")
    }
}
