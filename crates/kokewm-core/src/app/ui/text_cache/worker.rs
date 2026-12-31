// SPDX-License-Identifier: GPL-3.0-or-later
//! The text worker as the decorations use it (ADR-031 decision 18; m6-plan 3 の 26, 4.2):
//! started on its first use with the session's fonts; once a loop it is sent the text
//! cache's requests and the shapes the layouts estimated, and what it answered goes into the
//! cache; the layouts measure from the shapes it answered ([`TextService::measure`]).
//!
//! A layout that estimated a run (its shape had not come) is laid out again once the shape
//! comes: [`Exchanged::remeasure`] says when (a shape the layouts asked for came, or new
//! fonts loaded, under which every measure is an estimate again).
//!
//! The layout worker measures from a copy of the measures the polls learned (m7-plan C16-4):
//! after every poll the service notes what it learned ([`TextService::take_notes`], for the
//! copy, in order), and a copy starts from what was learned so far
//! ([`TextService::measure_copy`]).
//!
//! The worker starts on the first request or measure, never at the session's start: a
//! session (or a test) that draws no decoration's text reads no font. Tests read the bundled
//! fonts only (ADR-031 decision 20): [`session_fonts`]. Other fonts (`[ui]`'s families,
//! `--font-dir`) reach a worker that runs as a load of a new epoch
//! ([`TextService::set_fonts`]).

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use calloop::LoopHandle;
use calloop::ping::make_ping;
use koke_text::{
    Families, FontLibrary, LearnedMeasures, Measure, Polled, RasterSpec, SlotKey, TextRequest,
    TextStyle, TextWorker, Wake, WorkerLimits,
};

use super::measure::{LayoutMeasure, MeasureCopy, MeasureFeed, MeasureNote, ShapeMeasures};
use super::{TextCache, slot_owner};
use crate::app::fontconfig::Fontconfig;
use crate::wm::WindowId;

/// The owner of the layouts' shape requests: no window's ([`slot_owner`] of a window has a
/// generation from 1, and its index is a table's).
const LAYOUTS: u64 = u64::MAX;

/// What one [`TextService::exchange`] brought.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Exchanged {
    /// The requests sent.
    pub(crate) asked: usize,
    /// The results taken.
    pub(crate) results: usize,
    /// The layouts that estimated a run are to be made again: a shape they asked for came,
    /// or fonts loaded.
    pub(crate) remeasure: bool,
    /// The bytes the worker's text shadows' work area keeps between masks
    /// (`koke_text::Accounts::shadow_work`; m8-plan 3.1).
    pub(crate) shadow_work: usize,
    /// A holder no longer draws what it drew ([`TextCache::take_results`]: a mask past one
    /// raster's bounds let go of the mask before it; an earlier text, once nothing comes in its
    /// place): the outputs are to draw again.
    pub(crate) unshown: bool,
}

/// The text worker of the decorations, started on its first use.
pub(crate) struct TextService {
    fonts: Option<FontLibrary>,
    limits: WorkerLimits,
    worker: Option<TextWorker>,
    wake: Option<Wake>,
    estimated: EstimatedRuns,
    next_run: u32,
    gone: bool,
    feed: MeasureFeed,
    notes: Vec<MeasureNote>,
    #[cfg(all(test, feature = "gpu-tests"))]
    answers_held: bool,
}

impl std::fmt::Debug for TextService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextService")
            .field("started", &self.worker.is_some())
            .field("estimated", &self.estimated.len())
            .field("notes", &self.notes.len())
            .finish_non_exhaustive()
    }
}

/// The runs the layouts estimated since the last exchange, each once, in the order they came.
/// A result of a large tree estimates thousands (every text of a tree whose shapes have not
/// come): a set keeps taking them linear (m7-plan C16-6).
#[derive(Default)]
struct EstimatedRuns {
    runs: Vec<TextRequest>,
    seen: HashSet<RunKey>,
}

