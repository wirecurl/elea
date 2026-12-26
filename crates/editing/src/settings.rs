//! The settings of an edit as the server sent them, with whatever a later version of it added.

use elea_protocol::{Adjustments, CropArea, EditStyle, Mask, Perspective, PhotoEdit};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::colour::Colour;

/// How far two numbers of one edit may be apart: far below a pixel, far above what adding them up another way does.
const SAME: f64 = 1e-9;

/// The field that holds the style in the light and colour, which the server keeps beside the settings.
const STYLE: &str = "style";
const PERSPECTIVE: &str = "perspective";
const MASKS: &str = "masks";

/// Never holds settings that show the file as it is: those are no edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Settings(Map<String, Value>);

impl Settings {
    /// `None` for what is no edit, or none that shows anything else than the file.
    #[must_use]
    pub fn of(value: Value) -> Option<Self> {
        let Value::Object(fields) = value else { return None };
        let settings = Self(fields);
        let edit = settings.known()?;
        (!is_same(&edit, &PhotoEdit::none()) || !settings.others().is_empty()).then_some(settings)
    }

    /// As [`Self::of`], with the style the server has beside the settings.
    #[must_use]
    pub fn with_style(value: Value, style: Option<Value>) -> Option<Self> {
        let mut settings = Self::of(value)?;
        if let Some(style @ Value::Object(_)) = style {
            settings.0.insert(STYLE.to_owned(), style);
        }
        Some(settings)
    }

    /// This edit, or none, with the turn and crop of `edit` in place of its own.
    #[must_use]
    pub fn with_geometry(this: Option<&Self>, edit: &PhotoEdit) -> Option<Self> {
        Self::of(Value::Object(Self::placed(this, edit)))
    }

    /// This edit, or none, with `masks` in the place of its own, which stay as they came where they are the same.
    #[must_use]
    pub fn with_masks(this: Option<&Self>, masks: &[Mask]) -> Option<Self> {
        if this.map(Self::masks).unwrap_or_default() == masks {
            return this.cloned();
        }
        let mut fields = Self::placed(this, &Self::geometry_of(this));
        fields.remove(MASKS);
        if !masks.is_empty() {
            fields.insert(MASKS.to_owned(), json!(masks));
        }
        Self::of(Value::Object(fields))
    }

    /// The settings and the style of an edit, or of none, as the server takes them. It refuses one without a word of the
    /// perspective that the photo has, unless [`Self::with_perspective`] says that there is to be none.
    #[must_use]
    pub fn to_send(this: Option<&Self>) -> (Value, Option<Value>) {
        let mut fields = Self::placed(this, &Self::geometry_of(this));
        let style = fields.remove(STYLE);
        (Value::Object(fields), style)
    }

    /// Settings from [`Self::to_send`] that say so when they have no perspective: from who would have known of one.
    #[must_use]
    pub fn with_perspective(mut sent: Value) -> Value {
        if let Value::Object(fields) = &mut sent {
            fields.entry(PERSPECTIVE).or_insert_with(|| json!({}));
        }
        sent
    }

    /// The same for masks.
    #[must_use]
    pub fn telling_masks(mut sent: Value) -> Value {
        if let Value::Object(fields) = &mut sent {
            fields.entry(MASKS).or_insert_with(|| json!([]));
        }
        sent
    }

    fn placed(this: Option<&Self>, edit: &PhotoEdit) -> Map<String, Value> {
        let CropArea { left, top, width, height } = edit.crop;
        let mut fields = this.map(|settings| settings.0.clone()).unwrap_or_default();
        // One that stays keeps what a later version wrote in it.
        if edit.tilt() != Self::geometry_of(this).tilt() {
            fields.remove(PERSPECTIVE);
            fields.extend(edit.tilt().map(|tilt| (PERSPECTIVE.to_owned(), json!(tilt))));
        }
        fields.insert("mirrored".to_owned(), json!(edit.mirrored));
        fields.insert("quarterTurns".to_owned(), json!(edit.quarter_turns));
        fields.insert("straighten".to_owned(), json!(edit.straighten));
        fields.insert("crop".to_owned(), json!({ "left": left, "top": top, "width": width, "height": height }));
        fields
    }

    /// This edit, or none, with its result turned clockwise by quarters.
    #[must_use]
    pub fn turned_by(this: Option<&Self>, quarters: u8) -> Option<Self> {
        Self::with_geometry(this, &Self::geometry_of(this).turned_by(quarters))
    }

    /// The turn and crop of an edit, or of none.
    pub fn geometry_of(this: Option<&Self>) -> PhotoEdit {
        this.and_then(Self::known).unwrap_or_else(PhotoEdit::none)
    }

    #[must_use]
    pub fn adjustments(&self) -> Adjustments {
        self.known().map(|edit| edit.adjustments).unwrap_or_default()
    }

