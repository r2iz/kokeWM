// SPDX-License-Identifier: GPL-3.0-or-later
//! One screenshot operation (m6-plan 4.6, 3 の 56; PR-21): a pick on kokeWM's own UI, from
//! the D-Bus call that asks for it to its one answer. [`ScreenshotOp`] holds the UI's phase
//! and the answer; whatever ends it, the caller is answered exactly once, and never after
//! its answer (or its withdrawal).
//!
//! `Waiting` (an overview mode closes first) → `Active` (the cover shows, the mode owns the
//! input) → `Producing` (the picture is read back and written; [`PickKind::Screenshot`]
//! alone) → `Done`. An area or a color is answered as it is picked, and the operation is done
//! at its next [`ScreenshotOp::settle`] (`Active` → `Done`), as it is once its picture is
//! written: whatever answered it, `State` hears of its end there.
//!
//! | Ends | Waiting, Active | Producing |
//! |---|---|---|
//! | the picture written ([`PictureAnswer::deliver`]) | — | `Ok(Picked::Screenshot(path))` |
//! | an area or a color picked ([`ScreenshotOp::pick`]) | `Ok(picked)` (Active) | — |
//! | Escape, a right click ([`Ending::Cancelled`]) | `Err(Cancelled)` | — (the input is no longer the mode's) |
//! | the lock, leaving the VT, the device's rebuild, an output's going ([`Ending::Aborted`]) | `Err(Cancelled)` | `Err(Failed)`: the read back is dropped |
//! | the picture cannot be made ([`PictureAnswer::deliver`], or its writer ends without it) | — | `Err(Failed)` |
//! | a color cannot be read back ([`ScreenshotOp::fail`]; m6-plan X4) | `Err(Failed)` (Active) | — |
//! | the caller went ([`Ending::CallerGone`]) | no answer | no answer; a file written is removed |
//!
//! The answer is shared with the thread that writes the picture ([`PictureAnswer`]): whoever
//! takes it first answers, and a picture written after the answer (or the withdrawal) is
//! removed. A picture that was the answer is told to the loop with what it is
//! ([`PictureFacts`], [`ScreenshotOp::answered_picture`]: m6-s11 2.1's s11-screenshot).

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use koke_dbus::Answer;
use koke_dbus::mutter::{PickError, PickId, PickKind, PickRequest, PickResult, Picked, ShotResult};

/// Where an operation is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// An overview mode closes first; the operation owns the input already.
    Waiting,
    /// The cover shows and the mode owns the keyboard and the pointer.
    Active,
    /// The picture chosen is read back and written; the input is the clients' again.
    Producing,
    /// Answered, or withdrawn.
    Done,
}

/// What ends an operation at once, before the user picked or while its picture is made.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Abort {
    /// The session locked.
    Lock,
    /// kokeWM's VT was left.
    VtLeft,
    /// The device was lost and rebuilt.
    Rebuilt,
    /// An output went.
    OutputGone,
}

impl Abort {
    fn why(self) -> &'static str {
        match self {
            Self::Lock => "the session locked",
            Self::VtLeft => "the VT was left",
            Self::Rebuilt => "the device was lost",
            Self::OutputGone => "an output went",
        }
    }
}

/// How an operation ends other than by its result.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ending {
    /// The user cancelled (Escape, a right click).
    Cancelled,
    /// The compositor ended it (see [`Abort`]).
    Aborted(Abort),
    /// The caller left the bus, or stopped waiting.
    CallerGone,
}

/// The one answer of an operation, shared by the loop and the thread that writes its
/// picture: whoever takes it first answers (or withdraws it), the others find it taken.
#[derive(Clone, Debug)]
struct OnceAnswer(Arc<Mutex<Option<Answer<PickResult>>>>);

impl OnceAnswer {
    /// The answer `answer`, not taken yet.
    fn new(answer: Answer<PickResult>) -> Self {
        Self(Arc::new(Mutex::new(Some(answer))))
    }

