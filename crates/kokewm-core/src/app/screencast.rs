// SPDX-License-Identifier: GPL-3.0-or-later
//! Screen casts over PipeWire (m3-plan P5, 3 の 18; ADR-024 decision 13, ADR-010): the
//! casts the ScreenCast face asks for (`app::portal`), each a PipeWire stream fed by the
//! capture engine (`crate::capture`) from its source: an output's scene, or a window drawn
//! on an offscreen of the cast's (m3-plan C3; ADR-010 decision 5).
//!
//! - A cast starts on the PipeWire the app was given ([`pipewire_remote`]; none: casts are
//!   refused and the face is not published). Its source is the monitor `RecordMonitor`
//!   names, or the window `RecordWindow` names by the id `GetWindows` published (the
//!   toplevel list's). Its stream offers the source's size (what a window's capture shows,
//!   its geometry or its frame (`[capture] window_decoration`; judgment-log 144.3), at its
//!   output's scale when the cast started, kept for the cast's life), up to its output's
//!   refresh, as dmabufs of the renderer's formats (4_TILED and LINEAR first) and as
//!   memfds; the face's `Start` is answered once the stream's node is there.
//! - Its sink ([`sink::CastSink`]) is paced by the interval the consumer took: a frame at
//!   each deadline once the source showed something new, the last contents again every
//!   half second while it shows nothing new (`capture::IDLE_RESEND`). An output's frame
//!   rides the output's next frame, or is encoded from the scene as it is; a window's is
//!   drawn on its offscreen, whether an output shows the window or not (hidden, minimized),
//!   and while no output shows it its frame callbacks come at the cast's interval
//!   (ADR-010 decision 6). The backends wake the loop at the capture deadline
//!   ([`State::capture_deadline`]), which also holds the next turn of a shared window's
//!   Captured look (`app::capture`'s `shared`; judgment-log 144.5).
//! - A window cast is a share of its window from its stream's first node (the face's `Start`
//!   answered): its window wears its decoration's Captured look a second after that.
//! - A source whose size changed is offered again once it stops changing
//!   (`koke_pipewire::Debounce`); a source that went (not a switchable share's:
//!   [`switchable`]), a new size its stream refuses, a stream
//!   that ended, or a broken connection end the cast, and the face closes its session
//!   (`MutterHandle::cast_closed`). The face's `Stop` and the exit end it too.
//! - So many casts run at once, and their buffers take so much memory together ([`limits`]).
//! - What `RecordVirtual` asks for is an output made for the cast, of the size its consumer
//!   takes ([`virtual_monitor`]).
//! - A device loss abandons the frames drawn on the lost device and offers the formats
//!   again; the buffers are drawn whole on the new device (ADR-021).
//! - The cursor: hidden, drawn into an output's frames, or told beside the frames as
//!   PipeWire's cursor metadata for a consumer that draws it ([`cursor::CastCursor`]: the
//!   cursor session's image, ADR-010 decision 10). A window's offscreen has no cursor to
//!   draw: its cast's embedded cursor is hidden. With `[capture] policy_cursor = "embed"`
//!   (judgment-log 140), an output's metadata cast draws the cursor tile into each frame whose
//!   scene shows a cursor of the policy's there, and tells its consumer an image that draws
//!   nothing; the output's frame decides it, and the next frame follows a reload. A window's
//!   cast keeps the plain cursor. With `"image"`, the metadata's image of every cast (an
//!   output's or a window's) is the picture of the policy's cursor that shows (one past the
//!   metadata's 384 pixels a side drawn at a lower scale it fits in).

mod allocator;
mod cursor;
mod limits;
#[cfg(all(test, feature = "testkit"))]
mod pipewire_tests;
mod sink;
mod stall;
mod stream;
pub(super) mod switchable;
#[cfg(all(test, feature = "testkit"))]
mod tests;
mod virtual_monitor;

use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::time::Duration;

use koke_color::{NamedPrimaries, Tf};
use koke_dbus::Answer;
use koke_dbus::mutter::{CastId, CastRequest, CastSource, CastStarted, CursorMode as WireCursor};
use koke_geom::{Framebuffer, GlobalLogical, Rect, Scale120, Size, Transform};
use koke_gpu::DrmNodeId;
use koke_pipewire::{
    ABGR8888, ARGB8888, CURSOR_SIZE_MAX, Debounce, FormatOffer, PipeWireRemote, StreamOffer,
    XBGR8888, XRGB8888, XRGB2101010,
};
use koke_resource::census::{Census, Tracked};
use koke_time::{Clock as _, MonoTime};
use smithay::backend::allocator::Fourcc;
use smithay::utils::{Buffer as BufferCoords, Point as SmithayPoint};

use self::allocator::CastAllocator;
use self::limits::Budget;
use self::sink::{CastNews, CastSink, Ride};
#[cfg(test)]
pub(crate) use self::stream::CastStream;
pub(crate) use self::stream::{CastStreams, PipeWireStreams};
use self::switchable::{SIZE, SWITCHABLE};
use super::State;
use super::capture::{
    CaptureColor, CaptureMark, HidesTexts, OffscreenCapture, OffscreenKey, Paced, ShownFrame,
    SourceKey, WindowView,
};
use super::census_keys::SCREENCAST_CASTS;
use super::env_import::SessionKind;
use super::virtual_outputs::VirtualId;
use crate::capture::{CursorMode, Due, Pacing, SinkId};
use crate::elements::scene::CaptureContent;
use crate::input::OutputId;
use crate::output::capture::CaptureEncode;
use crate::wm::{Desk, WindowId};

/// The variable that names the PipeWire socket to the app.
pub(crate) const PIPEWIRE_REMOTE_ENV: &str = "PIPEWIRE_REMOTE";
/// PipeWire's own socket in the runtime directory, named explicitly in kokeWM's own session.
const DEFAULT_SOCKET: &str = "pipewire-0";
/// The formats a cast offers, most wanted first: the 8-bit ones the capture encode writes,
/// without alpha first (a screen has none).
const CAST_FORMATS: [u32; 4] = [XRGB8888, ARGB8888, XBGR8888, ABGR8888];
/// The refresh a cast's stream offers when its output has none.
const DEFAULT_FPS: u32 = 60;
/// How long the capture deadline waits again after a wake that drew nothing (an output
/// that does not draw: a paused session, a device being rebuilt), instead of firing at once.
const WAKE_AGAIN: Duration = Duration::from_millis(100);