/// What makes two estimated runs the same request: [`TextRequest`]'s equality, its room by its
/// bits (a zero of either sign is one room).
#[derive(PartialEq, Eq, Hash)]
struct RunKey {
    text: String,
    style: TextStyle,
    max_width: u32,
    raster: Option<RasterSpec>,
}

impl RunKey {
    fn of(run: &TextRequest) -> Self {
        Self {
            text: run.text.clone(),
            style: run.style.clone(),
            max_width: if run.max_width == 0.0 {
                0
            } else {
                run.max_width.to_bits()
            },
            raster: run.raster,
        }
    }
}

impl EstimatedRuns {
    /// Keeps `run` unless it is kept already.
    fn push(&mut self, run: TextRequest) {
        if self.seen.insert(RunKey::of(&run)) {
            self.runs.push(run);
        }
    }

    fn len(&self) -> usize {
        self.runs.len()
    }

    fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// The runs kept, in their order; none is kept after.
    fn drain(&mut self) -> std::vec::Drain<'_, TextRequest> {
        self.seen.clear();
        self.runs.drain(..)
    }
}

/// A layout's measures while no worker answers: no width, the line's height (as the worker's
/// measures before any shape came).
struct NoShapes;

impl ShapeMeasures for NoShapes {
    fn measure(&self, _text: &str, style: &TextStyle, _room: f32) -> Measure {
        Measure {
            width: 0.0,
            height: style.line_height(),
            baseline: style.size(),
            exact: false,
        }
    }
}

impl TextService {
    /// A service that starts a worker of `fonts` within `limits` on its first use.
    pub(crate) fn new(fonts: FontLibrary, limits: WorkerLimits) -> Self {
        Self {
            fonts: Some(fonts),
            limits,
            worker: None,
            wake: None,
            estimated: EstimatedRuns::default(),
            next_run: 0,
            gone: false,
            feed: MeasureFeed::default(),
            notes: Vec::new(),
            #[cfg(all(test, feature = "gpu-tests"))]
            answers_held: false,
        }
    }

    /// A measure for one layout: its runs measured from the shapes answered so far, those it
    /// estimates listed ([`LayoutMeasure::into_inexact`], for [`Self::estimated`]). It starts
    /// no worker (the loop measures every layout with it): an estimated run's shape, asked
    /// for at the next exchange, does.
    pub(crate) fn measure(&mut self) -> LayoutMeasure<'_, dyn ShapeMeasures + '_> {
        match &self.worker {
            Some(worker) => LayoutMeasure::new(worker as &dyn ShapeMeasures),
            None => LayoutMeasure::new(&NoShapes as &dyn ShapeMeasures),
        }
    }

    /// The runs a layout estimated: their shapes are asked for at the next exchange.
    pub(crate) fn estimated(&mut self, runs: Vec<TextRequest>) {
        for run in runs {
            self.estimated.push(run);
        }
    }