    /// Takes the answer, if nobody did.
    fn take(&self) -> Option<Answer<PickResult>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Answers `result` unless the answer is taken: whether the caller got it.
    fn send(&self, result: PickResult) -> bool {
        self.take().is_some_and(|answer| answer.send(result))
    }

    /// Withdraws the answer unsent (the caller went).
    fn withdraw(&self) {
        self.take();
    }

    /// Whether the answer was taken (sent or withdrawn).
    fn is_taken(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }

    /// Whether the caller stopped waiting while the answer is not taken.
    fn is_abandoned(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(Answer::is_abandoned)
    }
}

/// What a picture is (m6-plan 3 の 56), as kokeWM's log tells the one an operation answered
/// (m6-s11 2.1's s11-screenshot): its size in pixels and its scale, the logical size of the
/// area it shows, and the outputs under that area with their scales.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PictureFacts {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Its pixels per logical pixel.
    pub(crate) scale: f64,
    /// The area's width and height, in logical pixels.
    pub(crate) logical: (i32, i32),
    /// The outputs under the area: their connectors' names and their scales.
    pub(crate) outputs: Vec<(String, f64)>,
}

impl PictureFacts {
    /// The outputs as the log writes them: `NAME@SCALE`, comma-separated.
    pub(crate) fn outputs_text(&self) -> String {
        self.outputs
            .iter()
            .map(|(name, scale)| format!("{name}@{scale}"))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// The facts of the picture an operation answered, once it was answered (shared by the
/// operation and its writer).
type Told = Arc<Mutex<Option<PictureFacts>>>;

/// The answer as the writer of an operation's picture holds it: it delivers the picture
/// once ([`Self::deliver`]); dropped without it (its thread could not start, or panicked),
/// the operation fails, unless its caller went.
#[derive(Debug)]
pub(crate) struct PictureAnswer {
    answer: OnceAnswer,
    told: Told,
}

impl PictureAnswer {
    /// Whether nobody takes the picture any more (the operation ended, or its caller went).
    pub(crate) fn is_unwanted(&self) -> bool {
        self.answer.is_taken() || self.answer.is_abandoned()
    }

    /// The writer is done with `written`: the file is the answer, or removed when nobody
    /// takes it (the operation ended first, or the caller went); a failure is the answer's
    /// error, if it is not taken. A file that is the answer is told with `facts`, if given:
    /// by the time the operation sees its answer taken, what it is told is there.
    pub(crate) fn deliver(self, written: ShotResult, facts: Option<PictureFacts>) {
        match written {
            Ok(path) => {
                let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
                if self.answer.send(Ok(Picked::Screenshot(path.clone()))) {
                    *told = facts;
                } else {
                    remove(&path);
                }
            }
            Err(e) => {
                self.answer.send(Err(PickError::Failed(e.0)));
            }
        }
    }
}

impl Drop for PictureAnswer {
    fn drop(&mut self) {
        if !self.answer.is_abandoned() {
            self.answer.send(Err(PickError::Failed(
                "the picture's writer ended without it".into(),
            )));
        }
    }
}

/// Removes the picture at `path`, written for nobody.
fn remove(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => tracing::info!(path = %path.display(), "a picture nobody takes is removed"),
        Err(e) => {
            tracing::warn!(%e, path = %path.display(), "cannot remove a picture nobody takes")
        }
    }
}

/// One operation: its phase and its one answer.
#[derive(Debug)]
pub(crate) struct ScreenshotOp {
    id: PickId,
    kind: PickKind,
    phase: Phase,
    answer: OnceAnswer,
    told: Told,
}

impl ScreenshotOp {
    /// The operation `request` asks for, answered through `answer`; it waits for an overview
    /// mode to close first.
    pub(crate) fn new(request: PickRequest, answer: Answer<PickResult>) -> Self {
        Self {
            id: request.id,
            kind: request.kind,
            phase: Phase::Waiting,
            answer: OnceAnswer::new(answer),
            told: Told::default(),
        }
    }

    /// Its id.
    pub(crate) fn id(&self) -> PickId {
        self.id
    }

    /// What the user picks.
    pub(crate) fn kind(&self) -> PickKind {
        self.kind
    }