/// The screen casts.
pub(crate) struct Screencast {
    /// Where the streams come from; none without a PipeWire (casts are refused).
    streams: Option<Box<dyn CastStreams>>,
    casts: Vec<Cast>,
    budget: Budget,
    /// The device generation the casts draw on (a device loss starts the next).
    generation: u64,
    /// Readback support for the current PQ modes, including failed probes.
    hdr_sizes: Vec<(OutputId, Size<i32, Framebuffer>, bool)>,
    /// When the capture deadline last woke the loop.
    woken: Option<MonoTime>,
    census: Census,
}

/// A new stream can start in SDR while the output awaits its readback probe.
/// An existing stream waits for the result before replacing its buffers.
struct SourceOffer {
    offer: StreamOffer,
    awaiting_probe: bool,
}

/// What decides what a cast shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Subject {
    /// It was asked for: the cast goes with it.
    Fixed,
    /// The user switches it ([`switchable`]).
    Switchable,
    /// The virtual output made for the cast ([`virtual_monitor`]); `None` until its consumer
    /// took a size.
    Virtual(Option<VirtualId>),
}

/// One cast.
struct Cast {
    id: CastId,
    subject: Subject,
    /// What it shows; `None`: nothing, in black.
    shows: Option<SourceKey>,
    /// What it shows once its consumer has the black it shows until then.
    next: Option<SourceKey>,
    /// How its consumer asked for the cursor.
    cursor: WireCursor,
    /// A window's scale, fixed when the cast began to show it.
    scale: Option<Scale120>,
    /// The offscreen a window's frames, or black, are drawn on, kept while the cast shows it.
    offscreen: Option<OffscreenKey>,
    /// The changes counted when a window's frame was last asked for.
    asked: Option<u64>,
    sink: CastSink,
    /// The face's `Start`, until the node is there.
    answer: Option<Answer<CastStarted>>,
    /// When its stream's node first came, or it was switched since: a window cast is a share
    /// of its window from then.
    ready: Option<MonoTime>,
    /// The source's size and refresh last seen by the debounce timer.
    seen: (u32, u32),
    seen_fps: u32,
    debounce: Debounce,
    _tracked: Tracked,
    /// Counts a window cast among the captured toplevels (`app::capture`'s `captured`).
    _captured: Option<CaptureMark>,
}

impl Screencast {
    /// How the casts of `key` show the cursor now, one mode per cast (a metadata cast whose
    /// last frame had the policy's cursor drawn in embeds it).
    pub(crate) fn cursor_modes(&self, key: SourceKey) -> impl Iterator<Item = CursorMode> + '_ {
        self.casts
            .iter()
            .filter(move |cast| cast.shows == Some(key))
            .map(|cast| cast.sink.cursor_now())
    }

    /// No cast and no PipeWire; casts are counted in `census`.
    pub(crate) fn new(census: &Census) -> Self {
        Self {
            streams: None,
            casts: Vec::new(),
            budget: Budget::new(),
            generation: 0,
            hdr_sizes: Vec::new(),
            woken: None,
            census: census.clone(),
        }
    }
}

/// The PipeWire the app is given (m3-plan 3 の 47): `PIPEWIRE_REMOTE` (`remote`) when it is
/// an absolute path; without it, in kokeWM's own session, PipeWire's own socket in the
/// runtime directory (`runtime_dir`), named explicitly; else none (a WARN: no cast). A
/// nested or headless kokeWM never falls back to the user's PipeWire.
pub(crate) fn pipewire_remote(
    remote: Option<&OsStr>,
    runtime_dir: Option<&OsStr>,
    session: SessionKind,
) -> Option<PipeWireRemote> {
    if let Some(remote) = remote {
        return match PipeWireRemote::new(Path::new(remote)) {
            Ok(remote) => Some(remote),
            Err(e) => {
                tracing::warn!(%e, "{PIPEWIRE_REMOTE_ENV} cannot be used: no screen cast");
                None
            }
        };
    }
    if session == SessionKind::Own
        && let Some(dir) = runtime_dir
        && let Ok(remote) = PipeWireRemote::new(Path::new(dir).join(DEFAULT_SOCKET))
    {
        return Some(remote);
    }
    tracing::warn!("no PipeWire is named ({PIPEWIRE_REMOTE_ENV}): no screen cast");
    None
}

/// The frame interval of `fps` frames a second.
fn interval(fps: (u32, u32)) -> Option<Duration> {
    let (num, den) = fps;
    (num > 0 && den > 0).then(|| Duration::from_secs_f64(f64::from(den) / f64::from(num)))
}

/// PipeWire's number of `transform` (wl_output's).
fn spa_transform(transform: Transform) -> u32 {
    match transform {
        Transform::Normal => 0,
        Transform::_90 => 1,
        Transform::_180 => 2,
        Transform::_270 => 3,
        Transform::Flipped => 4,
        Transform::Flipped90 => 5,
        Transform::Flipped180 => 6,
        Transform::Flipped270 => 7,
    }
}

impl State {
    fn pq_monitor(&self, id: OutputId) -> bool {
        self.output_color_description(id)
            .is_some_and(|description| {
                description.tf() == Tf::St2084Pq
                    && description.named_primaries() == Some(NamedPrimaries::Bt2020)
            })
    }

