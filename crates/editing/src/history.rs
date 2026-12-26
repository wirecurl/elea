//! What a photo went through, in words and as states to go back to: every edit that was ever saved, and the steps in the
//! editor.

use std::sync::Arc;

use elea_color::Lut;
use elea_protocol::{Adjustments, CropArea, EditStyle, Mask, Perspective, PhotoEdit};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::colour::{Channel, Colour, Setting};
use crate::draft::{Draft, Size, as_seen};
use crate::editor::whole;
use crate::masks::{MASK_SETTINGS, MaskName, mask_amount, mask_name};
use crate::settings::is_near;
use crate::{Darkroom, Development, Image, Settings, SizeMismatch};

/// How far the numbers of one crop may be apart: every client adds them up in its own way.
const NEAR: f64 = 1e-6;
/// The ratios a crop is named by, and how far one in whole pixels may be off.
const RATIOS: [(u8, u8); 4] = [(1, 1), (4, 3), (3, 2), (16, 9)];
const NEAR_RATIO: f64 = 0.005;
/// So many phrases say what a change was about; more would only be long.
const PHRASES: usize = 2;
const AMOUNTS: [Setting; 16] = [
    Setting::Exposure,
    Setting::Contrast,
    Setting::Highlights,
    Setting::Shadows,
    Setting::Whites,
    Setting::Blacks,
    Setting::EvenLight,
    Setting::Temperature,
    Setting::Tint,
    Setting::Vibrance,
    Setting::Saturation,
    Setting::Texture,
    Setting::Clarity,
    Setting::Dehaze,
    Setting::Vignette,
    Setting::Grain,
];

/// A state a photo was in.
#[derive(Debug, Clone)]
pub struct Stage {
    pub(crate) geometry: PhotoEdit,
    pub(crate) colour: Colour,
    pub(crate) masks: Vec<Mask>,
    /// Whether this version knows all that shows; otherwise nobody can go back to it here.
    pub is_known: bool,
}

/// What a change did, in the few phrases that say most of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Words {
    pub phrases: Vec<Phrase>,
    /// How many more there would be.
    pub more: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phrase {
    Nothing,
    /// Something only a later version knows.
    Unknown,
    Reset,
    Undone,
    /// The edit came from a duplicate that was merged into the photo.
    TakenOver,
    /// Light and colour of another photo.
    Copied,
    CopiedStyle(StyleWords),
    /// Back to the version saved at that second since 1970.
    Back(i64),
    Mirrored,
    Turned,
    /// By degrees.
    Straightened(f64),
    StraightenedNot,
    /// As the photo shows it, never neutral.
    Perspective(Perspective),
    PerspectiveNot,
    Cropped,
    /// To a ratio, such as 4 to 3, upright 3 to 4.
    CroppedTo(u8, u8),
    CroppedNot,
    Style(StyleWords),
    /// A preset by its name, of which no more is known.
    Preset(String),
    StyleRemoved,
    /// The value a setting has now.
    Amount(Setting, f64),
    Curve,
    Ranges,
    Grading,
    MaskAdded(MaskName),
    MaskRemoved(MaskName),
    /// The value a setting of a mask has now.
    MaskAmount(MaskName, Setting, f64),
    /// In where it is.
    MaskChanged(MaskName),
}

/// Which style it is and how strong.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleWords {
    /// Of a preset.
    pub preset: Option<String>,
    /// The key of a built-in look or the title of an imported one.
    pub look: Option<String>,
    pub is_imported: bool,
    /// Whether light and colour are only corrected.
    pub is_correction: bool,
    /// In percent.
    pub strength: f64,
    pub exact: bool,
}

/// A saved edit of a photo.
#[derive(Debug, Clone)]
pub struct Version {
    pub id: i64,
    pub words: Words,
    pub stage: Stage,
    /// `None` when nobody knows any more.
    pub author: Option<String>,
    /// In seconds since 1970.
    pub created_at: i64,
    /// Whether it was undone since.
    pub undone: bool,
    /// What it went through before it was saved, the last of them the version, unless that was a single step.
    pub steps: Vec<(Words, Stage)>,
}

impl Stage {
    /// One that this version made, without masks.
    #[must_use]
    pub fn new(geometry: PhotoEdit, colour: Colour) -> Self {
        Self { geometry, colour, masks: Vec::new(), is_known: true }
    }

