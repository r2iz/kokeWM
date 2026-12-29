// SPDX-License-Identifier: GPL-3.0-or-later
//! Test support (feature `testing`): a fake compositor behind the faces, and a
//! [`MutterHandle`] whose notices a test reads instead of a D-Bus thread.

use std::any::Any;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::sync::{Mutex, PoisonError};

use super::{
    BarrierRefusal, CaptureId, CaptureNotice, CaptureRequest, CastId, CastRequest, CastStarted,
    ClipboardNotice, ClipboardRequest, ClipboardUser, DeviceKinds, DisplayState, Line, LockKeys,
    MutterBackend, MutterHandle, Notice, PickId, PickRequest, PickResult, RemoteId, RemoteInput,
    RemoteNotice, RemoteRequest, ShotError, ShotRequest, ShotResult, WindowEntry, Zones,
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

/// What a remote desktop session asked of a [`FakeMutterBackend`]: a [`RemoteRequest`]
/// without where to answer.
#[derive(Clone, Debug, PartialEq)]
pub enum RemoteAsked {
    /// [`RemoteRequest::Start`].
    Start(RemoteId, Vec<CastId>),
    /// [`RemoteRequest::Stop`].
    Stop(RemoteId),
    /// [`RemoteRequest::Input`].
    Input(RemoteId, RemoteInput),
    /// [`RemoteRequest::ConnectToEis`].
    ConnectToEis(RemoteId, DeviceKinds),
}

/// What a session asked to do with the clipboard: a [`ClipboardRequest`] without where to
/// answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardAsked {
    /// [`ClipboardRequest::Enable`].
    Enable,
    /// [`ClipboardRequest::Disable`].
    Disable,
    /// [`ClipboardRequest::Offer`].
    Offer(Vec<String>),
    /// [`ClipboardRequest::Read`].
    Read(String),
    /// [`ClipboardRequest::Write`].
    Write(u32),
    /// [`ClipboardRequest::WriteDone`].
    WriteDone(u32, bool),
}

/// What an input capture session asked of a [`FakeMutterBackend`]: a [`CaptureRequest`]
/// without where to answer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CaptureAsked {
    /// [`CaptureRequest::Open`].
    Open(CaptureId, DeviceKinds),
    /// [`CaptureRequest::Close`].
    Close(CaptureId),
    /// [`CaptureRequest::Zones`].
    Zones(CaptureId),
    /// [`CaptureRequest::AddBarrier`], with the serial of its zones.
    AddBarrier(CaptureId, u32, Line),
    /// [`CaptureRequest::ClearBarriers`].
    ClearBarriers(CaptureId),
    /// [`CaptureRequest::Enable`].
    Enable(CaptureId),
    /// [`CaptureRequest::Disable`].
    Disable(CaptureId),
    /// [`CaptureRequest::Release`].
    Release(CaptureId, Option<(f64, f64)>),
    /// [`CaptureRequest::ConnectToEis`].
    ConnectToEis(CaptureId),
}