    /// Once a loop: cancels the slots of the holders `cache` let go of, sends its requests and
    /// the estimated runs to the worker (starting it if anything is asked), and takes what it
    /// answered into `cache`.
    pub(crate) fn exchange<T: Clone>(&mut self, cache: &mut TextCache<T>) -> Exchanged {
        let cancelled = cache.take_cancelled();
        if let Some(worker) = &mut self.worker {
            for slot in cancelled {
                worker.cancel(slot);
            }
        }
        let requests = cache.take_requests();
        if requests.is_empty() && self.estimated.is_empty() && self.worker.is_none() {
            return Exchanged::default();
        }
        self.start();
        let Some(worker) = &mut self.worker else {
            drop(self.estimated.drain());
            return Exchanged {
                unshown: cache.unanswered(),
                ..Exchanged::default()
            };
        };
        let asked = requests.len() + self.estimated.len();
        for (slot, request) in requests {
            worker.request(slot, request);
        }
        for request in self.estimated.drain() {
            let slot = SlotKey {
                owner: LAYOUTS,
                run: self.next_run,
            };
            self.next_run = self.next_run.wrapping_add(1);
            worker.request(slot, request);
        }
        #[cfg(all(test, feature = "gpu-tests"))]
        if self.answers_held {
            return Exchanged {
                asked,
                ..Exchanged::default()
            };
        }
        let polled: Polled = worker.poll();
        self.notes.extend(self.feed.note(worker.last_learned()));
        if !self.gone && !worker.is_alive() {
            self.gone = true;
            tracing::warn!("the text worker stopped: the decorations' texts are not drawn");
        }
        let results = polled.results.len();
        let remeasure =
            polled.fonts.is_some() || polled.results.iter().any(|r| r.slot.owner == LAYOUTS);
        let shadow_work = worker.accounts().shadow_work.bytes;
        let mut unshown = cache.take_results(polled);
        if self.gone {
            unshown |= cache.unanswered();
        }
        Exchanged {
            asked,
            results,
            remeasure,
            shadow_work,
            unshown,
        }
    }

    /// Sends the worker what `cache` asked since the last exchange (the cancels of the holders
    /// it let go of first; starting the worker if anything is asked) without taking any answer:
    /// the answers wait for the next exchange, the worker waking the loop for them. For what
    /// is asked after the loop's exchange, when no later loop may come for it (a hidden
    /// window's share: judgment-log 144.7).
    pub(crate) fn send<T: Clone>(&mut self, cache: &mut TextCache<T>) {
        let cancelled = cache.take_cancelled();
        let requests = cache.take_requests();
        if !requests.is_empty() {
            self.start();
        }
        let Some(worker) = &mut self.worker else {
            return;
        };
        for slot in cancelled {
            worker.cancel(slot);
        }
        for (slot, request) in requests {
            worker.request(slot, request);
        }
    }

    /// What the polls learned since the last call, a note a poll that changed the measures,
    /// in their order (for the layout worker's copy: `MeasureCopy::apply`).
    pub(crate) fn take_notes(&mut self) -> Vec<MeasureNote> {
        std::mem::take(&mut self.notes)
    }

    /// A copy of the measures learned so far (none before the worker starts), for the layout
    /// worker to measure from; the notes taken after it follow it.
    pub(crate) fn measure_copy(&self) -> MeasureCopy {
        match &self.worker {
            Some(worker) => self.feed.start(worker.learned_measures()),
            None => self.feed.start(&LearnedMeasures::default()),
        }
    }

    /// The fonts are `fonts` from now on: those the worker starts with, or, once it runs, a
    /// load of them at a new epoch (every shape and raster is made again).
    pub(crate) fn set_fonts(&mut self, fonts: FontLibrary) {
        match &mut self.worker {
            Some(worker) => worker.load_fonts(fonts),
            None => self.fonts = Some(fonts),
        }
    }

    /// The fonts the worker is to start with, until it starts.
    #[cfg(test)]
    pub(crate) fn fonts_to_start(&self) -> Option<&FontLibrary> {
        self.fonts.as_ref()
    }

    /// The worker, once started, calls `wake` whenever it has something for the next
    /// exchange (a worker already started keeps the wake it was started with).
    pub(crate) fn set_wake(&mut self, wake: Wake) {
        self.wake = Some(wake);
    }

    /// Cancels `window`'s requests (unmapped).
    pub(crate) fn cancel_window(&mut self, window: WindowId) {
        if let Some(worker) = &mut self.worker {
            worker.cancel_owner(slot_owner(window));
        }
    }