    #[must_use]
    pub fn masks(&self) -> Vec<Mask> {
        self.known().and_then(|edit| edit.masks).unwrap_or_default()
    }

    #[must_use]
    pub fn style(&self) -> Option<EditStyle> {
        serde_json::from_value(self.0.get(STYLE)?.clone()).ok()
    }

    /// Light and colour and the style in them as they came; null where there is none.
    #[must_use]
    pub fn colour(&self) -> [Value; 2] {
        ["adjustments", STYLE].map(|name| self.0.get(name).cloned().unwrap_or_default())
    }

    /// This edit, or none, with the turn and crop of `edit` and light and colour as [`Self::colour`] gives them.
    #[must_use]
    pub fn made(this: Option<&Self>, edit: &PhotoEdit, [adjustments, style]: [Value; 2]) -> Option<Self> {
        let mut fields = Self::placed(this, edit);
        fields.remove(STYLE);
        fields.remove("adjustments");
        if adjustments.as_object().is_some_and(|adjustments| !adjustments.is_empty()) {
            fields.insert("adjustments".to_owned(), adjustments);
        }
        Self::with_style(Value::Object(fields), Some(style))
    }

    /// This edit, or none, with `style` in the place of the one it has. `None` when the photo shows as its file then.
    #[must_use]
    pub fn styled(this: Option<&Self>, style: EditStyle) -> Option<Self> {
        Colour::of(this).with_style(Some(style)).settings(this, &Self::geometry_of(this))
    }

    /// Whether it does something this version does not know, beyond light and colour.
    pub fn is_of_a_later_version(&self) -> bool {
        let has_crop_only = self.0.get("crop").and_then(Value::as_object).is_some_and(|crop| crop.len() == 4);
        let is_known = |(name, value): &(&str, &Value)| match *name {
            "adjustments" => true,
            MASKS => Mask::all_known(*value).is_some(),
            _ => false,
        };
        !has_crop_only || !self.others().iter().all(is_known)
    }

    /// Whether the desktop app cannot draw it, which knows no masks.
    #[must_use]
    pub fn is_beyond_the_desktop(&self) -> bool {
        self.is_of_a_later_version() || !self.masks().is_empty()
    }

    /// By how many quarters the result of `from` is to be turned for that of `to`; `None` when the two differ in more.
    pub fn quarters_between(from: Option<&Self>, to: Option<&Self>) -> Option<u8> {
        if from.map(Self::others).unwrap_or_default() != to.map(Self::others).unwrap_or_default() {
            return None;
        }
        Self::turns_between(from, to)
    }

    /// As [`Self::quarters_between`], whatever the two do to light and colour.
    pub(crate) fn turns_between(from: Option<&Self>, to: Option<&Self>) -> Option<u8> {
        let (from, to) = (Self::geometry_of(from), Self::geometry_of(to));
        (0..4).find(|quarters| is_same(&from.clone().turned_by(*quarters), &to))
    }

    fn known(&self) -> Option<PhotoEdit> {
        serde_json::from_value(Value::Object(self.0.clone())).ok()
    }

    /// What says nothing of how the photo lies and what of it is left. The style only tells how the light and colour came
    /// about.
    fn others(&self) -> Vec<(&str, &Value)> {
        let is_other = |name: &str, value: &Value| match name {
            "mirrored" | "quarterTurns" | "straighten" | "crop" | STYLE => false,
            PERSPECTIVE => value
                .as_object()
                .is_some_and(|fields| fields.keys().any(|name| !matches!(name.as_str(), "vertical" | "horizontal"))),
            _ => true,
        };
        self.0
            .iter()
            .filter(|(name, value)| is_other(name, value))
            .map(|(name, value)| (name.as_str(), value))
            .collect()
    }
}

/// Whether two edits turn and crop alike, but for rounding.
pub(crate) fn is_same(one: &PhotoEdit, other: &PhotoEdit) -> bool {
    is_near(one, other, SAME)
}

