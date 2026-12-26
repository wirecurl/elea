//! Masks of a photo while they are made. Kotlin keeps them as the server has them, and asks here where they lie and what
//! becomes of them when they are dragged and painted.

use std::sync::Arc;

use elea_color::{Coverage, Lut, MaskLayer, Space};
use elea_editing::masks::{self, GradientEnd, MaskMap, Radius};
use elea_editing::stroke::{Brush, room_in};
use elea_editing::{Coverages, Recent, draw};
use elea_protocol::{Adjustments, BrushStroke, MAX_MASKS, Mask, MaskGradient, PhotoEdit};
use jni::Env;
use jni::objects::{JByteArray, JDoubleArray, JString};
use jni::sys::{jboolean, jdouble, jint, jlong};
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::colour::text;
use crate::export::exported;
use crate::held::Held;
use crate::{BRIGHTNESSES, Error, Rows, table_for};

/// The corners an ellipse is drawn with.
const CORNERS: u8 = 72;

/// What is worked out of the masks of one photo.
pub(crate) struct Places {
    coverages: Coverages,
    tables: Recent<(Adjustments, Space, usize), Lut>,
}

pub(crate) static PLACES: Held<Places> = Held::new();

impl Places {
    /// Those of `masks` that change something, on a photo with the light and colour `photo`; `None` without the `table`
    /// the look of that needs.
    pub fn layers(
        &self,
        masks: &[Mask],
        photo: &Adjustments,
        space: Space,
        size: usize,
        table: jlong,
    ) -> Option<Vec<MaskLayer>> {
        let layer = |mask: &Mask| {
            let lut = self.lut(&mask.adjustments.on(photo), space, size, table)?;
            Some(MaskLayer::new(mask, photo, lut, self.coverages.of(mask)))
        };
        masks.iter().filter(|mask| !mask.adjustments.is_neutral()).map(layer).collect()
    }

    fn lut(&self, adjustments: &Adjustments, space: Space, size: usize, table: jlong) -> Option<Arc<Lut>> {
        let make = |adjustments: &Adjustments| {
            let cube = table_for(adjustments, table).map_err(|_| ())?;
            draw::lut(adjustments, cube, space, size).ok_or(())
        };
        // The finest are asked for once a finger has let go, and are large.
        if size == Lut::SIZE {
            return make(adjustments).ok().map(Arc::new);
        }
        self.tables.get((adjustments.clone(), space, size), |(adjustments, ..)| make(adjustments)).ok()
    }
}

/// A mask or some, which Kotlin has checked.
pub(crate) fn read<T: DeserializeOwned>(env: &Env, sent: &JString) -> Result<T, Error> {
    serde_json::from_str(&text(env, sent)?).map_err(|_| Error::Mask)
}

fn written<'local>(env: &mut Env<'local>, mask: &Mask) -> Result<JString<'local>, Error> {
    Ok(env.new_string(json!(mask).to_string())?)
}

fn numbers<'local>(env: &mut Env<'local>, points: &[[f64; 2]]) -> Result<JDoubleArray<'local>, Error> {
    let array = env.new_double_array(points.len() * 2)?;
    array.set_region(env, 0, points.as_flattened())?;
    Ok(array)
}

fn cells<'local>(env: &mut Env<'local>, coverage: &Coverage) -> Result<JByteArray<'local>, Error> {
    Ok(env.byte_array_from_slice(coverage.cells())?)
}

/// The shape of a mask in the frame of the crop: its middle and the points it is dragged by, then its lines. Of a
/// gradient those points are its two ends, and there is a line across through each of the three; of a circle they are its
/// left, right, lower and upper side, and there are its outline and the one within which all of it is.
fn outline(mask: &Mask, map: &MaskMap, reach: f64) -> Vec<[f64; 2]> {
    let Some(middle) = masks::middle_of(mask) else { return Vec::new() };
    let mut points = vec![middle];
    if let Some(MaskGradient { from, to }) = mask.gradient {
        points.extend([from, to]);
    }
    if let Some(circle) = &mask.circle {
        points.extend([[-1.0, 0.0], [1.0, 0.0], [0.0, 1.0], [0.0, -1.0]].map(|[x, y]| masks::on_circle(circle, x, y)));
        for part in [1.0, 1.0 - circle.feather / 100.0] {
            points.extend((0..CORNERS).map(|corner| {
                let (sin, cos) = (f64::from(corner) / f64::from(CORNERS) * std::f64::consts::TAU).sin_cos();
                masks::on_circle(circle, part * cos, part * sin)
            }));
        }
    }
    let mut seen: Vec<_> = points.iter().map(|point| map.to_frame(*point)).collect();
    if let Some(gradient) = &mask.gradient {
        seen.extend(points.iter().flat_map(|point| map.line_across(gradient, *point, reach)));
    }
    seen
}