    pub(super) fn probe_hdr_casts(&mut self, supports: impl Fn(Size<i32, Framebuffer>) -> bool) {
        if !self.config().capture.pipewire_hdr {
            self.screencast.hdr_sizes.clear();
            return;
        }
        let modes: Vec<_> = self
            .outputs
            .iter()
            .filter(|(id, _)| self.pq_monitor(*id))
            .filter_map(|(id, _)| Some((id, self.source_size(SourceKey::Output(id), None)?)))
            .collect();
        let sizes = &mut self.screencast.hdr_sizes;
        sizes.retain(|&(id, size, _)| modes.contains(&(id, size)));
        for (id, size) in modes {
            if !sizes.iter().any(|&(cached, _, _)| cached == id) {
                sizes.push((id, size, supports(size)));
            }
        }
    }

    /// Serves the screen casts with `streams` from now on (the app's PipeWire, or a test's
    /// fakes).
    pub(crate) fn serve_casts(&mut self, streams: Box<dyn CastStreams>) {
        self.screencast.streams = Some(streams);
    }

    /// Whether screen casts are served.
    pub(crate) fn serves_casts(&self) -> bool {
        self.screencast.streams.is_some()
    }

    /// Starts the screen cast `request`, answering `answer` once its stream's node is there.
    /// A cast that cannot start drops the answer (the face's `Start` fails), with a WARN.
    pub(crate) fn start_cast(&mut self, request: CastRequest, answer: Answer<CastStarted>) {
        if !self.screencast.has_room() {
            return;
        }
        let Some((subject, shows)) = self.cast_source(&request.source) else {
            return;
        };
        let cursor = switchable::cursor_over(shows, request.cursor);
        let tells = cursor == CursorMode::Metadata;
        let scale = shows.and_then(|key| self.cast_scale(key));
        let offer = match shows {
            Some(key) => match self.cast_offer(key, scale, tells) {
                Some(SourceOffer { offer, .. }) => offer,
                None => return,
            },
            None if subject == Subject::Switchable => {
                self.black_offer((SIZE.0, SIZE.1, DEFAULT_FPS), tells)
            }
            None => self.any_size_offer(tells),
        };
        let size = (offer.width, offer.height);
        let seen_fps = offer.max_fps;
        let transform = self.cast_transform(shows);
        let share = self.screencast.budget.share();
        let allocator = Box::new(CastAllocator::new(self.cast_gbm(), share));
        let Some(streams) = self.screencast.streams.as_mut() else {
            tracing::warn!("no PipeWire: the screen cast is refused");
            return;
        };
        let name = format!("kokewm-screencast-{}", request.id.get());
        let stream = match streams.open(&name, offer.clone(), allocator) {
            Ok(stream) => stream,
            Err(e) => {
                tracing::warn!(%e, "the screen cast's stream cannot be made");
                return;
            }
        };
        let now = self.clock.now();
        let pacing =
            Pacing::Interval(interval((offer.max_fps, 1)).unwrap_or(Duration::from_millis(16)));
        let sink_id = self
            .capture
            .scheduler_mut()
            .add(switchable::paced(shows), pacing, now);
        let census = self.screencast.census.clone();
        let captured = shows.and_then(|key| self.mark_captured(key, scale));
        self.screencast.casts.push(Cast {
            id: request.id,
            subject,
            shows,
            next: None,
            cursor: request.cursor,
            scale,
            offscreen: switchable::offscreen(shows),
            asked: None,
            sink: CastSink::new(sink_id, stream, offer, cursor, transform, &census),
            answer: Some(answer),
            ready: None,
            seen: size,
            seen_fps,
            debounce: Debounce::new(),
            _tracked: census.track(SCREENCAST_CASTS),
            _captured: captured,
        });
        tracing::info!(
            cast = request.id.get(),
            ?subject,
            ?shows,
            cursor = ?request.cursor,
            width = size.0,
            height = size.1,
            "a screen cast started"
        );
        if let Some(window) = shows.and_then(|key| self.source_window(key)) {
            self.pace_window(window);
        }
    }

    /// The scale a cast that begins to show `key` keeps: a window's now; none for an output,
    /// whose frames are its own.
    fn cast_scale(&self, key: SourceKey) -> Option<Scale120> {
        match key {
            SourceKey::Output(_) => None,
            SourceKey::Toplevel(_) => self.source_scale(key),
        }
    }

    /// What a cast of `source` shows, and shows first: the monitor's output, or the window
    /// `GetWindows` published by that id; the switchable share and a virtual monitor nothing.
    /// `None` (a WARN) for what is not there.
    fn cast_source(&self, source: &CastSource) -> Option<(Subject, Option<SourceKey>)> {
        let key = match source {
            CastSource::Virtual => {
                return (self.allows_virtual_monitors() && self.has_room_for_virtual_cast())
                    .then_some((Subject::Virtual(None), None));
            }
            CastSource::Window { id: SWITCHABLE } if self.offers_switchable_share() => {
                return Some((Subject::Switchable, None));
            }
            CastSource::Monitor {
                connector,
                instance,
            } => {
                let mut outputs = self.outputs.iter().map(|(id, _)| id);
                let output = outputs.find(|id| u64::from(id.0) == *instance);
                if output.is_none() {
                    tracing::warn!(connector, "a screen cast of an output that went is refused");
                }
                output.map(SourceKey::Output)
            }
            CastSource::Window { id } => {
                let toplevel = self
                    .toplevel_list()
                    .list()
                    .iter()
                    .map(|t| t.id)
                    .find(|t| t.get() == *id)
                    .filter(|t| self.toplevel_list().window(*t).is_some());
                if toplevel.is_none() {
                    tracing::warn!(window = id, "a screen cast of no window is refused");
                }
                toplevel.map(SourceKey::Toplevel)
            }
        };
        key.map(|key| (Subject::Fixed, Some(key)))
    }

    /// Where what the screen cast `id` shows is on the desktop, and whose outputs show it
    /// there; `None` while it is not there.
    pub(super) fn cast_rect(&self, id: CastId) -> Option<(Rect<f64, GlobalLogical>, Desk)> {
        match self.screencast.casts.iter().find(|c| c.id == id)?.shows? {
            SourceKey::Output(output) => {
                let frame = self.output_frame(output)?;
                Some((frame.logical_rect().to_f64(), self.outputs.desk_of(output)))
            }
            key @ SourceKey::Toplevel(_) => {
                let window = self.source_window(key)?;
                Some((self.share_rect(window)?, self.windows.desk(window)))
            }
        }
    }