/// A compositor whose monitors are a fixed [`DisplayState`] (until [`Self::set_state`]) and
/// whose windows a fixed list (until [`Self::set_windows`]); it serves each connection it
/// opens for the portal's dialogs by keeping its end ([`Self::served_connections`]),
/// records the screenshots asked of it ([`Self::shots`]), each answered as
/// [`Self::set_shot_result`] says, keeps each pick unanswered for the test to answer
/// ([`Self::take_picks`]) and records the picks withdrawn ([`Self::abandoned_picks`]), and
/// what it is told of the idle holds ([`Self::idle_holds_told`]). It records what remote
/// desktop sessions ask ([`Self::remote_requests`]) and keeps its ends of their EI sockets
/// ([`Self::take_eis_sockets`]); so it does with what input capture sessions ask
/// ([`Self::capture_requests`]), whose zones are as [`Self::set_zones`] says and whose
/// barriers it all takes, and with what either does with the clipboard
/// ([`Self::clipboard_requests`]), whose pipes' ends it keeps
/// ([`Self::take_clipboard_pipes`]).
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
    remotes: Mutex<Vec<RemoteAsked>>,
    locks: Mutex<LockKeys>,
    eis: Mutex<Vec<UnixStream>>,
    clipboard: Mutex<Vec<(ClipboardUser, ClipboardAsked)>>,
    pipes: Mutex<Vec<(ClipboardAsked, OwnedFd)>>,
    captures: Mutex<Vec<CaptureAsked>>,
    zones: Mutex<Zones>,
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
            remotes: Mutex::new(Vec::new()),
            locks: Mutex::new(LockKeys::default()),
            eis: Mutex::new(Vec::new()),
            clipboard: Mutex::new(Vec::new()),
            pipes: Mutex::new(Vec::new()),
            captures: Mutex::new(Vec::new()),
            zones: Mutex::new(Zones::default()),
        }
    }

    /// What input capture sessions asked so far, in order.
    pub fn capture_requests(&self) -> Vec<CaptureAsked> {
        self.captures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The zones input capture sessions are told from now on. A barrier for others is refused.
    pub fn set_zones(&self, zones: Zones) {
        *self.zones.lock().unwrap_or_else(PoisonError::into_inner) = zones;
    }

    /// One end of a new pair of sockets, whose other end is kept.
    fn eis_socket(&self) -> Option<OwnedFd> {
        let (served, client) = UnixStream::pair().ok()?;
        self.eis
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(served);
        Some(OwnedFd::from(client))
    }

    /// What remote desktop sessions asked so far, in order.
    pub fn remote_requests(&self) -> Vec<RemoteAsked> {
        self.remotes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Tells each session that starts from now on that the lock keys are as `locks` says.
    pub fn set_lock_keys(&self, locks: LockKeys) {
        *self.locks.lock().unwrap_or_else(PoisonError::into_inner) = locks;
    }

    /// The compositor's ends of the EI sockets given so far, in order; they are taken.
    pub fn take_eis_sockets(&self) -> Vec<UnixStream> {
        std::mem::take(&mut *self.eis.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// What the sessions did with the clipboard so far, in order.
    pub fn clipboard_requests(&self) -> Vec<(ClipboardUser, ClipboardAsked)> {
        self.clipboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The compositor's ends of the clipboard's pipes given so far, in order: where to write
    /// what a [`ClipboardAsked::Read`] reads, and to read what a [`ClipboardAsked::Write`]
    /// writes. They are taken.
    pub fn take_clipboard_pipes(&self) -> Vec<(ClipboardAsked, OwnedFd)> {
        std::mem::take(&mut *self.pipes.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Answers `answer` as [`FakeAnswers`] says, with `value()` when it answers.
    fn answer<T: Send + 'static>(&self, answer: Answer<T>, value: impl FnOnce() -> Option<T>) {
        match self.answers {
            FakeAnswers::Answer => {
                if let Some(value) = value() {
                    answer.send(value);
                }
            }
            FakeAnswers::Never => self
                .unanswered
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Box::new(answer)),
            FakeAnswers::Drop => drop(answer),
        }
    }

    /// Records what a session does with the clipboard, answering with one end of a pipe
    /// whose other end it keeps.
    fn clipboard_asked(&self, request: ClipboardRequest) -> ClipboardAsked {
        let keep = |asked: &ClipboardAsked, end: OwnedFd| {
            self.pipes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((asked.clone(), end));
        };
        match request {
            ClipboardRequest::Enable => ClipboardAsked::Enable,
            ClipboardRequest::Disable => ClipboardAsked::Disable,
            ClipboardRequest::Offer(types) => ClipboardAsked::Offer(types),
            ClipboardRequest::Read(mime_type, answer) => {
                let asked = ClipboardAsked::Read(mime_type);
                self.answer(answer, || {
                    let (reader, writer) = std::io::pipe().ok()?;
                    keep(&asked, writer.into());
                    Some(reader.into())
                });
                asked
            }
            ClipboardRequest::Write(serial, answer) => {
                let asked = ClipboardAsked::Write(serial);
                self.answer(answer, || {
                    let (reader, writer) = std::io::pipe().ok()?;
                    keep(&asked, reader.into());
                    Some(writer.into())
                });
                asked
            }
            ClipboardRequest::WriteDone(serial, success) => {
                ClipboardAsked::WriteDone(serial, success)
            }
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

    fn record_virtual(&self) -> Reply<()> {
        self.reply(|| ())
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

    fn remote_desktop(&self, request: RemoteRequest) {
        let asked = match request {
            RemoteRequest::Start(id, casts, answer) => {
                let locks = *self.locks.lock().unwrap_or_else(PoisonError::into_inner);
                self.answer(answer, || Some(locks));
                RemoteAsked::Start(id, casts)
            }
            RemoteRequest::Stop(id) => RemoteAsked::Stop(id),
            RemoteRequest::Input(id, input) => RemoteAsked::Input(id, input),
            RemoteRequest::ConnectToEis(id, kinds, answer) => {
                self.answer(answer, || self.eis_socket());
                RemoteAsked::ConnectToEis(id, kinds)
            }
        };
        self.remotes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(asked);
    }

    fn input_capture(&self, request: CaptureRequest) {
        let zones = || {
            self.zones
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        };
        let asked = match request {
            CaptureRequest::Open(id, kinds) => CaptureAsked::Open(id, kinds),
            CaptureRequest::Close(id) => CaptureAsked::Close(id),
            CaptureRequest::Zones(id, answer) => {
                self.answer(answer, || Some(zones()));
                CaptureAsked::Zones(id)
            }
            CaptureRequest::AddBarrier {
                id,
                serial,
                line,
                answer,
            } => {
                let before = self.capture_requests();
                let barriers = before
                    .iter()
                    .filter(|asked| matches!(asked, CaptureAsked::AddBarrier(..)));
                let new = u32::try_from(barriers.count() + 1).ok();
                self.answer(answer, || match serial == zones().serial {
                    true => new.map(Ok),
                    false => Some(Err(BarrierRefusal::OldZones)),
                });
                CaptureAsked::AddBarrier(id, serial, line)
            }
            CaptureRequest::ClearBarriers(id) => CaptureAsked::ClearBarriers(id),
            CaptureRequest::Enable(id) => CaptureAsked::Enable(id),
            CaptureRequest::Disable(id) => CaptureAsked::Disable(id),
            CaptureRequest::Release(id, cursor) => CaptureAsked::Release(id, cursor),
            CaptureRequest::ConnectToEis(id, answer) => {
                self.answer(answer, || self.eis_socket());
                CaptureAsked::ConnectToEis(id)
            }
        };
        self.captures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(asked);
    }

    fn clipboard(&self, user: ClipboardUser, request: ClipboardRequest) {
        let asked = self.clipboard_asked(request);
        self.clipboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((user, asked));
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

    /// What remote desktop sessions were told since the last call, in order; the other
    /// notices since then are dropped.
    pub fn remotes(&self) -> Vec<RemoteNotice> {
        std::iter::from_fn(|| self.0.try_recv().ok())
            .filter_map(|notice| match notice {
                Notice::Remote(notice) => Some(notice),
                _ => None,
            })
            .collect()
    }

    /// What input capture sessions were told since the last call, in order; the other
    /// notices since then are dropped.
    pub fn captures(&self) -> Vec<CaptureNotice> {
        std::iter::from_fn(|| self.0.try_recv().ok())
            .filter_map(|notice| match notice {
                Notice::Capture(notice) => Some(notice),
                _ => None,
            })
            .collect()
    }

    /// What sessions were told of the clipboard since the last call, in order; the other
    /// notices since then are dropped.
    pub fn clipboards(&self) -> Vec<(ClipboardUser, ClipboardNotice)> {
        std::iter::from_fn(|| self.0.try_recv().ok())
            .filter_map(|notice| match notice {
                Notice::Clipboard(user, notice) => Some((user, notice)),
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
