//! Editing photos: their turn, crop, light and colour, without a store, a network or a file. The desktop app and the
//! phone share it, so both find the settings the server would.

mod colour;
mod darkroom;
mod draft;
pub mod draw;
mod editor;
mod history;
mod looks;
pub mod masks;
mod picture;
mod raster;
mod recent;
mod settings;
pub mod stroke;

pub use colour::{Channel, ColorPart, Colour, Section, Setting};
pub use darkroom::{Coverages, Darkroom, Development};
pub use draft::{Grip, Ratio, Rect, Tilt};
pub use editor::{CopiedColour, Editor, EditorState, EditorStep, Finish, MaskPart, steps_of};
pub use history::{Phrase, Stage, StyleWords, Version, Words, history_of, versions, words_of};
pub use looks::{Fitting, FittingProblem, Ground, Offer, Preset, Presets, Sitting, without_exposure};
pub use picture::{Edits, Picture, file_size};
pub use raster::{Image, SizeMismatch, bounded, raster, scaled};
pub use recent::Recent;
pub use settings::Settings;