    /// Stops the screen cast `id` (the face's session closed).
    pub(crate) fn stop_cast(&mut self, id: CastId) {
        if let Some(index) = self.screencast.casts.iter().position(|c| c.id == id) {
            let cast = self.screencast.casts.remove(index);
            let (missed, late) = self.cast_counts(&cast);
            self.capture.scheduler_mut().remove(cast.sink.id);
            tracing::info!(
                cast = id.get(),
                frames = cast.sink.queued(),
                missed,
                late,
                tone_switches = cast.sink.tone_switches(),
                cursor_embedded = cast.sink.cursor_embedded(),
                cursor_switches = cast.sink.cursor_switches(),
                "a screen cast stopped"
            );
            self.cast_gone(cast);
        }
    }

    /// The frames the pacing of `cast` found no free buffer for and those it delivered an
    /// interval or more late (S10's s10-portal reads them at the cast's end, with the frames
    /// and the tone's switches: m5b-plan 7.4; both end lines also count the frames that had
    /// the policy's cursor drawn in and their switches: judgment-log 140).
    fn cast_counts(&self, cast: &Cast) -> (u64, u64) {
        self.capture
            .scheduler()
            .counts(cast.sink.id)
            .unwrap_or_default()
    }

    /// `cast` went (taken out of the casts): once it is dropped, and its window no longer
    /// counted as captured by it (`app::capture`'s `captured`), a window it cast is paced as
    /// it is shown again. The output made for it goes too.
    fn cast_gone(&mut self, cast: Cast) {
        if let Subject::Virtual(Some(of)) = cast.subject {
            self.drop_virtual_output(of);
        }
        let shown = cast.shows;
        drop(cast);
        if let Some(window) = shown.and_then(|key| self.source_window(key)) {
            self.pace_window(window);
        }
    }

    /// How many screen casts run (the capture indicator's count: `app::capture`).
    pub(super) fn casts_running(&self) -> usize {
        self.screencast.casts.len()
    }