    #[must_use]
    pub fn with_masks(self, masks: Vec<Mask>) -> Self {
        Self { masks, ..self }
    }

    #[must_use]
    pub fn geometry(&self) -> &PhotoEdit {
        &self.geometry
    }

    #[must_use]
    pub fn colour(&self) -> &Colour {
        &self.colour
    }

    #[must_use]
    pub fn masks(&self) -> &[Mask] {
        &self.masks
    }

    /// The middle of the photo as a square of `side` pixels, in the state it was in. `room` is that of the photo, and
    /// `lut` makes tables as for [`Development::new`].
    pub fn tile(
        &self,
        room: &Darkroom,
        side: u32,
        lut: impl Fn(&Adjustments) -> Option<Arc<Lut>>,
    ) -> Result<Image, SizeMismatch> {
        let side = side.max(1);
        let shown = room.for_squares(&self.geometry, side);
        let development = Development::new(&self.colour.adjustments, &lut).masked(&self.masks, room, &lut);
        room.square(shown, &self.geometry, &development, side)
    }

    /// The file as it is.
    #[must_use]
    pub fn original() -> Self {
        Self::of(None)
    }

    fn of(settings: Option<&Settings>) -> Self {
        Self {
            geometry: Settings::geometry_of(settings),
            colour: Colour::of(settings),
            masks: settings.map(Settings::masks).unwrap_or_default(),
            is_known: !settings.is_some_and(Settings::is_of_a_later_version),
        }
    }

    /// As the server sent it, both missing for the file.
    fn sent(edit: Option<&Value>, style: Option<&Value>) -> Self {
        let Some(edit) = edit.filter(|edit| !edit.is_null()) else { return Self::original() };
        let is_readable = serde_json::from_value::<PhotoEdit>(edit.clone()).is_ok();
        let stage = Self::of(Settings::with_style(edit.clone(), style.cloned()).as_ref());
        Self { is_known: stage.is_known && is_readable, ..stage }
    }

    /// Whether the photo shows the same in both, by the same style.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        self.is_known == other.is_known
            && is_near(&self.geometry, &other.geometry, NEAR)
            && self.colour.adjustments == other.colour.adjustments
            && self.masks == other.masks
            && (self.is_plain() || self.colour.style == other.colour.style)
    }

    fn is_plain(&self) -> bool {
        self.is_known && self.colour.settings(None, &self.geometry).is_none() && self.masks.is_empty()
    }
}

impl Words {
    fn one(phrase: Phrase) -> Self {
        Self { phrases: vec![phrase], more: 0 }
    }

    fn of(mut phrases: Vec<Phrase>) -> Self {
        if phrases.is_empty() {
            return Self::one(Phrase::Nothing);
        }
        let more = phrases.len().saturating_sub(PHRASES);
        phrases.truncate(PHRASES);
        Self { phrases, more }
    }

    /// What was changed in a photo of `size`. `name` is the preset the edit applied, which says all there is of one that
    /// keeps no style. A change of several things at once that leads to one of the `earlier` versions was a way back to
    /// it.
    pub(crate) fn of_change(
        before: &Stage,
        after: &Stage,
        size: Size,
        name: Option<&str>,
        earlier: &[Version],
    ) -> Self {
        if !after.is_known {
            return Self::one(Phrase::Unknown);
        }
        if after.is_plain() && !before.is_plain() {
            return Self::one(Phrase::Reset);
        }
        let geometry = geometry_phrases(&before.geometry, &after.geometry, size);
        if let Some(name) = name.filter(|_| after.colour.style.is_none()) {
            return Self::of([Phrase::Preset(name.to_owned())].into_iter().chain(geometry).collect());
        }
        let style = style_phrase(&before.colour, &after.colour);
        let phrases: Vec<_> = style
            .into_iter()
            .chain(geometry)
            .chain(colour_phrases(&before.colour, &after.colour))
            .chain(mask_phrases(&before.masks, &after.masks))
            .collect();
        let back = (phrases.len() > 1).then(|| earlier.iter().rfind(|version| version.stage.is_same(after))).flatten();
        back.map_or_else(|| Self::of(phrases), |version| Self::one(Phrase::Back(version.created_at)))
    }
}