    /// Whether the worker's answers wait for a later exchange, as if it were slow, for tests.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn hold_answers(&mut self, held: bool) {
        self.answers_held = held;
    }

    /// Whether every request was answered, and every answer taken that is not held.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn idle(&self) -> bool {
        self.worker.as_ref().is_none_or(|worker| {
            // A request counts until its answer is taken.
            let accounts = worker.accounts();
            let held = if self.answers_held {
                accounts.results.count
            } else {
                0
            };
            accounts.requests.count == held
        })
    }

    /// Whether the worker runs.
    #[cfg(test)]
    pub(crate) fn started(&self) -> bool {
        self.worker.is_some()
    }

    /// The worker's accounts, once it runs.
    #[cfg(test)]
    pub(crate) fn accounts(&self) -> Option<koke_text::Accounts> {
        self.worker.as_ref().map(TextWorker::accounts)
    }

    /// Whether nothing the layouts asked for is still to come, for the tests that put a
    /// decoration of their own over the emergency frame: the worker's fonts are loaded and
    /// every request made of it was answered.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn answered(&self) -> bool {
        self.estimated.is_empty()
            && self.worker.as_ref().is_some_and(|worker| {
                let accounts = worker.accounts();
                worker.learned_measures().epoch() != koke_text::FontEpoch::NONE
                    && [accounts.requests, accounts.in_flight, accounts.results]
                        .iter()
                        .all(|usage| usage.count == 0)
            })
    }

    fn start(&mut self) {
        let Some(fonts) = self.fonts.take() else {
            return;
        };
        let wake = self
            .wake
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(|| {}));
        match TextWorker::spawn_waking(fonts, self.limits, wake) {
            Ok(worker) => self.worker = Some(worker),
            Err(e) => tracing::warn!(%e, "the decorations' texts are not drawn"),
        }
    }
}

/// A wake of `handle`'s loop for the text worker (CP-M6-3 G3-2): a ping whose event does
/// nothing but end the loop's wait; the loop's end then takes the worker's answers
/// (`State::run_ui_paint`).
pub(crate) fn loop_wake<D: 'static>(
    handle: &LoopHandle<'static, D>,
) -> Result<Wake, calloop::Error> {
    let (ping, source) = make_ping().map_err(calloop::Error::IoError)?;
    handle
        .insert_source(source, |(), (), _| {})
        .map_err(|e| e.error)?;
    Ok(Arc::new(move || ping.ping()))
}

/// The fonts of the session's decorations (ADR-031 decision 20; m6-plan 3 の 37), the
/// generic names mapped to `families` (`[ui]`): the fonts of `dir` alone when given
/// (`--font-dir`: the e2e's bundled test fonts), else those fontconfig chooses for the locale
/// of `LC_ALL`, `LC_CTYPE` or `LANG`; in this crate's tests the bundled test fonts only.
pub(crate) fn session_fonts(families: Families, dir: Option<&Path>) -> FontLibrary {
    session_fonts_in(
        &session_locale(|name| std::env::var(name).ok()),
        families,
        dir,
    )
}

/// [`session_fonts`] for `locale` in place of the environment's.
pub(crate) fn session_fonts_in(
    locale: &str,
    families: Families,
    dir: Option<&Path>,
) -> FontLibrary {
    let library = match dir {
        Some(dir) => FontLibrary::from_dirs([dir.to_path_buf()], locale),
        None if cfg!(test) => {
            let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../koke-text/tests/fonts");
            FontLibrary::from_dirs([bundled], locale)
        }
        None => FontLibrary::matched(Arc::new(Fontconfig), locale),
    };
    library.with_families(families)
}

/// The locale whose fonts the decorations' texts take (Han's forms among them), from the
/// environment's `var`: the character classification's, as fontconfig takes it (the first
/// set of `LC_ALL`, `LC_CTYPE` and `LANG`; not the messages' `LC_MESSAGES`), else
/// `en_US.UTF-8`.
pub(crate) fn session_locale(var: impl Fn(&str) -> Option<String>) -> String {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .filter_map(var)
        .find(|v| !v.is_empty())
        .unwrap_or_else(|| "en_US.UTF-8".to_owned())
}

#[cfg(test)]
mod tests;
