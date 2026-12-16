// SPDX-License-Identifier: GPL-3.0-or-later
//! Test support (feature `testing`): a fake compositor behind the faces, and a
//! [`MutterHandle`] whose notices a test reads instead of a D-Bus thread.

use std::any::Any;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::{Mutex, PoisonError};

use super::{
    CastId, CastRequest, CastStarted, DisplayState, MutterBackend, MutterHandle, Notice, PickId,
    PickRequest, PickResult, ShotError, ShotRequest, ShotResult, WindowEntry,
};
use crate::{Answer, Reply};

/// How a [`FakeMutterBackend`] answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FakeAnswers {
    /// At once, with its state.
    Answer,
    /// Never: each question is kept unanswered (its caller's deadline passes).
    Never,
    /// Each question is dropped unanswered (a compositor going away).
    Drop,
}

/// A compositor whose monitors are a fixed [`DisplayState`] (until [`Self::set_state`]) and
/// whose windows a fixed list (until [`Self::set_windows`]); it serves each connection it
/// opens for the portal's dialogs by keeping its end ([`Self::served_connections`]),
/// records the screenshots asked of it ([`Self::shots`]), each answered as
/// [`Self::set_shot_result`] says, keeps each pick unanswered for the test to answer
/// ([`Self::take_picks`]) and records the picks withdrawn ([`Self::abandoned_picks`]), and
/// what it is told of the idle holds ([`Self::idle_holds_told`]).
#[derive(Debug)]
pub struct FakeMutterBackend {
    state: Mutex<DisplayState>,
    windows: Mutex<Vec<WindowEntry>>,
    answers: FakeAnswers,
    unanswered: Mutex<Vec<Box<dyn Any + Send>>>,
    served: Mutex<Vec<UnixStream>>,
    /// The casts asked for and not stopped, and those stopped.
    casts: Mutex<(Vec<CastRequest>, Vec<CastId>)>,
    shots: Mutex<Vec<ShotRequest>>,
    shot_result: Mutex<ShotResult>,
    picks: Mutex<Vec<(PickRequest, Answer<PickResult>)>>,
    abandoned: Mutex<Vec<PickId>>,
    holds: Mutex<Vec<usize>>,
}

impl FakeMutterBackend {
    /// A compositor showing `state` and no window, answering as `answers` says.
    pub fn new(state: DisplayState, answers: FakeAnswers) -> Self {
        Self {
            state: Mutex::new(state),
            windows: Mutex::new(Vec::new()),
            answers,
            unanswered: Mutex::new(Vec::new()),
            served: Mutex::new(Vec::new()),
            casts: Mutex::new((Vec::new(), Vec::new())),
            shots: Mutex::new(Vec::new()),
            shot_result: Mutex::new(Err(ShotError("no shot result is set".into()))),
            picks: Mutex::new(Vec::new()),
            abandoned: Mutex::new(Vec::new()),
            holds: Mutex::new(Vec::new()),
        }
    }

    /// Answers each screenshot with `result` from now on.
    pub fn set_shot_result(&self, result: ShotResult) {
        *self
            .shot_result
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = result;
    }