/// What changed in how the photo lies and what of it is left.
fn geometry_phrases(before: &PhotoEdit, after: &PhotoEdit, size: Size) -> Vec<Phrase> {
    let mut phrases = Vec::new();
    // A crop goes along with the photo when it is turned or mirrored, which is no change of its own.
    let mut lying = Draft::of(before, size);
    let uncropped = Draft { area: CropArea::WHOLE, ..lying };
    if is_near(&uncropped.edit(size), before, NEAR) {
        lying = uncropped;
    }
    if before.mirrored != after.mirrored {
        lying = lying.mirrored();
        phrases.push(Phrase::Mirrored);
    }
    if lying.quarter_turns != after.quarter_turns {
        lying = lying.turned((after.quarter_turns + 4 - lying.quarter_turns) % 4);
        phrases.push(Phrase::Turned);
    }
    if (lying.straighten - after.straighten).abs() > NEAR {
        lying.straighten = after.straighten;
        phrases.push(if after.straighten.abs() < NEAR {
            Phrase::StraightenedNot
        } else {
            Phrase::Straightened(after.straighten)
        });
    }
    let tilt = as_seen(after.perspective.unwrap_or_default(), after.mirrored, after.quarter_turns);
    if lying.tilt() != tilt {
        lying.perspective = after.perspective.unwrap_or_default();
        phrases.push(if tilt.is_neutral() { Phrase::PerspectiveNot } else { Phrase::Perspective(tilt) });
    }
    // Straightening and a perspective narrow a crop by themselves, and going back does not widen one made by hand.
    if !is_near(&lying.edit(size), after, NEAR) {
        let is_whole = is_near(&PhotoEdit { crop: after.crop, ..PhotoEdit::none() }, &PhotoEdit::none(), NEAR);
        phrases.push(match ratio(after, size) {
            _ if is_whole => Phrase::CroppedNot,
            Some((width, height)) => Phrase::CroppedTo(width, height),
            None => Phrase::Cropped,
        });
    }
    phrases
}

/// The ratio a crop has.
fn ratio(edit: &PhotoEdit, size: Size) -> Option<(u8, u8)> {
    let (width, height) = edit.turned(whole(size.width), whole(size.height));
    let crop = edit.crop_of(width, height);
    let long = f64::from(crop.width.max(crop.height)) / f64::from(crop.width.min(crop.height));
    let is_near = |(wide, high): &(u8, u8)| (long / (f64::from(*wide) / f64::from(*high)) - 1.0).abs() < NEAR_RATIO;
    let (wide, high) = RATIOS.into_iter().find(is_near)?;
    Some(if crop.width < crop.height { (high, wide) } else { (wide, high) })
}

/// The style when it is another than before.
fn style_phrase(before: &Colour, after: &Colour) -> Option<Phrase> {
    let of = |colour: &Colour| {
        colour.found_style().map(|style| (style.adjustments, style.name, style.strength, style.exact))
    };
    let (old, new) = (of(before), of(after));
    if old == new {
        return None;
    }
    let Some(style) = after.found_style() else { return Some(Phrase::StyleRemoved) };
    // Without a style beside it nobody chose to have its look exactly.
    let exact = after.style.as_ref().is_some_and(|style| style.exact);
    Some(Phrase::Style(StyleWords { exact, ..StyleWords::of(&style) }))
}

impl StyleWords {
    fn of(style: &EditStyle) -> Self {
        let look = style.adjustments.look.as_ref();
        Self {
            preset: style.name.clone(),
            look: look.map(|look| look.name.clone()),
            is_imported: look.is_some_and(|look| look.lut.is_some()),
            is_correction: style.adjustments.is_neutral(),
            strength: style.strength,
            exact: style.exact,
        }
    }
}

/// What of light and colour the user changed by hand.
fn colour_phrases(before: &Colour, after: &Colour) -> Vec<Phrase> {
    let (old, new) = (before.own(), after.own());
    let curves = |own: &Adjustments| {
        [Channel::All, Channel::Red, Channel::Green, Channel::Blue].map(|channel| channel.points(own))
    };
    let differs = |setting: &Setting| match setting {
        // Its shape is told with it.
        Setting::Vignette => old.vignette != new.vignette,
        Setting::Grain => old.grain != new.grain,
        _ => (setting.of(&old) - setting.of(&new)).abs() > 0.0,
    };
    let amounts = AMOUNTS.into_iter().filter(differs);
    let sections = [
        (curves(&old) != curves(&new), Phrase::Curve),
        (old.ranges != new.ranges, Phrase::Ranges),
        (old.grading != new.grading, Phrase::Grading),
    ];
    amounts
        .map(|setting| Phrase::Amount(setting, setting.of(&after.adjustments)))
        .chain(sections.into_iter().filter_map(|(is_other, phrase)| is_other.then_some(phrase)))
        .collect()
}