    /// Whether a cast has a frame its consumer has not got yet.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn cast_frames_are_on_their_way(&self) -> bool {
        let mut casts = self.screencast.casts.iter();
        casts.any(|cast| cast.sink.has_a_frame_on_its_way())
    }

    /// The windows the casts show, each with when its cast's node came (a share of the window
    /// from then: `app::capture`'s `shared`); a cast whose node never came shares nothing.
    pub(super) fn cast_shares(&self) -> impl Iterator<Item = (WindowId, MonoTime)> + '_ {
        self.screencast
            .casts
            .iter()
            .filter_map(|c| Some((self.source_window(c.shows?)?, c.ready?)))
    }

    /// The window casts of `window` have something new to show (its decoration moves:
    /// `app::capture`'s `motion`): each draws its next frame due whatever changed.
    pub(super) fn cast_window_changed(&mut self, window: WindowId) {
        let of: Vec<bool> = (self.screencast.casts.iter())
            .map(|c| c.shows.and_then(|key| self.source_window(key)) == Some(window))
            .collect();
        for (cast, of) in self.screencast.casts.iter_mut().zip(of) {
            if of {
                cast.asked = None;
            }
        }
    }

    /// Ends every screen cast because of `why`: the face's sessions close.
    pub(crate) fn end_casts(&mut self, why: &str) {
        let ids: Vec<CastId> = self.screencast.casts.iter().map(|c| c.id).collect();
        for id in ids {
            self.end_cast(id, why);
        }
    }

    /// Ends the cast `id` because of `why`: the face closes its session.
    fn end_cast(&mut self, id: CastId, why: &str) {
        let Some(index) = self.screencast.casts.iter().position(|c| c.id == id) else {
            return;
        };
        let cast = self.screencast.casts.remove(index);
        let (missed, late) = self.cast_counts(&cast);
        self.capture.scheduler_mut().remove(cast.sink.id);
        tracing::info!(
            cast = id.get(),
            why,
            frames = cast.sink.queued(),
            missed,
            late,
            tone_switches = cast.sink.tone_switches(),
            cursor_embedded = cast.sink.cursor_embedded(),
            cursor_switches = cast.sink.cursor_switches(),
            "a screen cast ended"
        );
        if let Some(handle) = self.portal_handle() {
            handle.cast_closed(id);
        }
        self.cast_gone(cast);
    }

    /// The descriptor of a new PipeWire connection, for the main loop to watch (once).
    pub(crate) fn take_cast_watch(&mut self) -> Option<OwnedFd> {
        self.screencast.streams.as_mut()?.take_watch()
    }

    /// PipeWire has work: it runs, and the casts follow their streams. A broken connection
    /// ends every cast; returns false then (its descriptor is not watched any more).
    pub(crate) fn dispatch_casts(&mut self) -> bool {
        let Some(streams) = self.screencast.streams.as_mut() else {
            return false;
        };
        if let Err(e) = streams.dispatch() {
            tracing::warn!(%e, "the PipeWire connection broke: the screen casts end");
            self.end_casts("the PipeWire connection broke");
            return false;
        }
        self.follow_cast_streams();
        true
    }

    /// Each cast takes what its stream did: the node answers `Start`, the format sets the
    /// pacing (and the mode of the output made for the cast), a freed buffer lets a missed
    /// frame be drawn, and ends the wait for one however soon that takes it, an end ends the cast.
    fn follow_cast_streams(&mut self) {
        let now = self.clock.now();
        let mut ended = Vec::new();
        let mut taken = Vec::new();
        for cast in &mut self.screencast.casts {
            for news in cast.sink.follow_stream() {
                match news {
                    CastNews::Ready(node) => {
                        cast.ready.get_or_insert(now);
                        if let Some(answer) = cast.answer.take() {
                            tracing::debug!(cast = cast.id.get(), node, "a screen cast's node");
                            answer.send(CastStarted { node });
                        }
                    }
                    CastNews::Format(format) => {
                        let fps = interval(format.max_fps)
                            .or_else(|| interval((cast.sink.offer().max_fps, 1)))
                            .unwrap_or(Duration::from_millis(16));
                        self.capture
                            .scheduler_mut()
                            .set_pacing(cast.sink.id, Pacing::Interval(fps));
                        taken.push((cast.id, format));
                    }
                    CastNews::Freed => self.capture.scheduler_mut().freed(cast.sink.id),
                    CastNews::Ended(why) => ended.push((cast.id, why)),
                }
            }
            cast.sink.follow_stall(now);
        }
        for (id, why) in ended {
            self.end_cast(id, &why);
        }
        for (id, format) in taken {
            self.virtual_cast_took(id, format);
        }
    }

    /// The encode of the cast whose sink is `sink` for its frame `due` at `now`, encoded with
    /// `color`, if the sink is a cast's and a buffer is free (a missed frame otherwise), with the
    /// cursor's hotspot at `cursor` in it (`None`: elsewhere); a cast
    /// that tells the cursor draws it into the frame instead if `embeds` (an output's frame
    /// whose scene shows the policy's cursor, under `[capture] policy_cursor = "embed"`). One that
    /// shows the window of a share is `shown`. The
    /// frame is told its source's transform as it rides (W8-R1#1: an output turned in this
    /// iteration, before its end refreshed what is published).
    pub(super) fn ride_cast(
        &mut self,
        sink: SinkId,
        (due, now): (Due, MonoTime),
        color: CaptureColor,
        (cursor, embeds): (Option<SmithayPoint<i32, BufferCoords>>, bool),
        shown: Option<ShownFrame>,
    ) -> Option<CaptureEncode> {
        let generation = self.screencast.generation;
        let index = self
            .screencast
            .casts
            .iter()
            .position(|c| c.sink.id == sink)?;
        let shows = self.screencast.casts[index].shows;
        let hidden = self.plain_cursor_hidden();
        let transform = self.cast_transform(shows);
        let cast = &mut self.screencast.casts[index];
        cast.sink.place_cursor(cursor.map(|p| (p.x, p.y)), hidden);
        cast.sink.set_transform(transform);
        match cast
            .sink
            .ride(now, due == Due::Always, generation, color, embeds, shown)
        {
            Ride::Encode(encode) => Some(encode),
            Ride::NoBuffer => {
                self.capture.scheduler_mut().missed(sink, now);
                None
            }
            Ride::Waiting => None,
        }
    }

    /// The casts take the renderer's answers and queue their completed frames; returns
    /// whether a frame that was not drawn must ride again, or the cursor over a share came back.
    pub(super) fn follow_casts(&mut self, now: MonoTime) -> bool {
        let mut again = false;
        let mut failed = Vec::new();
        for cast in &mut self.screencast.casts {
            let followed = cast.sink.follow(now);
            let offer = cast.sink.offer();
            if followed.hdr_refused
                && cast.seen == (offer.width, offer.height)
                && cast.sink.refuse_hdr().is_err()
            {
                failed.push(cast.id);
                continue;
            }
            let scheduler = self.capture.scheduler_mut();
            if let Some(at) = followed.drawn {
                scheduler.taken(cast.sink.id, at);
            }
            if followed.unwritten {
                scheduler.repeat(cast.sink.id);
            }
            if followed.unchanged {
                scheduler.unchanged(cast.sink.id);
            }
            if followed.freed {
                scheduler.freed(cast.sink.id);
            }
            if followed.again {
                // A window's offscreen draws it again.
                cast.asked = None;
            }
            again |= followed.again;
            again |= self.capture.share_given(followed.shown);
            cast.sink.follow_stall(now);
        }
        for id in failed {
            self.end_cast(id, "its SDR fallback was refused");
        }
        self.turn_blanked_casts(now);
        again
    }

    /// Changes to HDR availability apply immediately. Size and HDR refresh changes
    /// share one debounce timer, while SDR streams keep their rate across outputs.
    pub(super) fn follow_cast_sources(&mut self, now: MonoTime) {
        self.follow_virtual_casts();
        let mut gone = Vec::new();
        let mut dark = Vec::new();
        for index in 0..self.screencast.casts.len() {
            let cast = &self.screencast.casts[index];
            let Some(key) = cast.shows else {
                continue;
            };
            if matches!(cast.subject, Subject::Virtual(_)) {
                // Its source follows its stream.
                continue;
            }
            let Some(SourceOffer {
                offer,
                awaiting_probe,
            }) = self.cast_offer(key, cast.scale, cast.sink.tells_cursor())
            else {
                if cast.subject == Subject::Switchable {
                    dark.push(cast.id);
                } else {
                    gone.push(cast.id);
                }
                continue;
            };
            let size = (offer.width, offer.height);
            let cast = &mut self.screencast.casts[index];
            let old = cast.sink.offer();
            // A confirmed loss retires XR30 immediately, even during a resize.
            if !awaiting_probe
                && (size == (old.width, old.height) || !offer.offers_hdr())
                && cast.sink.hdr_changed(&offer)
            {
                cast.seen = size;
                cast.seen_fps = offer.max_fps;
                cast.debounce = Debounce::new();
                if cast.sink.set_offer(offer).is_err() {
                    gone.push(cast.id);
                }
            } else if size != cast.seen
                || (cast.sink.follows_refresh() && offer.max_fps != cast.seen_fps)
            {
                tracing::debug!(
                    cast = cast.id.get(),
                    ?size,
                    fps = offer.max_fps,
                    "a screen cast's source changed mode"
                );
                cast.seen = size;
                cast.seen_fps = offer.max_fps;
                cast.debounce.changed(now);
            }
        }
        for id in dark {
            tracing::info!(
                cast = id.get(),
                "what a switchable share showed went: black"
            );
            self.switch_cast(id, None);
        }
        self.offer_due(now);
        for id in gone {
            self.end_cast(id, "its source went");
        }
    }

    /// Offers each settled mode once. A cast whose stream refuses it ends (G2-3).
    fn offer_due(&mut self, now: MonoTime) {
        let mut refused = Vec::new();
        for index in 0..self.screencast.casts.len() {
            let cast = &self.screencast.casts[index];
            if cast.debounce.deadline().is_none_or(|due| due > now) {
                continue;
            }
            let Some(key) = cast.shows else {
                continue;
            };
            // The deadline can run before the renderer probes the new size.
            let Some(SourceOffer {
                offer,
                awaiting_probe: false,
            }) = self.cast_offer(key, cast.scale, cast.sink.tells_cursor())
            else {
                continue;
            };
            let cast = &mut self.screencast.casts[index];
            cast.debounce = Debounce::new();
            let size = (offer.width, offer.height);
            let old = cast.sink.offer();
            if size == (old.width, old.height)
                && (!cast.sink.follows_refresh() || offer.max_fps == old.max_fps)
            {
                // A format lost during debounce can resume XR30 at the same source rate.
                cast.seen_fps = old.max_fps;
                continue;
            }
            cast.seen_fps = offer.max_fps;
            if let Err(e) = cast.sink.set_offer(offer) {
                tracing::warn!(
                    cast = cast.id.get(),
                    %e,
                    "a screen cast's new mode is not offered"
                );
                refused.push(cast.id);
            }
        }
        for id in refused {
            self.end_cast(id, "its new mode could not be offered");
        }
    }

    /// What the casts drew or asked for until now is not queued any more, and is drawn again
    /// ([`Self::withdraw_captures`]).
    pub(super) fn withdraw_casts(&mut self) {
        let now = self.clock.now();
        for cast in &mut self.screencast.casts {
            cast.sink.withdraw();
            cast.asked = None;
            self.capture.scheduler_mut().restart(cast.sink.id, now);
        }
        self.follow_cast_streams();
    }

    /// The device was lost: the casts abandon the frames drawn on it and negotiate again.
    pub(super) fn casts_device_lost(&mut self) -> usize {
        self.screencast.generation += 1;
        self.screencast.hdr_sizes.clear();
        let now = self.clock.now();
        let mut abandoned = 0;
        for cast in &mut self.screencast.casts {
            cast.asked = None;
            self.capture.scheduler_mut().restart(cast.sink.id, now);
            abandoned += usize::from(cast.sink.device_lost());
        }
        // One that cannot negotiate again ends.
        self.follow_cast_streams();
        abandoned
    }

    /// The casts' frames drawn on offscreens of their own that are due at `now`, `changes`
    /// counted so far (ADR-010 decision 5): a window's (its first forced, a later one once
    /// something changed since the last was asked for, the drawer then finding what changed
    /// in the window), the black of one that shows nothing, and the cursor's image of a cast
    /// that tells it (a picture of the
    /// policy's past the metadata's largest drawn at a lower scale: judgment-log 140).
    pub(super) fn cast_offscreen_captures(
        &mut self,
        now: MonoTime,
        changes: u64,
        hides: &mut HidesTexts<'_>,
    ) -> Vec<OffscreenCapture> {
        let mut jobs = Vec::new();
        for index in 0..self.screencast.casts.len() {
            jobs.extend(self.cast_window_job(index, (now, changes), hides));
            jobs.extend(self.cast_black_job(index, now));
            let cast = &self.screencast.casts[index];
            if !cast.sink.wants_cursor_image(changes) {
                continue;
            }
            let shown = cast.shows;
            let Some(scale) = shown.and_then(|key| self.session_scale(key, cast.scale)) else {
                continue;
            };
            let (cursor, scale) = match self.cursor_capture_within(scale, CURSOR_SIZE_MAX) {
                Some((cursor, at)) => (Some(cursor), at),
                None => (None, scale),
            };
            let sink = &mut self.screencast.casts[index].sink;
            jobs.extend(sink.cursor_job(cursor, scale, changes));
        }
        jobs
    }

    /// `[capture] policy_cursor` changed: the casts that tell the cursor ask for its image
    /// anew, and never tell the one asked for or read back before (G2-1).
    pub(super) fn casts_forget_cursor_images(&mut self) {
        for cast in &mut self.screencast.casts {
            cast.sink.forget_cursor_image();
        }
    }

    /// The scales the casts that tell the cursor draw its image at (their own, else their
    /// sources'): the policy's pictures are kept at them too under `[capture] policy_cursor
    /// = "image"` (judgment-log 140).
    /// Whether any active screen casts report cursor scales.
    pub(super) fn has_cast_cursor_scales(&self) -> bool {
        self.screencast.casts.iter().any(|c| c.sink.tells_cursor())
    }

    pub(super) fn cast_cursor_scales(&self) -> Vec<Scale120> {
        self.screencast
            .casts
            .iter()
            .filter(|c| c.sink.tells_cursor())
            .filter_map(|c| self.session_scale(c.shows?, c.scale))
            .collect()
    }

    /// The cast `index` shows `shows` from now on (a window at `scale`; black without a source),
    /// and nothing of what it showed. What its stream offers is the caller's to change.
    fn point_cast(&mut self, index: usize, shows: Option<SourceKey>, scale: Option<Scale120>) {
        let now = self.clock.now();
        let captured = shows.and_then(|key| self.mark_captured(key, scale));

        let cast = &mut self.screencast.casts[index];
        let before = cast.shows;
        cast.sink
            .switch_source(switchable::cursor_over(shows, cast.cursor));
        cast.shows = shows;
        cast.scale = scale;
        cast.offscreen = switchable::offscreen(shows);
        cast.asked = None;
        cast.ready = cast.ready.map(|_| now);
        cast._captured = captured;
        let sink = cast.sink.id;
        self.capture
            .scheduler_mut()
            .retarget(sink, switchable::paced(shows), now);
        for key in [before, shows].into_iter().flatten() {
            if let Some(window) = self.source_window(key) {
                self.pace_window(window);
            }
        }
    }

    /// The frame of the window cast `index` to draw on its offscreen, if one is due at `now`
    /// (`changes` counted so far) and its stream took the window's size.
    fn cast_window_job(
        &mut self,
        index: usize,
        (now, changes): (MonoTime, u64),
        hides: &mut HidesTexts<'_>,
    ) -> Option<OffscreenCapture> {
        let cast = &self.screencast.casts[index];
        let (key, fixed, asked, sink) = (cast.shows?, cast.scale, cast.asked, cast.sink.id);
        let offscreen = cast.offscreen.clone()?;
        let window = self.source_window(key)?;
        let size = self.source_size(key, fixed)?;
        let scale = self.session_scale(key, fixed)?;
        if cast.sink.size() != Some(size) {
            // Its new size is not taken yet.
            return None;
        }
        let paced = Paced::Frames(key);
        if asked != Some(changes) {
            self.capture.scheduler_mut().source_changed(paced);
        }
        let (_, due) = self
            .capture
            .scheduler()
            .due(paced, now)
            .into_iter()
            .find(|(id, _)| *id == sink)?;
        if due == Due::Changed && asked == Some(changes) {
            return None;
        }
        let view = self.dressed_view(window, scale, now, hides)?;
        let black = view.is_black();
        let WindowView {
            content,
            frame,
            color,
        } = view;
        let cursor = (!black).then(|| self.cursor_on(key, fixed)).flatten();
        // A window's offscreen has no cursor tile: its metadata cast keeps the plain cursor.
        let shown = self.share_asked(window, scale, black);
        let encode = self.ride_cast(sink, (due, now), color, (cursor, false), shown)?;
        self.screencast.casts[index].asked = Some(changes);
        Some(OffscreenCapture {
            key: offscreen,
            size,
            scale,
            content,
            frame,
            captures: vec![encode],
        })
    }

    /// The black frame of the cast `index`, if it shows nothing and one is due at `now`, of the
    /// size its stream took last (what was shown before had it: nothing is negotiated for it).
    fn cast_black_job(&mut self, index: usize, now: MonoTime) -> Option<OffscreenCapture> {
        let cast = &self.screencast.casts[index];
        if cast.shows.is_some() {
            return None;
        }
        let (key, sink) = (cast.offscreen.clone()?, cast.sink.id);
        let size = cast.sink.size()?;
        let scheduler = self.capture.scheduler();
        let mut due = scheduler.due(Paced::Nothing, now).into_iter();
        let (_, due) = due.find(|(id, _)| *id == sink)?;
        let color = CaptureColor::default();
        let encode = self.ride_cast(sink, (due, now), color, (None, false), None)?;
        Some(OffscreenCapture {
            key,
            size,
            scale: Scale120::ONE,
            content: CaptureContent::Withheld,
            frame: None,
            captures: vec![encode],
        })
    }

    /// When the capture engine is to run next (a paced sink's deadline, a cast's new size,
    /// the end of a capture tone's hold, `app::capture`'s `tone`, the next turn of a shared
    /// window's Captured look, `app::capture`'s `shared`, the next follow of a moving
    /// decoration that a share of its window's frame shows, `app::capture`'s `motion`, the end
    /// of a wait of captures something is hidden from, `app::capture`'s `redacted`, the next
    /// step of a window shot, `app::screenshot`'s `window`, the next look for the buffers a
    /// cast's consumer has all of, [`stall`]): the backends wake the loop then
    /// and call [`Self::capture_deadline_passed`]. A deadline the last wake did not move on
    /// (nothing was drawn) is [`WAKE_AGAIN`] after it; a look's turn, a decoration's motion and
    /// a window shot's step never wait again (the wake's iteration takes them; a window shot's
    /// deadline is always to come).
    pub(crate) fn capture_deadline(&self) -> Option<MonoTime> {
        let looks = self.shared_looks_deadline();
        let motion = self.frame_motion_deadline();
        let paced = self.paced_capture_deadline();
        let shots = self.window_shots_deadline();
        let casts = self.screencast.casts.iter();
        paced
            .into_iter()
            .chain(looks)
            .chain(motion)
            .chain(shots)
            .chain(casts.filter_map(|cast| cast.sink.stall_deadline()))
            .min()
    }

    /// Looks for the buffers that consumers have all of, as is due at `now`, which draws nothing;
    /// ends the casts of those that give none back. What the consumers did until now comes first:
    /// it may have ended the wait.
    fn look_for_cast_buffers(&mut self, now: MonoTime) {
        let due = |cast: &Cast| cast.sink.stall_deadline().is_some_and(|due| due <= now);
        if self.screencast.casts.iter().any(due) {
            self.dispatch_casts();
        }
        let casts = self.screencast.casts.iter_mut();
        let stuck = casts.filter_map(|cast| (!cast.sink.look_for_buffers(now)).then_some(cast.id));
        for id in stuck.collect::<Vec<_>>() {
            tracing::warn!(cast = id.get(), "no buffer of a cast was free for too long");
            self.end_cast(id, "none of its buffers was free for too long");
        }
        self.follow_cast_streams();
    }

    /// When the capture engine's own work is due (a paced sink's deadline, a cast's new size,
    /// a tone's hold's end, the end of a wait since a draw that failed, which stands for the
    /// deadlines of the sinks that wait; [`WAKE_AGAIN`] after a wake that did not move it on):
    /// the capture deadline but for a shared window's look. A cast that waits for its consumer
    /// has none: nothing can be drawn for it until then.
    fn paced_capture_deadline(&self) -> Option<MonoTime> {
        let offers = self
            .screencast
            .casts
            .iter()
            .filter_map(|c| c.debounce.deadline());
        let next = self
            .capture
            .scheduler()
            .next_deadline(|sink, key| self.shares_wait(key) || self.waits_for_consumer(sink))
            .into_iter()
            .chain(offers)
            .chain(self.capture.tones().deadline())
            .chain(self.redacted_captures_deadline())
            .min();
        next.map(|next| match self.screencast.woken {
            Some(woken) if next <= woken => woken.checked_add(WAKE_AGAIN).unwrap_or(woken),
            _ => next,
        })
    }

    /// Whether `sink` is a cast's that waits for its consumer ([`CastSink::waits_for_consumer`]).
    fn waits_for_consumer(&self, sink: SinkId) -> bool {
        let cast = (self.screencast.casts.iter()).find(|cast| cast.sink.id == sink);
        cast.is_some_and(|cast| cast.sink.waits_for_consumer())
    }

    /// The capture deadline came: the outputs draw what is due (or encode their scenes as
    /// they are), and the sizes that stopped changing are offered. A wake for a shared
    /// window's look alone does nothing here (the iteration's flush turns it), so that it
    /// neither draws the outputs nor counts as a wake that drew nothing.
    pub(crate) fn capture_deadline_passed(&mut self) {
        let now = self.clock.now();
        self.look_for_cast_buffers(now);
        if self.paced_capture_deadline().is_none_or(|due| due > now) {
            return;
        }
        self.screencast.woken = Some(now);
        self.capture.tones_mut().woke(now);
        self.redacted_captures_due(now);
        self.offer_due(now);
        self.redraw_moved();
    }

    /// The offer of a cast of `key` (a window's at `scale`), the cursor told as metadata if
    /// `cursor`: its size and its output's refresh, and the formats (dmabufs of the
    /// renderer's modifiers, memfds); `None` once the source is gone.
    fn cast_offer(
        &self,
        key: SourceKey,
        scale: Option<Scale120>,
        cursor: bool,
    ) -> Option<SourceOffer> {
        let size = self.source_size(key, scale)?;
        let output = match key {
            SourceKey::Output(id) => Some(id),
            SourceKey::Toplevel(_) => self
                .source_window(key)
                .and_then(|window| self.output_of_window(window)),
        };
        let fps = output
            .and_then(|id| self.outputs.get(id))
            .and_then(|entry| entry.output.current_mode())
            .map(|m| u32::try_from(m.refresh).unwrap_or(0).div_ceil(1000))
            .filter(|fps| *fps > 0)
            .unwrap_or(DEFAULT_FPS);
        let mut formats = self.sdr_formats();
        let hdr = if self.config().capture.pipewire_hdr
            && let SourceKey::Output(id) = key
            && self.pq_monitor(id)
        {
            self.screencast
                .hdr_sizes
                .iter()
                .find_map(|&(output, mode, supported)| {
                    (output == id && mode == size).then_some(supported)
                })
        } else {
            Some(false)
        };
        if hdr == Some(true) {
            formats.insert(0, self.carried(XRGB2101010));
        }
        Some(SourceOffer {
            offer: StreamOffer {
                width: u32::try_from(size.w()).ok()?,
                height: u32::try_from(size.h()).ok()?,
                sizes: None,
                max_fps: fps,
                formats,
                cursor,
            },
            awaiting_probe: hdr.is_none(),
        })
    }

    /// The offer of a cast that shows nothing: black of this width and height, up to this many
    /// frames a second; the cursor told as metadata if `cursor`.
    fn black_offer(&self, (width, height, max_fps): (u32, u32, u32), cursor: bool) -> StreamOffer {
        StreamOffer {
            width,
            height,
            sizes: None,
            max_fps,
            formats: self.sdr_formats(),
            cursor,
        }
    }

    /// The formats every cast offers.
    fn sdr_formats(&self) -> Vec<FormatOffer> {
        CAST_FORMATS.map(|code| self.carried(code)).into()
    }

    /// The format `code` with what carries it: dmabufs of the renderer's modifiers, memfds.
    fn carried(&self, code: u32) -> FormatOffer {
        FormatOffer {
            fourcc: code,
            modifiers: Fourcc::try_from(code)
                .map(|code| self.capture.dmabuf_modifiers(code))
                .unwrap_or_default()
                .iter()
                .map(|modifier| u64::from(*modifier))
                .collect(),
        }
    }

    /// The transform the frames of a cast that `shows` this are told: an output's.
    fn cast_transform(&self, shows: Option<SourceKey>) -> u32 {
        match shows {
            Some(SourceKey::Output(id)) => self
                .outputs
                .get(id)
                .map_or(0, |o| spa_transform(o.frame.transform())),
            Some(SourceKey::Toplevel(_)) | None => 0,
        }
    }

    /// GBM on the render node the renderer draws with, for the casts' dmabufs; none
    /// without one (memfds only).
    fn cast_gbm(&self) -> Option<crate::app::nested::HostAllocator> {
        let node = self.capture.dmabuf_node()?;
        crate::app::nested::host_allocator_on(DrmNodeId::from_dev(node))
            .map_err(|e| tracing::warn!(%e, "no GBM for the screen casts: memfds only"))
            .ok()
    }
}

