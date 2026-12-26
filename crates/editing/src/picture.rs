//! What a photo shows while its edit is another than the one of the picture the server has.

use elea_protocol::{CropArea, FacePlace, PhotoEdit, Projection};

use crate::Settings;

/// How the picture of a photo comes about.
#[derive(Debug, Clone, PartialEq)]
pub enum Picture {
    /// It is the server's.
    Drawn,
    /// It is the server's, turned clockwise by quarters.
    Turned(u8),
    /// It is the file as it is.
    File,
    /// It is made here of the file as it is.
    Made(Settings),
}

/// The edit a photo shows and the one of the server's picture; none for the file as it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Edits {
    pub shown: Option<Settings>,
    pub drawn: Option<Settings>,
    /// The size of the file as displayed, in pixels, as far as it is known.
    pub file: Option<(u32, u32)>,
}

impl Edits {
    /// The server's when nothing here can draw the edit.
    #[must_use]
    pub fn picture(&self) -> Picture {
        match Settings::quarters_between(self.drawn.as_ref(), self.shown.as_ref()) {
            Some(0) => Picture::Drawn,
            Some(quarters) => Picture::Turned(quarters),
            None => self.of_file().unwrap_or(Picture::Drawn),
        }
    }

    /// What the photo shows without the server's picture; `None` when nothing here can draw the edit.
    #[must_use]
    pub fn of_file(&self) -> Option<Picture> {
        match (&self.shown, self.file) {
            (Some(shown), Some(_)) if !shown.is_beyond_the_desktop() => Some(Picture::Made(shown.clone())),
            (None, _) => Some(Picture::File),
            _ => None,
        }
    }

    /// The server's picture as it stands in for one that cannot be drawn now: in its own light and colour, but lying as
    /// the photo does by now. Where another part of the file shows than before, it stays as it was.
    #[must_use]
    pub fn before(&self) -> Picture {
        match Settings::turns_between(self.drawn.as_ref(), self.shown.as_ref()) {
            None | Some(0) => Picture::Drawn,
            Some(quarters) => Picture::Turned(quarters),
        }
    }

    /// The width of what the photo shows over its height, that of the server's picture being `drawn`.
    #[must_use]
    pub fn ratio(&self, drawn: f64) -> f64 {
        match (self.picture(), self.file) {
            (Picture::Turned(1 | 3), _) => 1.0 / drawn,
            (Picture::File, Some((width, height))) => f64::from(width) / f64::from(height),
            (Picture::Made(settings), Some((width, height))) => {
                let edit = Settings::geometry_of(Some(&settings));
                let (width, height) = edit.turned(width, height);
                let crop = edit.crop_of(width, height);
                f64::from(crop.width) / f64::from(crop.height)
            }
            _ => drawn,
        }
    }

    /// From what is shown to the file, both in parts of them: which point of it each one shows.
    #[must_use]
    pub fn in_file(&self) -> Projection {
        let shown = if self.picture() == Picture::Drawn { &self.drawn } else { &self.shown };
        let edit = Settings::geometry_of(shown.as_ref());
        // Without a size it is turned at most, which needs none.
        let size = self.file.unwrap_or((1, 1));
        let (width, height) = (f64::from(size.0), f64::from(size.1));
        let turned = edit.turned(size.0, size.1);
        let (turned_width, turned_height) = (f64::from(turned.0), f64::from(turned.1));
        let CropArea { left, top, width: crop_width, height: crop_height } = edit.crop;
        Projection::affine(
            [crop_width * turned_width, 0.0, left * turned_width],
            [0.0, crop_height * turned_height, top * turned_height],
        )
        .then(&edit.source(width, height))
        .then(&Projection::affine([1.0 / width, 0.0, 0.0], [0.0, 1.0 / height, 0.0]))
    }

    /// Where something is that the server has at `place` in its picture; an empty place at the edge when it is cut away.
    #[must_use]
    pub fn place(&self, place: FacePlace) -> FacePlace {
        if self.picture() == Picture::Drawn {
            return place;
        }
        // Turns alone need no size: what it does on the way there it undoes on the way back.
        let (width, height) = self.file.unwrap_or((1, 1));
        let FacePlace { left, top, width: place_width, height: place_height } = place;
        let place = CropArea { left, top, width: place_width, height: place_height };
        let part = Settings::geometry_of(self.drawn.as_ref()).part_at(place, width, height);
        let CropArea { left, top, width, height } =
            Settings::geometry_of(self.shown.as_ref()).place_of(part, width, height);
        let clip = |start: f64, length: f64| {
            let (from, to) = (start.clamp(0.0, 1.0), (start + length).clamp(0.0, 1.0));
            (from, to - from)
        };
        let ((left, width), (top, height)) = (clip(left, width), clip(top, height));
        FacePlace { left, top, width, height }
    }
}