/// What changed about the masks.
fn mask_phrases(before: &[Mask], after: &[Mask]) -> Vec<Phrase> {
    if after.len() > before.len() {
        return (before.len()..after.len())
            .filter_map(|index| mask_name(after, index))
            .map(Phrase::MaskAdded)
            .collect();
    }
    if after.len() < before.len() {
        let mut left = after.iter().peekable();
        let removed = (0..before.len()).filter(|index| left.next_if(|mask| **mask == before[*index]).is_none());
        return removed
            .take(before.len() - after.len())
            .filter_map(|index| mask_name(before, index))
            .map(Phrase::MaskRemoved)
            .collect();
    }
    let changed = after.iter().zip(before).enumerate().filter(|(_, (mask, was))| mask != was);
    changed
        .filter_map(|(index, (mask, was))| Some((mask_name(after, index)?, mask, was)))
        .flat_map(|(name, mask, was)| {
            let amounts: Vec<_> = MASK_SETTINGS
                .into_iter()
                .map(|setting| (setting, mask_amount(mask, setting), mask_amount(was, setting)))
                .filter(|(_, now, before)| (now - before).abs() > 0.0)
                .map(|(setting, now, _)| Phrase::MaskAmount(name, setting, now))
                .collect();
            if amounts.is_empty() { vec![Phrase::MaskChanged(name)] } else { amounts }
        })
        .collect()
}

/// What each of the `stages` of a photo of `size` pixels as displayed changed in the one before; the first of them
/// changed nothing.
#[must_use]
pub fn words_of(stages: &[Stage], size: (u32, u32)) -> Vec<Words> {
    let words = |index: usize| {
        let before = &stages[index.saturating_sub(1)];
        Words::of_change(before, &stages[index], measured(size), None, &[])
    };
    (0..stages.len()).map(words).collect()
}

fn measured((width, height): (u32, u32)) -> Size {
    Size { width: f64::from(width.max(1)), height: f64::from(height.max(1)) }
}

/// The saved edits of a photo of `size` pixels as displayed from the entries of its history as JSON; none when it is not.
#[must_use]
pub fn history_of(entries: &str, size: (u32, u32)) -> Vec<Version> {
    versions(&serde_json::from_str::<Vec<Value>>(entries).unwrap_or_default(), size)
}

/// The saved edits of a photo of `size` pixels as displayed, from the entries of its history as the server
/// sends them and in their order. What cannot be read of one is left out.
pub fn versions(entries: &[Value], size: (u32, u32)) -> Vec<Version> {
    let size = measured(size);
    let mut versions: Vec<Version> = Vec::new();
    for entry in entries {
        let text = |name: &str| entry.get(name).and_then(Value::as_str);
        let before = versions.last().map_or_else(Stage::original, |version| version.stage.clone());
        let after = Stage::sent(entry.get("edit"), entry.get("style"));
        let action = text("action").unwrap_or_default();
        let words = match action {
            "copied" => {
                let style = after.colour.style.as_ref();
                Words::one(style.map_or(Phrase::Copied, |style| Phrase::CopiedStyle(StyleWords::of(style))))
            }
            "reset" => Words::one(Phrase::Reset),
            "undone" => Words::one(Phrase::Undone),
            "takenOver" => Words::one(Phrase::TakenOver),
            _ => {
                let earlier = if action == "edited" { versions.as_slice() } else { &[] };
                Words::of_change(&before, &after, size, text("name"), earlier)
            }
        };
        versions.push(Version {
            id: entry.get("id").and_then(Value::as_i64).unwrap_or_default(),
            words,
            stage: after,
            author: entry.pointer("/author/name").and_then(Value::as_str).map(str::to_owned),
            created_at: text("createdAt")
                .and_then(|time| OffsetDateTime::parse(time, &Rfc3339).ok())
                .map_or(0, OffsetDateTime::unix_timestamp),
            undone: entry.get("undone").and_then(Value::as_bool).unwrap_or_default(),
            steps: steps(entry.get("steps").and_then(Value::as_array).map_or(&[], Vec::as_slice), before, size),
        });
    }
    versions
}