/// Whether two edits turn and crop alike, but for numbers less than `distance` apart.
pub(crate) fn is_near(one: &PhotoEdit, other: &PhotoEdit, distance: f64) -> bool {
    let numbers = |edit: &PhotoEdit| {
        let CropArea { left, top, width, height } = edit.crop;
        let Perspective { vertical, horizontal } = edit.perspective.unwrap_or_default();
        [edit.straighten, vertical, horizontal, left, top, width, height]
    };
    (one.mirrored, one.quarter_turns) == (other.mirrored, other.quarter_turns)
        && numbers(one).iter().zip(numbers(other)).all(|(one, other)| (one - other).abs() < distance)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Settings with a crop, light a later version may have written and, if any, further fields.
    pub fn settings(further: &Value) -> Settings {
        let mut value = json!({
            "mirrored": true, "quarterTurns": 1, "straighten": 2.5,
            "crop": { "left": 0.1, "top": 0.2, "width": 0.5, "height": 0.6 },
            "adjustments": { "exposure": 0.300_000_000_000_000_04, "haze": { "amount": 12 } },
        });
        for (name, field) in further.as_object().into_iter().flatten() {
            value[name] = field.clone();
        }
        Settings::of(value).expect("an edit")
    }

    #[test]
    fn what_shows_the_file_as_it_is_is_no_edit() {
        let plain = json!({
            "mirrored": false, "quarterTurns": 0, "straighten": 0,
            "crop": { "left": 0, "top": 0, "width": 1, "height": 1 },
        });
        assert_eq!(Settings::of(plain.clone()), None);
        let mut light = plain.clone();
        light["adjustments"] = json!({ "contrast": 5.0 });
        assert!(Settings::of(light).is_some());
        let mut later = plain;
        later["lens"] = json!(3);
        assert!(Settings::of(later).is_some());
        assert_eq!(Settings::of(json!("ready")), None);
        assert_eq!(Settings::of(json!({ "quarterTurns": 1 })), None);
    }

    #[test]
    fn turning_and_cropping_keep_what_a_later_version_wrote_to_the_last_digit() {
        let before = settings(&json!({ "lens": 3 }));
        let text = serde_json::to_string(&before).expect("json");
        let read: Settings = serde_json::from_str(&text).expect("settings");
        assert_eq!(serde_json::to_string(&read).expect("json"), text);

        let cropped = PhotoEdit { crop: CropArea { left: 0.0, ..CropArea::WHOLE }, ..PhotoEdit::none() };
        for after in [Settings::turned_by(Some(&read), 1), Settings::with_geometry(Some(&read), &cropped)] {
            let after = after.expect("an edit");
            assert_eq!(after.0["adjustments"], before.0["adjustments"]);
            assert_eq!(after.0["lens"], json!(3));
            assert_ne!(after, before);
        }
        assert_eq!(read.adjustments().exposure, 0.300_000_000_000_000_04);
    }

    #[test]
    fn the_style_goes_along_and_makes_no_picture_of_its_own() {
        let style = json!({ "strength": 40.0, "name": "Mine", "own": { "tint": 3.0 }, "grain": 5 });
        let plain = settings(&json!({}));
        let styled = Settings::with_style(json!(plain), Some(style.clone())).expect("an edit");
        assert_eq!(Settings::quarters_between(Some(&plain), Some(&styled)), Some(0));
        assert!(!styled.is_of_a_later_version() && plain != styled);
        let turned = Settings::turned_by(Some(&styled), 1).expect("an edit");
        assert_eq!(turned.style().map(|style| (style.strength, style.own.tint)), Some((40.0, 3.0)));
        let (sent, beside) = Settings::to_send(Some(&turned));
        assert_eq!((sent.get("style"), beside), (None, Some(style.clone())), "with what a later version added");
        assert_eq!(Settings::made(None, &Settings::geometry_of(Some(&styled)), styled.colour()), Some(styled));

        let none = json!(PhotoEdit::none());
        assert_eq!(Settings::with_style(none.clone(), Some(style)), None, "nothing is left it could be in");
        assert_eq!(Settings::to_send(None), (none, None));
        assert_eq!(Settings::with_style(json!(plain), Some(Value::Null)), Some(plain));
    }

    #[test]
    fn a_perspective_can_always_be_told_and_keeps_what_a_later_version_wrote() {
        let sent =
            |edit: Option<&Settings>| Settings::with_perspective(Settings::to_send(edit).0)["perspective"].clone();
        assert_eq!(Settings::to_send(None).0.get("perspective"), None, "an earlier version did not know");
        assert_eq!((sent(None), sent(Some(&settings(&json!({}))))), (json!({}), json!({})));
        let tilted = settings(&json!({ "perspective": { "vertical": 40.0 } }));
        assert_eq!(sent(Some(&tilted)), json!({ "vertical": 40.0 }));
        assert_eq!(sent(Settings::turned_by(Some(&tilted), 1).as_ref()), json!({ "vertical": 40.0 }));
        let rolled = json!({ "vertical": 40.0, "roll": 1 });
        let later = settings(&json!({ "perspective": rolled }));
        assert_eq!(sent(Settings::turned_by(Some(&later), 1).as_ref()), rolled);

        let other = Perspective { vertical: 0.0, horizontal: -7.0 };
        let geometry = PhotoEdit { perspective: Some(other), ..Settings::geometry_of(Some(&tilted)) };
        let changed = Settings::with_geometry(Some(&tilted), &geometry);
        assert_eq!(sent(changed.as_ref()), json!({ "horizontal": -7.0 }));
        assert_eq!(Settings::quarters_between(Some(&tilted), changed.as_ref()), None);
        let gone = Settings::with_geometry(None, &PhotoEdit { perspective: Some(other), ..PhotoEdit::none() });
        assert_eq!(Settings::with_geometry(gone.as_ref(), &PhotoEdit::none()), None);
        let named = json!({
            "mirrored": false, "quarterTurns": 0, "straighten": 0, "perspective": {},
            "crop": { "left": 0, "top": 0, "width": 1, "height": 1 },
        });
        assert_eq!(Settings::of(named), None);
    }

    #[test]
    fn that_there_are_no_masks_can_be_told() {
        let sent = |edit: Option<&Settings>| Settings::telling_masks(Settings::to_send(edit).0)["masks"].clone();
        assert_eq!((sent(None), sent(Some(&settings(&json!({}))))), (json!([]), json!([])));
        let round = json!([{ "circle": { "centre": [0.5, 0.5], "radii": [0.1, 0.1], "feather": 20 } }]);
        assert_eq!(sent(Some(&settings(&json!({ "masks": round })))), round);
    }

    #[test]
    fn masks_take_the_place_of_those_there_were_and_all_else_stays() {
        let round = json!({ "circle": { "centre": [0.5, 0.5], "radii": [0.1, 0.1], "feather": 20 }, "glow": 1 });
        let masked = settings(&json!({ "masks": [round], "lens": 3 }));
        let masks = masked.masks();
        assert_eq!(masks.len(), 1);
        let kept = Settings::with_masks(Some(&masked), &masks).expect("an edit");
        assert_eq!(kept, masked, "to the last field of a later version");
        assert_eq!(Settings::turned_by(Some(&masked), 1).expect("an edit").0["masks"], json!([round]));
        assert_eq!(Settings::quarters_between(Some(&masked), Settings::with_masks(Some(&masked), &[]).as_ref()), None);

        let twice = Settings::with_masks(Some(&masked), &[masks[0].clone(), masks[0].clone()]).expect("an edit");
        assert_eq!((twice.masks().len(), twice.colour(), &twice.0["lens"]), (2, masked.colour(), &json!(3)));
        let alone = Settings::with_masks(None, &masks);
        assert_eq!(alone.as_ref().map(Settings::masks), Some(masks));
        assert_eq!(Settings::with_masks(alone.as_ref(), &[]), None, "then the file shows");
        assert_eq!(Settings::with_masks(None, &[]), None);
    }

    #[test]
    fn turns_are_told_from_other_edits() {
        let edit = settings(&json!({}));
        for quarters in 0..4 {
            let turned = Settings::turned_by(Some(&edit), quarters);
            assert_eq!(Settings::quarters_between(Some(&edit), turned.as_ref()), Some(quarters));
            let plain = Settings::turned_by(None, quarters);
            assert_eq!(plain.is_none(), quarters == 0, "turned back, there is no edit");
            assert_eq!(Settings::quarters_between(None, plain.as_ref()), Some(quarters));
        }
        assert_eq!(Settings::quarters_between(Some(&edit), None), None);
        let brighter = settings(&json!({ "adjustments": { "exposure": 1 } }));
        assert_eq!(Settings::quarters_between(Some(&edit), Some(&brighter)), None);
    }

    #[test]
    fn only_what_changes_more_than_light_and_colour_is_of_a_later_version() {
        assert!(!settings(&json!({})).is_of_a_later_version());
        assert!(settings(&json!({ "lens": 3 })).is_of_a_later_version());
        assert!(!settings(&json!({ "perspective": { "vertical": 40.0 } })).is_of_a_later_version());
        assert!(settings(&json!({ "perspective": { "vertical": 40.0, "roll": 1 } })).is_of_a_later_version());
        let bent = json!({ "crop": { "left": 0.1, "top": 0.2, "width": 0.5, "height": 0.6, "angle": 1 } });
        assert!(settings(&bent).is_of_a_later_version());

        let round = json!({ "circle": { "centre": [0.5, 0.5], "radii": [0.1, 0.1], "feather": 20 } });
        let masked = settings(&json!({ "masks": [round] }));
        assert!(!masked.is_of_a_later_version() && masked.is_beyond_the_desktop());
        assert!(!settings(&json!({})).is_beyond_the_desktop());
        let mut glowing = round.clone();
        glowing["circle"]["glow"] = json!(3);
        let mut flat = round;
        flat["circle"]["radii"] = json!([0.1, 0.0]);
        for later in [json!([glowing]), json!([flat]), json!([{ "sky": true }])] {
            assert!(settings(&json!({ "masks": later })).is_of_a_later_version(), "{later}");
        }
    }
}