/// The size of the file that an edit was made of, as far as the size of the server's picture of it tells. `told` is what
/// the file says, which may be before its orientation, or of a RAW that shows another shape.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a rounded size, which casting limits")]
#[must_use]
pub fn file_size(edit: &PhotoEdit, (width, height): (u32, u32), told: Option<(u32, u32)>) -> Option<(u32, u32)> {
    /// How much a crop rounded to whole pixels may change a ratio.
    const SAME_RATIO: f64 = 0.02;
    let whole = |side: u32, part: f64| (f64::from(side) / part).round() as u32;
    let turned = (whole(width, edit.crop.width), whole(height, edit.crop.height));
    let file = edit.turned(turned.0, turned.1);
    if file.0 == 0 || file.1 == 0 {
        return None;
    }
    let ratio = |(width, height): (u32, u32)| f64::from(width) / f64::from(height);
    let is_shape = |size: (u32, u32)| (ratio(size) / ratio(file) - 1.0).abs() < SAME_RATIO;
    let told = told.filter(|(width, height)| *width > 0 && *height > 0);
    let fitting =
        told.and_then(|(width, height)| [(width, height), (height, width)].into_iter().find(|size| is_shape(*size)));
    Some(fitting.unwrap_or(file))
}

#[cfg(test)]
mod tests {
    use elea_protocol::Perspective;
    use serde_json::json;

    use super::*;
    use crate::settings::tests::settings;

    fn crop(left: f64, top: f64, width: f64, height: f64) -> PhotoEdit {
        PhotoEdit { crop: CropArea { left, top, width, height }, ..PhotoEdit::none() }
    }

    fn assert_near(place: FacePlace, expected: [f64; 4]) {
        let sides = [place.left, place.top, place.width, place.height];
        assert!(sides.iter().zip(expected).all(|(one, other)| (one - other).abs() < 1e-9), "{place:?}");
    }

    #[test]
    fn an_edit_the_server_has_not_drawn_is_made_here() {
        let edit = settings(&json!({}));
        let file = Some((400, 300));
        let none = Edits { file, ..Edits::default() };
        assert_eq!(none.picture(), Picture::Drawn);
        let made = Edits { shown: Some(edit.clone()), ..none.clone() };
        assert_eq!(made.picture(), Picture::Made(edit.clone()));
        // Turned once, the file is 300 wide and 400 high, and the crop takes 150 by 240 pixels of it.
        assert!((made.ratio(4.0 / 3.0) - 150.0 / 240.0).abs() < 1e-9);
        assert_eq!(Edits { file: None, ..made.clone() }.picture(), Picture::Drawn, "nothing says how large it is");
        let later = Edits { shown: Some(settings(&json!({ "lens": 3 }))), ..none.clone() };
        assert_eq!((later.picture(), later.ratio(1.5)), (Picture::Drawn, 1.5));
        assert_eq!(Edits { drawn: Some(edit.clone()), ..made }.picture(), Picture::Drawn);
    }

    #[test]
    fn a_turn_needs_only_the_picture_of_the_server() {
        for drawn in [None, Some(settings(&json!({}))), Some(settings(&json!({ "lens": 3 })))] {
            let turned = |quarters| {
                let shown = Settings::turned_by(drawn.as_ref(), quarters);
                Edits { shown, drawn: drawn.clone(), file: None }
            };
            assert_eq!(turned(1).picture(), Picture::Turned(1));
            assert_eq!((turned(1).ratio(1.6), turned(2).ratio(1.6), turned(3).ratio(1.6)), (0.625, 1.6, 0.625));
            let place = FacePlace { left: 0.1, top: 0.2, width: 0.3, height: 0.1 };
            assert_near(turned(1).place(place), [0.7, 0.1, 0.1, 0.3]);
            assert_near(turned(2).place(place), [0.6, 0.7, 0.3, 0.1]);
        }
    }

    #[test]
    fn the_picture_of_before_lies_as_the_photo_does_unless_another_part_shows() {
        let lit = |edit: &PhotoEdit, exposure: f64| {
            Settings::made(None, edit, [json!({ "exposure": exposure }), serde_json::Value::Null])
        };
        let left = crop(0.0, 0.0, 0.5, 1.0);
        let before = |drawn: Option<Settings>, shown| Edits { shown, drawn, file: Some((400, 300)) }.before();
        assert_eq!(before(lit(&left, 0.5), lit(&left, 1.0)), Picture::Drawn);
        assert_eq!(before(lit(&left, 0.5), lit(&left.clone().turned_by(3), 1.0)), Picture::Turned(3));
        assert_eq!(before(lit(&PhotoEdit::none().turned_by(1), 0.5), None), Picture::Turned(3), "back to the file");
        assert_eq!(before(lit(&left, 0.5), None), Picture::Drawn);
        assert_eq!(before(lit(&left, 0.5), lit(&crop(0.0, 0.0, 1.0, 0.5).turned_by(1), 0.5)), Picture::Drawn);
    }