    /// The screenshots asked for so far.
    pub fn shots(&self) -> Vec<ShotRequest> {
        self.shots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The picks asked for and not taken yet, with their answers; they are taken.
    pub fn take_picks(&self) -> Vec<(PickRequest, Answer<PickResult>)> {
        std::mem::take(&mut *self.picks.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The picks told withdrawn so far, in order.
    pub fn abandoned_picks(&self) -> Vec<PickId> {
        self.abandoned
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The counts of idle holds it was told so far, in order.
    pub fn idle_holds_told(&self) -> Vec<usize> {
        self.holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The casts started and not stopped.
    pub fn casts(&self) -> Vec<CastRequest> {
        self.casts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .clone()
    }

    /// The casts stopped so far.
    pub fn stopped_casts(&self) -> Vec<CastId> {
        self.casts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .clone()
    }

    /// Shows `state` from now on.
    pub fn set_state(&self, state: DisplayState) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }

    /// Shows `windows` from now on.
    pub fn set_windows(&self, windows: Vec<WindowEntry>) {
        *self.windows.lock().unwrap_or_else(PoisonError::into_inner) = windows;
    }

    /// The compositor's ends of the connections opened for the portal's dialogs so far;
    /// they are taken.
    pub fn served_connections(&self) -> Vec<UnixStream> {
        std::mem::take(&mut *self.served.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// A reply as [`FakeAnswers`] says, with `value()` when it answers.
    fn reply<T: Send + 'static>(&self, value: impl FnOnce() -> T) -> Reply<T> {
        match self.answers {
            FakeAnswers::Answer => Reply::ready(value()),
            FakeAnswers::Never => {
                let (answer, reply) = Reply::<T>::channel();
                self.unanswered
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(Box::new(answer));
                reply
            }
            FakeAnswers::Drop => Reply::channel().1,
        }
    }
}

impl MutterBackend for FakeMutterBackend {
    fn display_state(&self) -> Reply<DisplayState> {
        self.reply(|| {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        })
    }

    fn windows(&self) -> Reply<Vec<WindowEntry>> {
        self.reply(|| {
            self.windows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        })
    }

    fn open_service_connection(&self) -> Reply<OwnedFd> {
        if self.answers != FakeAnswers::Answer {
            return self.reply(|| unreachable!("answered only by FakeAnswers::Answer"));
        }
        match UnixStream::pair() {
            Ok((served, client)) => {
                self.served
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(served);
                Reply::ready(OwnedFd::from(client))
            }
            Err(_) => Reply::channel().1,
        }
    }

    /// Starts each cast on the node numbered as its id (plus 100).
    fn start_cast(&self, request: CastRequest) -> Reply<CastStarted> {
        let node = u32::try_from(request.id.get()).unwrap_or(u32::MAX - 100) + 100;
        if self.answers == FakeAnswers::Answer {
            self.casts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .0
                .push(request);
        }
        self.reply(|| CastStarted { node })
    }

    fn stop_cast(&self, id: CastId) {
        let mut casts = self.casts.lock().unwrap_or_else(PoisonError::into_inner);
        casts.0.retain(|c| c.id != id);
        casts.1.push(id);
    }

    fn screenshot(&self, request: ShotRequest) -> Reply<ShotResult> {
        self.shots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request);
        self.reply(|| {
            match &*self
                .shot_result
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
            {
                Ok(path) => Ok(path.clone()),
                Err(e) => Err(ShotError(e.0.clone())),
            }
        })
    }

    /// Keeps the pick for the test to answer ([`Self::take_picks`]), however it answers the
    /// rest.
    fn pick(&self, request: PickRequest) -> Reply<PickResult> {
        let (answer, reply) = Reply::channel();
        self.picks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((request, answer));
        reply
    }

    fn pick_abandoned(&self, id: PickId) {
        self.abandoned
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(id);
    }

    fn idle_holds(&self, holds: usize) {
        self.holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(holds);
    }
}

/// What a [`MutterHandle`] made by [`MutterHandle::recording`] was told.
#[derive(Debug)]
pub struct NoticeLog(async_channel::Receiver<Notice>);

impl MutterHandle {
    /// A handle whose notices go to the returned log instead of a D-Bus thread.
    pub fn recording() -> (Self, NoticeLog) {
        let (handle, notices) = Self::channel();
        (handle, NoticeLog(notices))
    }
}

impl NoticeLog {
    /// How many times the monitors were told to have changed since the last call; the
    /// other notices since then are dropped.
    pub fn monitors_changed(&self) -> usize {
        self.count(Notice::MonitorsChanged)
    }

    /// How many times the windows were told to have changed since the last call; the
    /// other notices since then are dropped.
    pub fn windows_changed(&self) -> usize {
        self.count(Notice::WindowsChanged)
    }

    /// The casts told closed since the last call; the other notices since then are dropped.
    pub fn casts_closed(&self) -> Vec<CastId> {
        std::iter::from_fn(|| self.0.try_recv().ok())
            .filter_map(|notice| match notice {
                Notice::CastClosed(id) => Some(id),
                _ => None,
            })
            .collect()
    }

    fn count(&self, kind: Notice) -> usize {
        std::iter::from_fn(|| self.0.try_recv().ok())
            .filter(|notice| *notice == kind)
            .count()
    }
}
