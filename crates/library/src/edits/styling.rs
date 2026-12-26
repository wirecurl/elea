//! A look or the correction laid over many photos: fitted to each of them here as on the server, then shown and queued
//! in one step.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use elea_editing::{FittingProblem, Ground, Settings};
use elea_protocol::EditStyle;

use super::looks::problem_of;
use super::{Edited, Source, edited};
use crate::changes::EditRequest;
use crate::model::ImageSize;
use crate::store::MadeEdit;
use crate::{Error, Library, Result, ServerKind};

/// So few photos to a command that the server, which fits them once more, does not keep the other changes waiting.
const STYLED_AT_ONCE: usize = 100;

/// Photos worked on at once; half of the processors stay free for the rest.
fn workers() -> usize {
    (thread::available_parallelism().map_or(1, usize::from) / 2).clamp(1, 4)
}

/// Which of some assets a style can be laid on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stylable {
    pub photos: Vec<i64>,
    pub videos: usize,
    /// Photos with an edit only a later version can draw.
    pub later: usize,
    /// Those in none of the user's libraries, which others show through an album.
    pub others: usize,
}

/// How far [`Library::style_photos`] is, for whoever waits for it on another thread, and the way to end it.
#[derive(Debug, Default)]
pub struct Styling {
    done: AtomicUsize,
    stopped: AtomicBool,
}

impl Styling {
    /// How many photos were looked at.
    #[must_use]
    pub fn done(&self) -> usize {
        self.done.load(Ordering::Relaxed)
    }

    /// Ends it before anything is saved, unless that has happened.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}

/// What came of laying a style over photos.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Styled {
    pub edited: Edited,
    /// The photos it could not be fitted to and why. They are as they were.
    pub missed: Vec<(i64, FittingProblem)>,
}

enum Outcome {
    Made(MadeEdit),
    Missed(i64, FittingProblem),
    /// Or edited by a later version by now.
    Gone,
}

impl Library {
    pub fn stylable(&self, keys: &[i64]) -> Result<Stylable> {
        self.inner.store.stylable(keys)
    }

    /// Lays a style over photos in the place of the one each has, fitted to each of them or, when it is exact, as it
    /// is. Crop, turn and their own light and colour stay. Assets it cannot be laid on are left out. Everything is saved
    /// at once at the end; `None` when `run` was stopped before. Blocks; call it from a worker thread.
    pub fn style_photos(&self, keys: &[i64], style: &EditStyle, run: &Styling) -> Result<Option<Styled>> {
        let session = self.session().ok_or(Error::SignedOut)?;
        if session.file.kind != ServerKind::Elea {
            return Err(Error::Unsupported);
        }
        let is_over = || run.is_stopped() || session.stay.has_ended();
        let request = EditRequest::Style {
            adjustments: Box::new(style.adjustments.clone()),
            name: style.name.clone(),
            strength: style.strength,
            exact: style.exact,
        };
        let mut made: Vec<MadeEdit> = Vec::new();
        let mut missed = Vec::new();
        let mut open = self.stylable(keys)?.photos;
        loop {
            run.done.store(made.len() + missed.len(), Ordering::Relaxed);
            for outcome in self.style_each(&open, style, run, &is_over) {
                match outcome? {
                    Outcome::Made(edit) => made.push(edit),
                    Outcome::Missed(key, problem) => missed.push((key, problem)),
                    Outcome::Gone => {}
                }
            }
            if run.is_stopped() {
                return Ok(None);
            }
            let queue = || self.inner.store.enqueue_made(&made, STYLED_AT_ONCE, &request);
            match session.stay.keep(queue).ok_or(Error::SignedOut)?? {
                Ok(undo) => {
                    self.queued();
                    return Ok(Some(Styled { edited: edited(&undo)?, missed }));
                }
                // Edited meanwhile, so their light, their crop or both are others now.
                Err(changed) => {
                    made.retain(|edit| !changed.contains(&edit.key));
                    open = changed;
                }
            }
        }
    }

    /// The edit of each photo with the style; fewer once it is over.
    fn style_each(
        &self,
        keys: &[i64],
        style: &EditStyle,
        run: &Styling,
        is_over: &(impl Fn() -> bool + Sync),
    ) -> Vec<Result<Outcome>> {
        let next = AtomicUsize::new(0);
        // Each further photo would wait as long in vain.
        let is_offline = AtomicBool::new(false);
        let (sender, found) = mpsc::channel();
        thread::scope(|scope| {
            for _ in 0..workers().min(keys.len()) {
                let sender = sender.clone();
                scope.spawn(|| {
                    let sender = sender;
                    while !is_over() {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&key) = keys.get(index) else { return };
                        let source = if is_offline.load(Ordering::Relaxed) { Source::Cache } else { Source::Anywhere };
                        let made = self.styled(key, style, source);
                        if matches!(made, Ok(Outcome::Missed(_, FittingProblem::Offline))) {
                            is_offline.store(true, Ordering::Relaxed);
                        }
                        run.done.fetch_add(1, Ordering::Relaxed);
                        // The other end outlives this.
                        let _ = sender.send((index, made));
                    }
                });
            }
        });
        drop(sender);
        let mut found: Vec<_> = found.into_iter().collect();
        found.sort_by_key(|(index, _)| *index);
        found.into_iter().map(|(_, found)| found).collect()
    }

    fn styled(&self, key: i64, style: &EditStyle, source: Source) -> Result<Outcome> {
        let Some(photo) = self.inner.store.photo_source(key)? else { return Ok(Outcome::Gone) };
        if photo.edits.shown.as_ref().is_some_and(Settings::is_beyond_the_desktop) {
            return Ok(Outcome::Gone);
        }
        let before = photo.edits.shown.clone();
        let made = |style: Option<EditStyle>| match style {
            Some(style) => {
                let after = Settings::styled(before.as_ref(), style);
                Outcome::Made(MadeEdit { key, before: before.clone(), after })
            }
            None => Outcome::Missed(key, FittingProblem::Failed),
        };
        if style.exact {
            // Of the size only the crop depends on.
            return Ok(made(Ground::of(before.as_ref(), (1, 1)).laid(style.clone(), None, None)));
        }
        let thumbnail = match self.file_picture(source, &photo, ImageSize::Regular) {
            Ok(thumbnail) => thumbnail,
            Err(error) => return Ok(Outcome::Missed(key, problem_of(&error))),
        };
        let size = photo.edits.file.unwrap_or((thumbnail.width, thumbnail.height));
        let ground = Ground::of(before.as_ref(), size);
        let table = match ground.table_for(&style.adjustments).map(|sha256| self.look(sha256, source)).transpose() {
            Ok(table) => table,
            Err(problem) => return Ok(Outcome::Missed(key, problem)),
        };
        Ok(made(ground.laid(style.clone(), Some(&thumbnail), table.as_ref())))
    }
}