fn steps(steps: &[Value], mut before: Stage, size: Size) -> Vec<(Words, Stage)> {
    if steps.len() < 2 {
        return Vec::new();
    }
    let mut told = Vec::new();
    for step in steps {
        let after = Stage::sent(step.get("edit"), step.get("style"));
        let words = Words::of_change(&before, &after, size, step.get("name").and_then(Value::as_str), &[]);
        told.push((words, after.clone()));
        before = after;
    }
    told
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use elea_color::Space;

    use super::*;
    use crate::masks::{MaskKind, moved_to, new_circle, new_gradient, with_mask_amount};
    use crate::{Ratio, Tilt};

    const SIZE: Size = Size { width: 3000.0, height: 2000.0 };

    fn start() -> Draft {
        Draft::of(&PhotoEdit::none(), SIZE)
    }

    fn sent(adjustments: &Value) -> Value {
        json!({
            "mirrored": false, "quarterTurns": 0, "straighten": 0.0, "adjustments": adjustments,
            "crop": { "left": 0.0, "top": 0.0, "width": 1.0, "height": 1.0 },
        })
    }

    fn adjusted(adjustments: &Value) -> Stage {
        Stage::sent(Some(&sent(adjustments)), None)
    }

    fn lying(draft: Draft) -> Stage {
        Stage { geometry: draft.edit(SIZE), ..Stage::original() }
    }

    fn words(before: &Stage, after: &Stage) -> Vec<Phrase> {
        let Words { phrases, more } = Words::of_change(before, after, SIZE, None, &[]);
        assert_eq!(more, 0);
        phrases
    }

    fn style(change: impl FnOnce(&mut StyleWords)) -> StyleWords {
        let mut style = StyleWords {
            preset: None,
            look: None,
            is_imported: false,
            is_correction: false,
            strength: 100.0,
            exact: false,
        };
        change(&mut style);
        style
    }

    #[test]
    fn amounts_are_named_with_their_new_value_and_the_rest_is_counted() {
        let original = Stage::original();
        assert_eq!(words(&original, &adjusted(&json!({ "exposure": 0.4 }))), [Phrase::Amount(Setting::Exposure, 0.4)]);
        let both = adjusted(&json!({ "contrast": -20, "tint": 3 }));
        assert_eq!(words(&both, &adjusted(&json!({ "tint": 3 }))), [Phrase::Amount(Setting::Contrast, 0.0)]);
        let many = adjusted(&json!({
            "exposure": 1, "contrast": 5, "tint": 5, "grading": { "balance": 5 }, "ranges": { "red": { "hue": 5 } },
        }));
        let told = Words::of_change(&original, &many, SIZE, None, &[]);
        let phrases = vec![Phrase::Amount(Setting::Exposure, 1.0), Phrase::Amount(Setting::Contrast, 5.0)];
        assert_eq!(told, Words { phrases, more: 3 });
        let detail = [("texture", Setting::Texture), ("clarity", Setting::Clarity), ("dehaze", Setting::Dehaze)];
        for (name, setting) in detail {
            assert_eq!(words(&original, &adjusted(&json!({ name: -7 }))), [Phrase::Amount(setting, -7.0)]);
        }
        let (dark, wide) = (json!({ "amount": -30 }), json!({ "amount": -30, "midpoint": 80 }));
        let [dark, wide] = [dark, wide].map(|vignette| adjusted(&json!({ "vignette": vignette })));
        for (before, after) in [(&original, &dark), (&dark, &wide)] {
            assert_eq!(words(before, after), [Phrase::Amount(Setting::Vignette, -30.0)]);
        }
        let rough = adjusted(&json!({ "grain": { "amount": 30, "roughness": 80 } }));
        assert_eq!(words(&original, &rough), [Phrase::Amount(Setting::Grain, 30.0)]);
        assert_eq!(words(&rough, &adjusted(&json!({ "grain": { "amount": 30 } }))), words(&original, &rough));
        let bent = adjusted(&json!({ "curves": { "red": [{ "x": 0, "y": 9 }, { "x": 255, "y": 255 }] } }));
        assert_eq!(words(&original, &bent), [Phrase::Curve]);
        assert_eq!(words(&adjusted(&json!({ "exposure": 1 })), &original), [Phrase::Reset]);
        assert_eq!(words(&original, &original), [Phrase::Nothing]);
    }

    #[test]
    fn masks_are_named_by_their_kind_and_number_and_what_changed_about_one() {
        let line = new_gradient(&PhotoEdit::none(), (3000, 2000));
        let round = new_circle(&PhotoEdit::none(), (3000, 2000));
        let masked = |masks: &[&Mask]| {
            let masks = masks.iter().map(|mask| (*mask).clone()).collect();
            Stage::new(PhotoEdit::none(), Colour::default()).with_masks(masks)
        };
        let gradient = |number| MaskName { kind: MaskKind::Gradient, number };
        let circle = MaskName { kind: MaskKind::Circle, number: 1 };
        let original = Stage::original();
        assert_eq!(words(&original, &masked(&[&line])), [Phrase::MaskAdded(gradient(1))]);
        assert_eq!(
            words(&masked(&[&line, &round]), &masked(&[&line, &round, &line])),
            [Phrase::MaskAdded(gradient(2))]
        );
        assert_eq!(
            words(&masked(&[&line, &round, &line]), &masked(&[&round, &line])),
            [Phrase::MaskRemoved(gradient(1))]
        );
        assert_eq!(words(&masked(&[&line, &round]), &masked(&[&line])), [Phrase::MaskRemoved(circle)]);

        let strong = with_mask_amount(with_mask_amount(round.clone(), Setting::Exposure, 1.0), Setting::Clarity, -20.0);
        assert_eq!(
            words(&masked(&[&line, &round]), &masked(&[&line, &strong])),
            [Phrase::MaskAmount(circle, Setting::Exposure, 1.0), Phrase::MaskAmount(circle, Setting::Clarity, -20.0)]
        );
        let moved = with_mask_amount(moved_to(strong.clone(), [0.1, 0.1]), Setting::Clarity, 0.0);
        assert_eq!(words(&masked(&[&strong]), &masked(&[&moved])), [Phrase::MaskAmount(circle, Setting::Clarity, 0.0)]);
        let inverted = Mask { inverted: true, ..line.clone() };
        assert_eq!(words(&masked(&[&line]), &masked(&[&inverted])), [Phrase::MaskChanged(gradient(1))]);
        assert_eq!(words(&masked(&[&line]), &original), [Phrase::Reset]);
        let tinted = Stage { colour: adjusted(&json!({ "tint": 3 })).colour, ..masked(&[]) };
        assert_eq!(words(&Stage { masks: vec![line], ..tinted.clone() }, &tinted), [Phrase::MaskRemoved(gradient(1))]);
    }

    #[test]
    fn a_tile_shows_the_masks_of_its_time() {
        let picture = Image { width: 80, height: 80, pixels: vec![120; 80 * 80 * 4] };
        let room = Darkroom::new(picture);
        let lut = |adjustments: &Adjustments| crate::draw::lut(adjustments, None, Space::Srgb, 17).map(Arc::new);
        let round = with_mask_amount(new_circle(&PhotoEdit::none(), (80, 80)), Setting::Exposure, 2.0);
        let stage = Stage::original().with_masks(vec![round]);
        let [plain, masked] = [&Stage::original(), &stage].map(|stage| stage.tile(&room, 20, lut).expect("a tile"));
        let at = |tile: &Image, index: usize| tile.pixels.as_chunks::<4>().0[index][0];
        assert!(at(&masked, 210) > at(&plain, 210) + 40 && at(&masked, 0) == at(&plain, 0));
    }

    #[test]
    fn a_style_is_named_with_its_strength_and_so_is_what_was_changed_under_it() {
        let own = json!({ "contrast": 5.0 });
        let laid = |adjustments: Value, name: Option<&str>, strength: f64, exact: bool| {
            let style = serde_json::from_value(json!({
                "adjustments": adjustments, "name": name, "strength": strength, "exact": exact, "own": own,
                "fitted": { "contrast": 5.0, "exposure": 0.8 },
            }))
            .expect("a style");
            Stage { colour: adjusted(&own).colour.with_style(Some(style)), ..Stage::original() }
        };
        let (plain, look) = (adjusted(&own), json!({ "look": { "name": "dusk", "strength": 100.0 } }));
        let dusk = laid(look.clone(), None, 100.0, false);
        let is_dusk = |style: &mut StyleWords| style.look = Some("dusk".to_owned());
        assert_eq!(
            words(&plain, &laid(json!({}), None, 30.0, false)),
            [Phrase::Style(style(|style| (style.is_correction, style.strength) = (true, 30.0)))]
        );
        assert_eq!(words(&plain, &dusk), [Phrase::Style(style(is_dusk))]);
        assert_eq!(words(&dusk, &plain), [Phrase::StyleRemoved]);
        let exact = style(|style| {
            is_dusk(style);
            style.exact = true;
        });
        assert_eq!(words(&dusk, &laid(look, None, 100.0, true)), [Phrase::Style(exact)]);
        let warm = style(|style| (style.preset, style.strength) = (Some("Warm".to_owned()), 40.0));
        assert_eq!(words(&dusk, &laid(json!({ "tint": 5.0 }), Some("Warm"), 40.0, false)), [Phrase::Style(warm)]);
        let brighter = Stage { colour: dusk.colour.clone().with_amount(Setting::Exposure, 1.0), ..dusk.clone() };
        assert_eq!(words(&dusk, &brighter), [Phrase::Amount(Setting::Exposure, 1.0)]);

        // Without a style beside it, as from before there were any.
        let bought = adjusted(&json!({ "look": { "name": "Bought", "lut": "a".repeat(64), "strength": 60.0 } }));
        let bought_words = style(|style| {
            (style.look, style.is_imported, style.strength) = (Some("Bought".to_owned()), true, 60.0);
        });
        assert_eq!(words(&Stage::original(), &bought), [Phrase::Style(bought_words)]);
    }

    #[test]
    fn turning_mirroring_and_straightening_are_told_from_the_crop_that_goes_along() {
        let original = Stage::original();
        let cropped = start().with_ratio(SIZE, Ratio::FourToThree).expect("a crop");
        assert_eq!(words(&original, &lying(cropped)), [Phrase::CroppedTo(4, 3)]);
        assert_eq!(words(&lying(cropped), &lying(cropped.turned(1))), [Phrase::Turned]);
        assert_eq!(words(&lying(cropped), &lying(cropped.mirrored())), [Phrase::Mirrored]);
        assert_eq!(words(&lying(cropped), &lying(cropped.turned(3).mirrored())), [Phrase::Mirrored, Phrase::Turned]);
        assert_eq!(words(&original, &lying(cropped.turned(1))), [Phrase::Turned, Phrase::CroppedTo(3, 4)]);

        let tilted = start().straightened(SIZE, 2.5);
        assert_eq!(words(&original, &lying(tilted)), [Phrase::Straightened(2.5)]);
        let square = tilted.with_ratio(SIZE, Ratio::Square).expect("a crop");
        assert_eq!(words(&original, &lying(square)), [Phrase::Straightened(2.5), Phrase::CroppedTo(1, 1)]);
        let coloured = adjusted(&json!({ "tint": 1 }));
        let both = Stage { geometry: tilted.edit(SIZE), ..coloured.clone() };
        assert_eq!(words(&both, &coloured), [Phrase::StraightenedNot]);
        assert_eq!(words(&lying(tilted), &lying(tilted.straightened(SIZE, 1.0))), [Phrase::Straightened(1.0)]);

        let crop = CropArea { left: 0.1, top: 0.1, width: 0.5, height: 0.2 };
        let narrow = Stage { geometry: PhotoEdit { crop, ..PhotoEdit::none() }, ..Stage::original() };
        assert_eq!(words(&original, &narrow), [Phrase::Cropped]);
        let named = Words::of_change(&original, &narrow, SIZE, Some("Portrait"), &[]);
        assert_eq!(named.phrases, [Phrase::Preset("Portrait".to_owned()), Phrase::Cropped]);
    }

    #[test]
    fn a_perspective_is_told_as_the_photo_shows_it_and_not_the_crop_it_takes() {
        let tilted = start().tilted(SIZE, Tilt::Vertical, 40.0);
        let told = |vertical, horizontal| Phrase::Perspective(Perspective { vertical, horizontal });
        assert_eq!(words(&Stage::original(), &lying(tilted)), [told(40.0, 0.0)]);
        assert_eq!(words(&lying(tilted), &lying(tilted.turned(1).mirrored())), [Phrase::Mirrored, Phrase::Turned]);
        let both = tilted.turned(1).tilted(SIZE, Tilt::Vertical, 10.0);
        assert_eq!(words(&lying(tilted), &lying(both)), [Phrase::Turned, told(10.0, -40.0)]);
        let coloured = adjusted(&json!({ "tint": 1 }));
        let both = Stage { geometry: tilted.edit(SIZE), ..coloured.clone() };
        assert_eq!(words(&both, &coloured), [Phrase::PerspectiveNot]);
    }

    #[test]
    fn saved_versions_follow_from_one_another() {
        let first = sent(&json!({ "exposure": 1, "contrast": 10 }));
        let tinted = sent(&json!({ "tint": 5 }));
        let entry = |id: i64, action: &str, edit: &Value| {
            json!({
                "id": id, "action": action, "name": null, "author": { "id": "u", "name": "Anna" }, "steps": [],
                "createdAt": format!("2026-12-0{id}T10:00:00Z"), "edit": edit, "style": null, "undone": false,
            })
        };
        let mut entries = vec![
            entry(1, "edited", &first),
            entry(2, "edited", &sent(&json!({ "contrast": 10 }))),
            entry(3, "undone", &first),
            entry(4, "reset", &Value::Null),
            entry(5, "edited", &first),
            entry(6, "styled", &tinted),
            entry(7, "copied", &first),
            entry(8, "takenOver", &tinted),
        ];
        entries[0]["steps"] = json!([{ "edit": sent(&json!({ "exposure": 1 })) }, { "edit": first }]);
        entries[1]["steps"] = json!([{ "edit": sent(&json!({ "contrast": 10 })) }]);
        entries[5]["name"] = json!("Cold");
        entries[7]["author"] = Value::Null;
        let versions = versions(&entries, (3000, 2000));
        let told: Vec<_> = versions.iter().flat_map(|version| version.words.phrases.clone()).collect();
        assert_eq!(
            told,
            [
                Phrase::Amount(Setting::Exposure, 1.0),
                Phrase::Amount(Setting::Contrast, 10.0),
                Phrase::Amount(Setting::Exposure, 0.0),
                Phrase::Undone,
                Phrase::Reset,
                // The later one of two alike, of the 3rd of December.
                Phrase::Back(versions[2].created_at),
                Phrase::Preset("Cold".to_owned()),
                Phrase::Copied,
                Phrase::TakenOver,
            ]
        );
        assert_eq!(versions[1].created_at - versions[0].created_at, 86_400);
        assert_eq!(versions[0].steps.len(), 2);
        assert!(versions[1].steps.is_empty(), "a single step says nothing its version does not");
        assert!(versions[3].stage.is_same(&Stage::original()));
        assert_eq!((versions[0].author.as_deref(), &versions[7].author), (Some("Anna"), &None));
    }

    #[test]
    fn what_only_a_later_version_knows_is_told_and_nobody_goes_back_to_it() {
        let mut leaning = sent(&json!({}));
        leaning["lens"] = json!(3);
        let mut hazy = sent(&json!({ "haze": 5 }));
        hazy["quarterTurns"] = json!(1);
        let entry = |edit: &Value| json!({ "id": 1, "action": "magic", "createdAt": "soon", "edit": edit });
        let versions = versions(&[entry(&leaning), entry(&json!("odd")), entry(&hazy)], (3000, 2000));
        assert_eq!(versions.iter().map(|version| version.stage.is_known).collect::<Vec<_>>(), [false, false, true]);
        assert_eq!(versions[0].words, Words::one(Phrase::Unknown));
        assert_eq!(versions[1].words, Words::one(Phrase::Unknown));
        assert_eq!((&versions[2].words.phrases[..], versions[2].created_at), (&[Phrase::Turned][..], 0));

        let mut editor = super::super::Editor::of((3000, 2000));
        editor.go_back_to(&versions[0].stage);
        assert!(!editor.state().can_undo);
        editor.go_back_to(&versions[2].stage);
        editor.turn(1);
        let (edit, _) = editor.result(None);
        assert_eq!(edit.expect("an edit").colour()[0], json!({ "haze": 5 }), "it stays to the last digit");
    }
}