exported! { "elea.engine.Native"
    /// A gradient or a circle in the middle of what an edit leaves of a photo of this size.
    fn new_mask<'local>(
        env,
        is_circle: jboolean,
        geometry: JString<'local>,
        width: jint,
        height: jint,
    ) -> JString<'local> {
        let size = Rows::new(0..height, width, height)?.full;
        let edit: PhotoEdit = read(env, &geometry)?;
        let mask = if is_circle { masks::new_circle(&edit, size) } else { masks::new_gradient(&edit, size) };
        written(env, &mask)
    }

    /// With what `elea.engine.MaskGrip` counts as `grip` at another place.
    fn dragged_mask<'local>(env, mask: JString<'local>, grip: jint, x: jdouble, y: jdouble) -> JString<'local> {
        let (mask, place) = (read(env, &mask)?, [x, y]);
        let mask = match grip {
            0 => masks::moved_to(mask, place),
            1 => masks::with_end(mask, GradientEnd::From, place),
            2 => masks::with_end(mask, GradientEnd::To, place),
            3 => masks::with_radius(mask, Radius::Width, place),
            4 => masks::with_radius(mask, Radius::Height, place),
            5 => masks::resized_to(mask, place),
            6 => masks::turned_to(mask, place),
            _ => return Err(Error::Mask),
        };
        written(env, &mask)
    }

    fn turned_mask<'local>(env, mask: JString<'local>, degrees: jdouble) -> JString<'local> {
        let mask = masks::turned_by(read(env, &mask)?, degrees);
        written(env, &mask)
    }

    /// As [`outline`], the lines of a gradient `reach` pixels long to either side.
    fn mask_outline<'local>(
        env,
        mask: JString<'local>,
        geometry: JString<'local>,
        width: jint,
        height: jint,
        reach: jdouble,
    ) -> JDoubleArray<'local> {
        let (mask, edit): (Mask, PhotoEdit) = (read(env, &mask)?, read(env, &geometry)?);
        numbers(env, &outline(&mask, &MaskMap::of(&edit, width.into(), height.into()), reach))
    }

    /// The point on the edge of a circle on the way from its middle to a place.
    fn mask_edge<'local>(env, mask: JString<'local>, x: jdouble, y: jdouble) -> JDoubleArray<'local> {
        let mask: Mask = read(env, &mask)?;
        let circle = mask.circle.ok_or(Error::Mask)?;
        numbers(env, &[masks::edge_towards(&circle, [x, y])])
    }

    /// The radius of a brush in a photo whose longer side has `long` pixels on the screen.
    fn brush_radius<'local>(_env, size: jdouble, long: jdouble) -> jdouble {
        Ok(Brush { size, ..Brush::default() }.radius_on(long))
    }

    /// How many points a further stroke of the mask at `index` may have.
    fn stroke_room<'local>(env, masks: JString<'local>, index: jint) -> jint {
        let masks: Vec<Mask> = read(env, &masks)?;
        let index = usize::try_from(index).map_err(|_| Error::Mask)?;
        jint::try_from(room_in(&masks, index)).map_err(|_| Error::Mask)
    }

    /// The stroke that goes where a finger went, whose places are two numbers each; null without any.
    fn stroke_along<'local>(
        env,
        path: JDoubleArray<'local>,
        radius: jdouble,
        softness: jdouble,
        erases: jboolean,
        most: jint,
    ) -> JString<'local> {
        let mut places = vec![[0.0; 2]; path.len(env)? / 2];
        path.get_region(env, 0, places.as_flattened_mut())?;
        let brush = Brush { softness, erases, ..Brush::default() };
        match brush.stroke_along(&places, radius, usize::try_from(most).unwrap_or(0)) {
            Some(stroke) => Ok(env.new_string(json!(stroke).to_string())?),
            None => Ok(JString::null()),
        }
    }

    /// Keeps what is worked out of the masks of a photo of this size.
    fn mask_places<'local>(_env, width: jint, height: jint) -> jlong {
        let full = Rows::new(0..height, width, height)?.full;
        Ok(PLACES.keep(Places { coverages: Coverages::new(full), tables: Recent::new(MAX_MASKS + 1) }))
    }

    fn close_mask_places<'local>(_env, places: jlong) -> () {
        PLACES.close(places);
        Ok(())
    }

    /// How many cells there are across, which is the same for all masks.
    fn coverage_width<'local>(_env, places: jlong) -> jint {
        let empty = Mask::default();
        jint::try_from(PLACES.get(places)?.coverages.of(&empty).size().0).map_err(|_| Error::Rows)
    }

    /// How much of a mask is in each cell, in 255 steps, without its brightness range.
    fn coverage<'local>(env, places: jlong, mask: JString<'local>) -> JByteArray<'local> {
        let mask = read(env, &mask)?;
        cells(env, &PLACES.get(places)?.coverages.of(&mask))
    }

    /// The same with its brightness range, for which `brightness` is a map or 0 while there is none, and with a `stroke`
    /// that is being drawn, or null.
    fn mask_area<'local>(
        env,
        places: jlong,
        mask: JString<'local>,
        stroke: JString<'local>,
        brightness: jlong,
    ) -> JByteArray<'local> {
        let mask: Mask = read(env, &mask)?;
        let places = PLACES.get(places)?;
        let mut area = if stroke.is_null() {
            Coverage::clone(&places.coverages.of(&mask))
        } else {
            places.coverages.with_stroke(&mask, &read::<BrushStroke>(env, &stroke)?)
        };
        if let Some(range) = mask.brightness.filter(|_| brightness != 0) {
            area = area.within(range, BRIGHTNESSES.get(brightness)?.map()?);
        }
        cells(env, &area)
    }
}