#[cfg(test)]
mod remote_tests {
    use super::*;

    /// m3-plan 3 の 47: `PIPEWIRE_REMOTE` names the socket; without it only kokeWM's own
    /// session names PipeWire's own socket in its runtime directory; a relative name is
    /// refused.
    #[test]
    fn the_pipewire_remote_is_named_explicitly() {
        let path = |p: &str| Some(PipeWireRemote::new(p).unwrap());
        let os = |s: &'static str| Some(OsStr::new(s));
        assert_eq!(
            pipewire_remote(os("/tmp/x/pw"), os("/run/user/1000"), SessionKind::Nested),
            path("/tmp/x/pw")
        );
        assert_eq!(
            pipewire_remote(None, os("/run/user/1000"), SessionKind::Own),
            path("/run/user/1000/pipewire-0")
        );
        assert_eq!(
            pipewire_remote(None, os("/run/user/1000"), SessionKind::Nested),
            None
        );
        assert_eq!(
            pipewire_remote(os("pipewire-0"), os("/run/user/1000"), SessionKind::Own),
            None
        );
        assert_eq!(pipewire_remote(None, None, SessionKind::Own), None);
    }

    #[test]
    fn the_interval_is_the_negotiated_rate() {
        assert_eq!(interval((60, 1)), Some(Duration::from_secs_f64(1.0 / 60.0)));
        assert_eq!(
            interval((30_000, 1001)),
            Some(Duration::from_secs_f64(1001.0 / 30_000.0))
        );
        assert_eq!(interval((0, 1)), None, "a variable rate");
    }
}