    #[test]
    fn what_the_server_drew_can_be_made_here_as_well() {
        let edit = settings(&json!({}));
        let ready = Edits { shown: Some(edit.clone()), drawn: Some(edit.clone()), file: Some((400, 300)) };
        assert_eq!(ready.of_file(), Some(Picture::Made(edit)));
        assert_eq!(Edits::default().of_file(), Some(Picture::File));
        assert_eq!(Edits { file: None, ..ready.clone() }.of_file(), None);
        let later = Some(settings(&json!({ "lens": 3 })));
        assert_eq!(Edits { shown: later, ..ready }.of_file(), None);
    }

    #[test]
    fn faces_go_along_with_a_crop() {
        let edit = |edit: &PhotoEdit| Settings::with_geometry(None, edit);
        let cropped = Edits { shown: edit(&crop(0.5, 0.0, 0.5, 1.0)), drawn: None, file: Some((400, 300)) };
        assert_near(cropped.place(FacePlace { left: 0.6, top: 0.2, width: 0.1, height: 0.1 }), [0.2, 0.2, 0.2, 0.1]);
        let away = cropped.place(FacePlace { left: 0.1, top: 0.2, width: 0.1, height: 0.1 });
        assert_near(away, [0.0, 0.2, 0.0, 0.1]);
        let back = Edits { shown: None, drawn: edit(&crop(0.5, 0.0, 0.5, 1.0)), file: Some((400, 300)) };
        assert_eq!((back.picture(), back.ratio(2.0 / 3.0)), (Picture::File, 4.0 / 3.0));
        assert_near(back.place(FacePlace { left: 0.2, top: 0.2, width: 0.2, height: 0.1 }), [0.6, 0.2, 0.1, 0.1]);
    }

    #[test]
    fn tells_where_in_the_file_the_picture_is() {
        // Of its top left, top right and bottom left corner.
        let near = |edits: &Edits, expected: [(f64, f64); 3]| {
            let map = edits.in_file();
            let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)].map(|(x, y)| map.point(x, y));
            let far = |(one, other): (&(f64, f64), (f64, f64))| (one.0 - other.0).hypot(one.1 - other.1) > 1e-9;
            assert!(!corners.iter().zip(expected).any(far), "{corners:?}");
        };
        let whole = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)];
        near(&Edits::default(), whole);
        let turned = Edits { shown: Settings::turned_by(None, 1), ..Edits::default() };
        near(&turned, [(0.0, 1.0), (0.0, 0.0), (1.0, 1.0)]);
        let mirrored = PhotoEdit { mirrored: true, ..crop(0.5, 0.25, 0.25, 0.5) };
        let edit = Settings::with_geometry(None, &mirrored);
        let cropped = Edits { shown: edit.clone(), drawn: None, file: Some((400, 300)) };
        near(&cropped, [(0.5, 0.25), (0.25, 0.25), (0.5, 0.75)]);
        near(&Edits { shown: None, drawn: edit, file: Some((400, 300)) }, whole);
        // What only a later version can draw shows as the server drew it last.
        let later = Some(settings(&json!({ "lens": 3 })));
        near(&Edits { shown: later, drawn: None, file: Some((400, 300)) }, whole);
        let straightened = PhotoEdit { straighten: 45.0, ..crop(0.5, 0.5, 0.25, 0.25) };
        let square = Edits { shown: Settings::with_geometry(None, &straightened), drawn: None, file: Some((8, 8)) };
        let side = 0.25 * std::f64::consts::FRAC_1_SQRT_2;
        near(&square, [(0.5, 0.5), (0.5 + side, 0.5 - side), (0.5 + side, 0.5 + side)]);
        let upright = Perspective { vertical: 80.0, horizontal: -30.0 };
        let tilted = PhotoEdit { perspective: Some(upright), ..crop(0.25, 0.25, 0.5, 0.5) }.turned_by(1);
        let edits = Edits { shown: Settings::with_geometry(None, &tilted), drawn: None, file: Some((400, 300)) };
        let place = |x: f64, y: f64| {
            let part = tilted.part_at(CropArea { left: x, top: y, width: 0.0, height: 0.0 }, 400, 300);
            (part.left, part.top)
        };
        near(&edits, [place(0.0, 0.0), place(1.0, 0.0), place(0.0, 1.0)]);
        let (last, expected) = (edits.in_file().point(1.0, 1.0), place(1.0, 1.0));
        assert!((last.0 - expected.0).hypot(last.1 - expected.1) < 1e-9, "all four corners: {last:?}");
    }

    #[test]
    fn the_size_of_a_file_follows_from_what_was_cut_out_of_it() {
        let edit = PhotoEdit { quarter_turns: 1, ..crop(0.0, 0.0, 0.5, 0.25) };
        assert_eq!(file_size(&edit, (150, 100), None), Some((400, 300)));
        assert_eq!(file_size(&edit, (150, 100), Some((301, 402))), Some((402, 301)), "said before its orientation");
        assert_eq!(file_size(&edit, (150, 100), Some((800, 800))), Some((400, 300)), "of another shape");
        assert_eq!(file_size(&edit, (0, 100), Some((0, 0))), None);
    }
}