    /// Where it is.
    pub(crate) fn phase(&self) -> Phase {
        self.phase
    }

    /// Whether it owns the input: from its start until it is chosen or ends.
    pub(crate) fn owns_input(&self) -> bool {
        matches!(self.phase, Phase::Waiting | Phase::Active)
    }

    /// No overview mode is open any more: the waiting operation is active (true).
    pub(crate) fn opened(&mut self) -> bool {
        if self.phase != Phase::Waiting {
            return false;
        }
        self.phase = Phase::Active;
        true
    }

    /// The user chose the picture of a [`PickKind::Screenshot`] while it is active: it is
    /// made now (`Producing`), and answered through the answer its writer is handed
    /// ([`Self::answer`]). False for another kind or another phase.
    pub(crate) fn produce(&mut self) -> bool {
        if self.phase != Phase::Active || self.kind != PickKind::Screenshot {
            return false;
        }
        self.phase = Phase::Producing;
        true
    }

    /// The user picked `picked` (an area or a color, of the operation's kind) while it is
    /// active: it is the answer, and the operation is done at the next [`Self::settle`] (which
    /// returns `Active`). Whether its caller got it: false for another kind or another phase,
    /// and for a caller that stopped waiting (the operation is done all the same; CP-M6-R
    /// R1-3).
    pub(crate) fn pick(&mut self, picked: Picked) -> bool {
        let fits = matches!(
            (self.kind, &picked),
            (PickKind::Area, Picked::Area(_)) | (PickKind::Color, Picked::Color(_))
        );
        if self.phase != Phase::Active || !fits || self.answer.is_taken() {
            return false;
        }
        self.answer.send(Ok(picked))
    }

    /// What the user picked cannot be made while it is active (a color that cannot be read
    /// back, m6-plan X4): the error `why` is the answer, and the operation is done at the next
    /// [`Self::settle`] (which returns `Active`). Whether its caller got it: false in another
    /// phase, once answered, and for a caller that stopped waiting.
    pub(crate) fn fail(&mut self, why: &str) -> bool {
        if self.phase != Phase::Active || self.answer.is_taken() {
            return false;
        }
        self.answer.send(Err(PickError::Failed(why.into())))
    }

    /// `ending` ends it (see the module's table): the phase it was in, if it ended now.
    pub(crate) fn end(&mut self, ending: Ending) -> Option<Phase> {
        let was = self.phase;
        let answer = match (was, ending) {
            (Phase::Done, _) | (Phase::Producing, Ending::Cancelled) => return None,
            (_, Ending::CallerGone) => None,
            (Phase::Waiting | Phase::Active, Ending::Cancelled | Ending::Aborted(_)) => {
                Some(Err(PickError::Cancelled))
            }
            (Phase::Producing, Ending::Aborted(why)) => {
                Some(Err(PickError::Failed(why.why().into())))
            }
        };
        match answer {
            Some(result) => {
                self.answer.send(result);
            }
            None => self.answer.withdraw(),
        }
        self.phase = Phase::Done;
        Some(was)
    }

    /// Takes in what happened to the answer meanwhile: the writer answered (it is done), or
    /// the caller stopped waiting (it ends, unanswered). The phase it was in, if it ended
    /// now.
    pub(crate) fn settle(&mut self) -> Option<Phase> {
        if self.phase == Phase::Done {
            return None;
        }
        if self.answer.is_abandoned() {
            return self.end(Ending::CallerGone);
        }
        if !self.answer.is_taken() {
            return None;
        }
        let was = self.phase;
        self.phase = Phase::Done;
        Some(was)
    }

    /// The answer, for the writer of its picture (one: dropping it undelivered fails the
    /// operation).
    pub(crate) fn answer(&self) -> PictureAnswer {
        PictureAnswer {
            answer: self.answer.clone(),
            told: Arc::clone(&self.told),
        }
    }

    /// What the picture it was answered with is, if its writer answered it with one and told
    /// it ([`PictureAnswer::deliver`]).
    pub(crate) fn answered_picture(&self) -> Option<PictureFacts> {
        self.told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests;
