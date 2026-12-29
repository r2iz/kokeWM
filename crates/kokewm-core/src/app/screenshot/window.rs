// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's picture drawn from its own layers, with its decoration and its shadow, on a
//! transparent background, for kokectl (`kokectl screenshot window`; judgment-log 149.8, plan
//! section 5 S3b).
//!
//! - A shot is asked by the IPC ([`State::shoot_window`]): the focused window as `debug
//!   toplevels --focused` names it, or a window by its identifier of this launch; refused while
//!   the session is locked, with the spool unusable or full, with eight tickets live, or with
//!   a frame already past the window shots' limits ([`super::limits`]). It answers a ticket at
//!   once ([`super::tickets`]), by which the caller asks its state
//!   ([`State::window_shot_status`]) until it is written into the spool ([`super::spool`]) or
//!   failed. It is taken at the scale of the window's own output, fixed at the request.
//! - The runtime draws one waiting shot a loop, after the shares (`app::runtime::shots`), in
//!   the State's order: [`State::window_shot_due`] answers which shot draws (a dressed shot
//!   whose texts are not up waits up to [`READY_WAIT`], without holding the shots behind it),
//!   [`State::window_shot_admit`] checks the drawn extent against the limits, the bytes in
//!   flight and the offscreen pool's room (every live window stream's layers kept free:
//!   [`pool_admits`]), and [`State::window_shot_encode`] gives its capture of the shot's own
//!   layer into the compositor's memory with its alpha (`layer_picture::layer_readback`),
//!   forced, without the cursor, with the window's tone now ([`State::window_shot_color`]).
//! - Once read back, one writer thread at a time makes its PNG (straight alpha, cut to what
//!   shows) into its ticket's file in the spool; the runtime gives the shot's offscreen bytes
//!   back to the pool in the next loop ([`State::take_window_shot_read_back`]).
//! - A shot fails, its ticket telling why, when its window goes, the device is lost while it
//!   is drawn, the session locks before it is read back, its window's scale changed (or no
//!   output shows it), the renderer refuses or drops its capture, it is not read back within
//!   [`SHOT_DEADLINE`], its file cannot be begun (the spool's files hold 256 MiB already) or
//!   written, or its writer stops (a panic: judgment-log 149.11). A shot counts as a capture
//!   until it is written or failed (the indicator's badge, the `capture` event).

use std::path::Path;
use std::sync::mpsc;
use std::task::Poll;
use std::time::Duration;

use koke_geom::Scale120;
use koke_render::OffscreenUse;
use koke_time::{Clock as _, MonoTime};
use smithay::desktop::Window;
use smithay::utils::{Physical, Rectangle, Size};

use super::layer_picture::{LayerPixels, layer_readback, picture_of, uncut_picture_of};
use super::limits::{Held, InFlight, PictureSize, WINDOW_IN_FLIGHT};
use super::memory::{self, Drawn, PictureFailure, PictureReply, Witness};
use super::save;
use super::spool::{Spool, SpoolDir};
use super::tickets::{Fetched, IssueError, Ticket, Tickets};
use crate::app::State;
use crate::app::capture::{CaptureColor, SourceKey};
use crate::app::color::{HdrContent, planned_colors};
use crate::app::ui::paint::captures::Undressed;
use crate::app::ui::text_cache::ShotViewer;
use crate::capture::Audience;
use crate::output::capture::{
    CaptureDelivery, CaptureEncode, CaptureOutcome, CaptureReceipt, CaptureTone, HostImage,
    Receipt, capture_ticket,
};
use crate::vk_smithay::renderer::generation::layer_class_bytes;
use crate::wm::WindowId;
use crate::wm::export::ExportId;

/// How long a dressed shot waits for its texts and images to be up before it is drawn with
/// what is up (inferred).
pub(crate) const READY_WAIT: Duration = Duration::from_millis(500);
/// How long a shot may take from its request to its readback (inferred; within kokectl's
/// 10 s with the writer after it).
pub(crate) const SHOT_DEADLINE: Duration = Duration::from_secs(3);
/// How many random values a request draws before it gives up on a free ticket.
const DRAWS: usize = 4;

/// Why a window's shot is refused, or fails before it is drawn.
const HIDDEN: &str = "a [[capture.hide]] rule hides the window from every capture";
/// Why a dressed shot fails whose title bar does not follow the window's title in time.
const OLD_TITLE: &str =
    "the window's title bar still shows a title that a [[capture.hide]] rule hides";

/// Why a window shot was not taken at its request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShotRefusal {
    /// No such window (no focus, an unknown identifier).
    NotFound(String),
    /// The shot cannot be taken now (locked, the spool, the tickets, the limits).
    Refused(String),
}

/// A written window shot, as its ticket tells it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WrittenShot {
    /// Its file in the spool.
    pub(crate) path: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Its pixels per logical pixel.
    pub(crate) scale: f64,
    /// Drawn with kokeWM's decoration.
    pub(crate) dressed: bool,
    /// Why it was not dressed (the shot's own words).
    pub(crate) undressed: Option<String>,
    /// Everything it shows was up when it was drawn (false: drawn past [`READY_WAIT`]).
    pub(crate) ready: bool,
}

/// A window shot's state, as [`State::window_shot_status`] tells it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ShotStatus {
    Pending,
    Written(WrittenShot),
    Failed(String),
    /// No live ticket of that name.
    NotFound,
}

/// How a waiting shot would be drawn now: dressed, with how many of its lookups drew nothing
/// yet, or undressed and why.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShotLook {
    /// Dressed in its decoration, with `unready` lookups not drawn yet.
    Dressed { unready: usize },
    /// Its decoration draws nothing in an image yet, with `unready` lookups not drawn (a
    /// title-only decoration whose title is not up): drawn, it is undressed
    /// ([`Undressed::NothingDrawn`]).
    Bare { unready: usize },
    /// Not dressed, and why.
    Undressed(Undressed),
    /// Its surfaces alone, as asked.
    Raw,
    /// Its decoration still shows a former title, which a rule hides from the screenshots.
    Withheld,
}

impl ShotLook {
    /// The look of a shot whose pieces were made, with `unready` lookups not drawn yet:
    /// dressed if they `draw` in an image, else bare while some lookup is not up, else
    /// undressed.
    pub(crate) fn made(draw: bool, unready: usize) -> Self {
        match (draw, unready) {
            (true, _) => Self::Dressed { unready },
            (false, 0) => Self::Undressed(Undressed::NothingDrawn),
            (false, _) => Self::Bare { unready },
        }
    }
}

/// What [`State::window_shot_due`] answers for a waiting shot.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Due {
    /// Draw it now: it is the loop's one.
    Draw,
    /// Its texts are not up and its bound has not passed: it waits.
    Wait,
    /// It is due, but the loop drew a shot already: the next loop draws it.
    Behind,
    /// It failed (its window's scale changed, it is gone).
    Failed,
}

/// A waiting shot, for the runtime's draw step.
#[derive(Clone, Debug)]
pub(crate) struct ShotJob {
    /// Its number (its layer's key and its texts' holders).
    pub(crate) n: u64,
    pub(crate) id: WindowId,
    pub(crate) window: Window,
    pub(crate) scale: Scale120,
    pub(crate) viewer: ShotViewer,
    /// It shows the window's surfaces alone ([`State::picture_window`]).
    pub(crate) raw: bool,
}

/// A shot admitted to lease its layer ([`State::window_shot_admit`]): what
/// [`State::window_shot_encode`] takes.
#[derive(Debug)]
pub(crate) struct Admitted {
    n: u64,
}

/// Why the offscreen pool has no room for a shot's layer ([`pool_admits`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PoolRefusal {
    /// The shot's layer is past a quarter of the pool's budget.
    #[error("the window is too large for one shot's share of the offscreen memory")]
    TooLarge,
    /// The shot's layer and the live window streams' layers do not fit beside what is in use.
    #[error("the renderer is short of offscreen memory")]
    Short,
}

/// The window shots under way, their tickets and their spool.
#[derive(Debug)]
pub(crate) struct WindowShots {
    tickets: Tickets<Result<WrittenShot, String>>,
    /// The spool once opened, or why it cannot be used; `None` before it is opened.
    spool: Option<Result<Spool, String>>,
    /// The bytes the window shots under way hold, within [`WINDOW_IN_FLIGHT`].
    in_flight: InFlight,
    /// The last shot's number.
    last: u64,
    shots: Vec<WindowShot>,
    /// A writer thread is writing a shot.
    writing: bool,
    /// A shot was read back since the runtime last took its pool back.
    read_back: bool,
    /// The draw step left a due shot for the next loop.
    behind: bool,
    /// The draw step under way drew a shot.
    drew: bool,
    done: (mpsc::Sender<Written>, mpsc::Receiver<Written>),
    /// The next writer thread panics before it writes (tests).
    #[cfg(test)]
    panics: bool,
}

impl Default for WindowShots {
    fn default() -> Self {
        Self {
            tickets: Tickets::default(),
            spool: None,
            in_flight: InFlight::capped(WINDOW_IN_FLIGHT),
            last: 0,
            shots: Vec::new(),
            writing: false,
            read_back: false,
            behind: false,
            drew: false,
            done: mpsc::channel(),
            #[cfg(test)]
            panics: false,
        }
    }
}

/// Who a window shot is for.
#[derive(Clone, Debug)]
enum Taker {
    /// The ticket's holder: a file in the spool, dressed and cut to what shows.
    Spool(Ticket),
    /// kokeWM itself: the raw layer uncut, in memory.
    Memory(PictureReply, Witness),
}

impl Taker {
    fn ticket(&self) -> Option<&Ticket> {
        match self {
            Self::Spool(ticket) => Some(ticket),
            Self::Memory(..) => None,
        }
    }

    fn is_abandoned(&self) -> bool {
        matches!(self, Self::Memory(reply, _) if reply.is_abandoned())
    }
}

/// One shot under way.
#[derive(Debug)]
struct WindowShot {
    n: u64,
    taker: Taker,
    id: WindowId,
    toplevel: ExportId,
    scale: Scale120,
    shadows: bool,
    asked: MonoTime,
    /// How it was drawn: dressed (or why not) and ready.
    drawn: Option<Look>,
    /// Its bytes in the shots' in flight and the window shots' own, from its admission.
    held: Vec<Held>,
    stage: Stage,
}

#[derive(Clone, Debug)]
struct Look {
    undressed: Option<Undressed>,
    ready: bool,
}

#[derive(Debug)]
enum Stage {
    /// Waits for the draw step.
    Waiting,
    /// The draw step drew it: its capture is encoded, or it fails, in the same step.
    Due,
    /// Its capture rides the renderer.
    Riding {
        receipt: CaptureReceipt,
        pixels: LayerPixels,
    },
    /// Its capture was submitted: read back once the GPU completed it.
    Drawn {
        delivery: Box<dyn CaptureDelivery>,
        pixels: LayerPixels,
    },
    /// Read back: waits for the writer.
    Queued(HostImage),
    /// Its writer thread writes it.
    Writing,
}

impl Stage {
    /// Its pixels are read back.
    fn read_back(&self) -> bool {
        matches!(self, Self::Queued(_) | Self::Writing)
    }
}

/// What a writer thread answers for shot `n`: its picture's size and its file's bytes, or why
/// it was not written.
#[derive(Debug)]
struct Written {
    n: u64,
    outcome: Result<(u32, u32, u64), String>,
}

/// The pool bytes a shot's layer of `extent` takes, with its client's layer of `client` for a
/// rounded client (whose tree is drawn through a layer of its own).
pub(crate) fn shot_bytes(extent: (i32, i32), client: Option<(i32, i32)>) -> u64 {
    let client = client.map_or(0, |(w, h)| layer_class_bytes(w, h));
    layer_class_bytes(extent.0, extent.1).saturating_add(client)
}

/// Whether the offscreen pool, of `pool`'s use, has room for a shot's layer of `shot` bytes
/// beside `reserve`, the bytes the live window streams' layers take: at most a quarter of the
/// budget, and all of it within the budget with what is in use (leased and returning).
pub(crate) fn pool_admits(pool: OffscreenUse, shot: u64, reserve: u64) -> Result<(), PoolRefusal> {
    if shot > pool.budget / 4 {
        return Err(PoolRefusal::TooLarge);
    }
    let total = pool.in_use.saturating_add(shot).saturating_add(reserve);
    if total > pool.budget {
        return Err(PoolRefusal::Short);
    }
    Ok(())
}

/// Why a shot is not dressed, in the shot's own words.
pub(crate) fn shot_words(reason: Undressed) -> &'static str {
    match reason {
        Undressed::OtherScale => "no output has the window's scale",
        Undressed::NoDecoration => "kokeWM draws no decoration for it",
        Undressed::Unplaced => "its place does not fit the output's coordinates",
        Undressed::ManagedColor => "its surfaces need color adaptation",
        Undressed::NothingDrawn => "its decoration draws nothing in a picture",
        Undressed::LayerRefused => "the renderer refused its layer an image",
    }
}

/// The spool's directory beside the IPC socket `socket` (`kokewm-<display>.sock`):
/// `kokewm-<display>-shots`.
pub(crate) fn spool_beside(socket: &Path) -> Option<std::path::PathBuf> {
    let name = socket.file_name()?.to_str()?;
    let stem = name.strip_suffix(".sock").unwrap_or(name);
    Some(socket.with_file_name(format!("{stem}-shots")))
}

/// Makes the picture of `image` into `ticket`'s file of `dir`: the picture's size and the
/// file's bytes (its RGBA bytes if its size cannot be read: never counted as nothing). A file
/// that cannot be made leaves what is at its name; one made and not written is removed.
fn write_shot(
    dir: &SpoolDir,
    ticket: &Ticket,
    image: &HostImage,
) -> Result<(u32, u32, u64), String> {
    let picture = picture_of(image).map_err(|e| e.to_string())?;
    let file = dir
        .create(ticket)
        .map_err(|e| format!("its file cannot be made: {e}"))?;
    let probe = file.try_clone();
    if let Err(e) = save::encode_into(file, &picture) {
        let _ = dir.remove(ticket);
        return Err(format!("its file cannot be written: {e}"));
    }
    let rgba = u64::from(picture.width) * u64::from(picture.height) * 4;
    let bytes = probe.and_then(|f| f.metadata()).map_or(rgba, |m| m.len());
    Ok((picture.width, picture.height, bytes))
}

/// Where a writer thread puts a shot's picture.
enum WriteTo {
    Spool(SpoolDir, Ticket),
    Memory(PictureReply),
}

impl WriteTo {
    /// Its picture's size, and its file's bytes (none in memory).
    fn write(&self, image: HostImage) -> Result<(u32, u32, u64), String> {
        match self {
            Self::Spool(dir, ticket) => write_shot(dir, ticket, &image),
            Self::Memory(reply) => {
                let outcome = uncut_picture_of(image)
                    .map_err(|e| PictureFailure::Failed(e.to_string()))
                    .and_then(|picture| memory::encoded(&picture));
                reply.settle(outcome);
                Ok((0, 0, 0))
            }
        }
    }

    /// Runs `write` (a writer thread's [`Self::write`]), a panic of it (a fault of kokeWM's)
    /// answered as a failure, the ticket's file removed if it was made: the loop always gets
    /// an answer, so that the shot ends and the next one is written.
    fn guarded(
        &self,
        write: impl FnOnce() -> Result<(u32, u32, u64), String>,
    ) -> Result<(u32, u32, u64), String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(write)).unwrap_or_else(|_| {
            if let Self::Spool(dir, ticket) = self {
                let _ = dir.remove(ticket);
            }
            Err("its writer stopped (a fault of kokeWM's)".into())
        })
    }
}

impl State {
    /// Opens the window shots' spool at `path` and clears what a kokeWM before left there; a
    /// spool that cannot be used refuses every window shot, naming why.
    pub(crate) fn open_window_shot_spool(&mut self, path: &Path) {
        let opened = if path.to_str().is_none() {
            Err(format!("the spool {} is not a UTF-8 path", path.display()))
        } else {
            Spool::open(path, rustix::process::getuid())
                .and_then(|mut spool| spool.clear().map(|()| spool))
                .map_err(|e| e.to_string())
        };
        match &opened {
            Ok(_) => tracing::info!(path = %path.display(), "the window shots' spool is open"),
            Err(why) => tracing::warn!(why, "window shots cannot be taken"),
        }
        self.screenshots.window.spool = Some(opened);
    }

    /// Takes a picture of `target` (a window's identifier of this launch; the focused window
    /// without one), with its theme's shadow if `shadow`: its ticket, or why not.
    pub(crate) fn shoot_window(
        &mut self,
        target: Option<&str>,
        shadow: bool,
    ) -> Result<Ticket, ShotRefusal> {
        let refused = |why: String| ShotRefusal::Refused(why);
        if self.session_locked() {
            return Err(refused("the session is locked".into()));
        }
        let coming = (self.screenshots.window.shots.iter())
            .filter(|shot| shot.taker.ticket().is_some())
            .count();
        match &mut self.screenshots.window.spool {
            None => return Err(refused("kokeWM has no spool for window shots".into())),
            Some(Err(why)) => return Err(refused(why.clone())),
            Some(Ok(spool)) => spool.admits(coming).map_err(|e| refused(e.to_string()))?,
        }
        self.refresh_published();
        let (toplevel, id) = self.shot_target(target)?;
        let scale = self.window_shot_scale(toplevel, id)?;
        let named = self.toplevel_list().identifier(toplevel);
        let now = self.clock.now();
        let ticket = self.issue_window_shot_ticket(now)?;
        self.queue_window_shot(Taker::Spool(ticket.clone()), (toplevel, id), scale, shadow);
        tracing::info!(
            %ticket,
            window = %named,
            slot = %id,
            shadow,
            "a window screenshot is asked"
        );
        Ok(ticket)
    }

    /// Takes a picture of window `id`'s surfaces and popups alone, uncut, into memory. Refused
    /// as a shot is, but for the spool and the tickets, which it does not use.
    pub(crate) fn picture_window(
        &mut self,
        id: WindowId,
        reply: PictureReply,
        witness: Witness,
    ) -> Result<(), ShotRefusal> {
        if self.session_locked() {
            return Err(ShotRefusal::Refused("the session is locked".into()));
        }
        let toplevel = (self.toplevel_list().id_of(id))
            .ok_or_else(|| ShotRefusal::NotFound("the window is not listed".into()))?;
        let scale = self.window_shot_scale(toplevel, id)?;
        self.queue_window_shot(Taker::Memory(reply, witness), (toplevel, id), scale, false);
        Ok(())
    }

    /// The scale a shot of window `id` is taken at now: its output's, if its frame is within
    /// the limits at it and the rules hide it from no screenshot.
    fn window_shot_scale(&self, toplevel: ExportId, id: WindowId) -> Result<Scale120, ShotRefusal> {
        let refused = |why: String| ShotRefusal::Refused(why);
        if self.window_hidden_from(id, Audience::Shot) {
            return Err(refused(HIDDEN.into()));
        }
        let scale = self
            .source_scale(SourceKey::Toplevel(toplevel))
            .ok_or_else(|| refused("no output shows the window".into()))?;
        let record = (self.windows.get(id))
            .ok_or_else(|| ShotRefusal::NotFound("the window went".into()))?;
        let frame = self.frame_size(record.window());
        PictureSize::of_window_frame(frame.w(), frame.h(), scale.as_f64())
            .map_err(|e| refused(e.to_string()))?;
        Ok(scale)
    }

    fn queue_window_shot(
        &mut self,
        taker: Taker,
        (toplevel, id): (ExportId, WindowId),
        scale: Scale120,
        shadows: bool,
    ) {
        let asked = self.clock.now();
        let shots = &mut self.screenshots.window;
        shots.last += 1;
        shots.shots.push(WindowShot {
            n: shots.last,
            taker,
            id,
            toplevel,
            scale,
            shadows,
            asked,
            drawn: None,
            held: Vec::new(),
            stage: Stage::Waiting,
        });
    }

    /// The toplevel `target` names (by its identifier, or the focused one), and its window.
    fn shot_target(&self, target: Option<&str>) -> Result<(ExportId, WindowId), ShotRefusal> {
        let list = self.toplevel_list();
        let found = list.list().iter().find(|toplevel| match target {
            Some(id) => list.identifier(toplevel.id) == id,
            None => toplevel.state.focused,
        });
        let missing = || match target {
            Some(_) => "no mapped window has that identifier".into(),
            None => "no window has the focus".into(),
        };
        let toplevel = found.ok_or_else(|| ShotRefusal::NotFound(missing()))?.id;
        let id = list
            .window(toplevel)
            .ok_or_else(|| ShotRefusal::NotFound(missing()))?;
        Ok((toplevel, id))
    }

    /// A new ticket at `now`, of a random value whose name no live ticket and no file in the
    /// spool has.
    fn issue_window_shot_ticket(&mut self, now: MonoTime) -> Result<Ticket, ShotRefusal> {
        let shots = &mut self.screenshots.window;
        let Some(Ok(spool)) = &shots.spool else {
            return Err(ShotRefusal::Refused(
                "kokeWM has no spool for window shots".into(),
            ));
        };
        for _ in 0..DRAWS {
            let mut random = [0; 8];
            rustix::rand::getrandom(&mut random, rustix::rand::GetRandomFlags::empty())
                .map_err(|e| ShotRefusal::Refused(format!("no random ticket: {e}")))?;
            match shots
                .tickets
                .issue(now, u64::from_ne_bytes(random), |t| spool.holds(t))
            {
                Ok(ticket) => return Ok(ticket),
                Err(IssueError::Full) => {
                    return Err(ShotRefusal::Refused(IssueError::Full.to_string()));
                }
                Err(IssueError::Taken) => {}
            }
        }
        Err(ShotRefusal::Refused("no free ticket".into()))
    }

    /// The state of `ticket`'s shot: pending, or written or failed (told once: the ticket is
    /// gone after).
    pub(crate) fn window_shot_status(&mut self, ticket: &str) -> ShotStatus {
        let Some(ticket) = Ticket::parse(ticket) else {
            return ShotStatus::NotFound;
        };
        match self.screenshots.window.tickets.fetch(&ticket) {
            None => ShotStatus::NotFound,
            Some(Fetched::Pending) => ShotStatus::Pending,
            Some(Fetched::Done(Ok(written))) => ShotStatus::Written(written),
            Some(Fetched::Done(Err(why))) => ShotStatus::Failed(why),
        }
    }

    /// The draw step of a loop begins: it draws no shot yet, and leaves none behind.
    pub(crate) fn window_shots_step_begins(&mut self) {
        let shots = &mut self.screenshots.window;
        shots.drew = false;
        shots.behind = false;
    }

    /// The waiting shots, oldest first.
    pub(crate) fn window_shot_jobs(&self) -> Vec<ShotJob> {
        (self.screenshots.window.shots.iter())
            .filter(|shot| matches!(shot.stage, Stage::Waiting) && !shot.taker.is_abandoned())
            .filter_map(|shot| {
                Some(ShotJob {
                    n: shot.n,
                    id: shot.id,
                    window: self.windows.get(shot.id)?.window().clone(),
                    scale: shot.scale,
                    viewer: ShotViewer {
                        shot: shot.n,
                        shadows: shot.shadows,
                    },
                    raw: shot.taker.ticket().is_none(),
                })
            })
            .collect()
    }

    /// Shot `n`'s layer was drawn, covering `rect` with the window's geometry at `geometry`:
    /// whoever takes it in memory notes what it shows, before anything else is dispatched.
    pub(crate) fn window_shot_drawn(
        &self,
        n: u64,
        rect: Rectangle<i32, Physical>,
        geometry: Rectangle<i32, Physical>,
    ) {
        let Some(shot) = self.screenshots.window.shots.iter().find(|s| s.n == n) else {
            return;
        };
        if let Taker::Memory(_, witness) = &shot.taker {
            let scale = shot.scale;
            witness.saw(
                self,
                Drawn::Window {
                    rect,
                    geometry,
                    scale,
                },
            );
        }
    }

    /// Whether `job`'s shot, looking as `look` now (`now`), draws in this loop's step: the
    /// one shot of the loop, unless its texts are not up within [`READY_WAIT`] (it waits,
    /// holding no shot behind it) or the step drew one already (it is behind). A shot whose
    /// window's scale is no longer the one it was asked at fails.
    pub(crate) fn window_shot_due(&mut self, job: &ShotJob, look: ShotLook, now: MonoTime) -> Due {
        let Some(at) = self.waiting_shot(job.n) else {
            return Due::Failed;
        };
        let shot = &self.screenshots.window.shots[at];
        let changed = match self.source_scale(SourceKey::Toplevel(shot.toplevel)) {
            None => Some("no output shows the window"),
            Some(scale) if scale != shot.scale => {
                Some("the window's output changed its scale; take it again")
            }
            Some(_) if self.window_hidden_from(shot.id, Audience::Shot) => Some(HIDDEN),
            Some(_) => None,
        };
        if let Some(why) = changed {
            self.window_shot_failed(job.n, why);
            return Due::Failed;
        }
        let bound = shot.asked.checked_add(READY_WAIT).unwrap_or(shot.asked);
        if look == ShotLook::Withheld {
            if now < bound {
                return Due::Wait;
            }
            self.window_shot_failed(job.n, OLD_TITLE);
            return Due::Failed;
        }
        let ready = match look {
            ShotLook::Dressed { unready } | ShotLook::Bare { unready } if unready > 0 => {
                if now < bound {
                    return Due::Wait;
                }
                false
            }
            _ => true,
        };
        let shots = &mut self.screenshots.window;
        if shots.drew {
            shots.behind = true;
            return Due::Behind;
        }
        shots.drew = true;
        let shot = &mut shots.shots[at];
        shot.drawn = Some(Look {
            undressed: match look {
                ShotLook::Dressed { .. } | ShotLook::Raw | ShotLook::Withheld => None,
                ShotLook::Bare { .. } => Some(Undressed::NothingDrawn),
                ShotLook::Undressed(reason) => Some(reason),
            },
            ready,
        });
        shot.stage = Stage::Due;
        Due::Draw
    }

    /// Admits `job`'s drawn shot, whose layer is `extent`, to lease its layer: its picture
    /// within the window shots' limits, its bytes (read back and picture) within the bytes in
    /// flight, and its layer (with its client's layer of `client`, for a rounded client) within
    /// the offscreen pool, of `pool`'s use, beside `reserve` ([`pool_admits`]). Otherwise the
    /// shot fails.
    pub(crate) fn window_shot_admit(
        &mut self,
        job: &ShotJob,
        extent: Size<i32, Physical>,
        pool: OffscreenUse,
        reserve: u64,
        client: Option<(i32, i32)>,
    ) -> Option<Admitted> {
        let admitted = (|| {
            let size = PictureSize::of_window(extent.w, extent.h).map_err(|e| e.to_string())?;
            let bytes = size.bytes().saturating_mul(2);
            let shared = self
                .screenshots
                .in_flight
                .reserve(bytes)
                .map_err(|e| e.to_string())?;
            let own = (self.screenshots.window.in_flight)
                .reserve(bytes)
                .map_err(|e| e.to_string())?;
            pool_admits(pool, shot_bytes((extent.w, extent.h), client), reserve)
                .map_err(|e| e.to_string())?;
            Ok::<_, String>(vec![shared, own])
        })();
        match admitted {
            Ok(held) => {
                let shot = self
                    .screenshots
                    .window
                    .shots
                    .iter_mut()
                    .find(|s| s.n == job.n)?;
                shot.held = held;
                Some(Admitted { n: job.n })
            }
            Err(why) => {
                self.window_shot_failed(job.n, why);
                None
            }
        }
    }

    /// The capture of `admitted`'s layer: into the compositor's memory with its alpha, forced,
    /// without the cursor, from nothing known, with the window's tone now. The shot rides it,
    /// and its texts' holders go (its layer was drawn with the pieces made before).
    pub(crate) fn window_shot_encode(&mut self, admitted: Admitted) -> Option<CaptureEncode> {
        let at = (self.screenshots.window.shots.iter()).position(|s| s.n == admitted.n)?;
        let color = self.window_shot_color(self.screenshots.window.shots[at].id);
        let (dest, pixels) = layer_readback();
        let (ticket, receipt) = capture_ticket();
        let shot = &mut self.screenshots.window.shots[at];
        shot.stage = Stage::Riding { receipt, pixels };
        let viewer = ShotViewer {
            shot: shot.n,
            shadows: shot.shadows,
        };
        // Its layer is drawn: its texts' holders go before its read-back (SHOT-A#4).
        self.ui_paint.forget_shot_texts(viewer);
        Some(CaptureEncode {
            dest,
            damage: Vec::new(),
            cursor: false,
            since: None,
            news_since: None,
            force: true,
            tone: color.tone,
            ticket,
        })
    }

    /// How a shot of `window` is encoded: by what the window shows now, read only (no stream's
    /// tone changes): tone mapped if it shows HDR content, gamut mapped if an SDR output shows
    /// it through the clamp, else clipped.
    pub(crate) fn window_shot_color(&self, window: WindowId) -> CaptureColor {
        let Some(record) = self.windows.get(window) else {
            return CaptureColor::default();
        };
        let content = HdrContent::of(record.window());
        let clamped = planned_colors()
            .window(record.window())
            .adapt()
            .is_some_and(|a| a.kind() == koke_color::AdaptKind::ClampOnly);
        let tone = if content.hdr {
            CaptureTone::ToneMapped
        } else if clamped {
            CaptureTone::GamutMapped
        } else {
            CaptureTone::Clip
        };
        CaptureColor {
            tone,
            beyond_white: content.beyond_white,
        }
    }

    /// Shot `n` failed, `why`: its ticket tells it.
    pub(crate) fn window_shot_failed(&mut self, n: u64, why: impl Into<String>) {
        let Some(at) = (self.screenshots.window.shots.iter()).position(|s| s.n == n) else {
            return;
        };
        let shot = self.screenshots.window.shots.remove(at);
        self.end_window_shot(shot, Err(why.into()));
    }

    /// Ends `shot` with `outcome`: its ticket tells it (if it still lives), its bytes held are
    /// given back, and its texts' holders go.
    fn end_window_shot(&mut self, shot: WindowShot, outcome: Result<WrittenShot, String>) {
        self.ui_paint.forget_shot_texts(ShotViewer {
            shot: shot.n,
            shadows: shot.shadows,
        });
        match shot.taker {
            Taker::Spool(ticket) => {
                match &outcome {
                    Ok(written) => tracing::info!(
                        %ticket,
                        width = written.width,
                        height = written.height,
                        scale = written.scale,
                        "a window screenshot is written"
                    ),
                    Err(why) => tracing::warn!(%ticket, why, "a window screenshot failed"),
                }
                self.screenshots.window.tickets.settle(&ticket, outcome);
            }
            Taker::Memory(reply, _) => {
                if let Err(why) = outcome {
                    reply.fail(why);
                }
            }
        }
    }

    /// The index of shot `n` if it waits.
    fn waiting_shot(&self, n: u64) -> Option<usize> {
        (self.screenshots.window.shots.iter())
            .position(|s| s.n == n && matches!(s.stage, Stage::Waiting))
    }

    /// Follows the window shots (once per loop iteration, with the screenshots): the tickets
    /// and the spool's files whose time passed go, the writer's answer is taken, each shot's
    /// capture moves on (drawn, read back) or fails (refused, dropped, past its deadline), and
    /// the oldest shot read back goes to the writer when none writes.
    pub(super) fn follow_window_shots(&mut self) {
        let now = self.clock.now();
        self.expire_window_shots(now);
        while let Ok(written) = self.screenshots.window.done.1.try_recv() {
            self.window_shot_written(written, now);
        }
        let unwanted = |s: &WindowShot| !s.stage.read_back() && s.taker.is_abandoned();
        self.fail_window_shots_of(unwanted, "nobody waits for it any more");
        let shots = std::mem::take(&mut self.screenshots.window.shots);
        let mut kept = Vec::with_capacity(shots.len());
        let mut ended = Vec::new();
        for mut shot in shots {
            match self.screenshots.window.progress(&mut shot, now) {
                Ok(()) => kept.push(shot),
                Err(why) => ended.push((shot, why)),
            }
        }
        self.screenshots.window.shots = kept;
        for (shot, why) in ended {
            self.end_window_shot(shot, Err(why));
        }
        self.write_next_window_shot();
    }

    /// The tickets issued and the spool's files written [`super::tickets::TICKET_LIFE`] and
    /// [`super::spool::FILE_LIFE`] before `now` go; a shot whose ticket went is dropped unless
    /// its writer writes it (its file is counted when written, and goes with its time).
    fn expire_window_shots(&mut self, now: MonoTime) {
        let shots = &mut self.screenshots.window;
        if shots.tickets.deadline().is_some_and(|due| due <= now) {
            let gone = shots.tickets.expire(now);
            let expired = |s: &WindowShot| {
                !matches!(s.stage, Stage::Writing)
                    && s.taker.ticket().is_some_and(|t| gone.contains(t))
            };
            self.fail_window_shots_of(expired, "its ticket expired");
        }
        let shots = &mut self.screenshots.window;
        if let Some(Ok(spool)) = &mut shots.spool
            && spool.deadline().is_some_and(|due| due <= now)
        {
            spool.expire(now);
        }
    }

    /// The writer answered `written` at `now`: its shot is written (its file counted in the
    /// spool) or failed.
    fn window_shot_written(&mut self, written: Written, now: MonoTime) {
        let shots = &mut self.screenshots.window;
        shots.writing = false;
        let Some(at) = shots.shots.iter().position(|s| s.n == written.n) else {
            return;
        };
        let shot = shots.shots.remove(at);
        let Taker::Spool(ticket) = &shot.taker else {
            // Its writer answered the receipt.
            let why = written.outcome.err().unwrap_or_default();
            self.end_window_shot(shot, Err(why));
            return;
        };
        let outcome = match (written.outcome, &mut shots.spool) {
            (Ok((width, height, bytes)), Some(Ok(spool))) => {
                spool.written(ticket.clone(), bytes, now);
                let look = shot.drawn.clone().unwrap_or(Look {
                    undressed: None,
                    ready: true,
                });
                Ok(WrittenShot {
                    path: spool.dir().path_of(ticket).to_string_lossy().into_owned(),
                    width,
                    height,
                    scale: shot.scale.as_f64(),
                    dressed: look.undressed.is_none(),
                    undressed: look.undressed.map(|r| shot_words(r).to_owned()),
                    ready: look.ready,
                })
            }
            (Ok(_), _) => Err("the spool went".into()),
            (Err(why), _) => Err(why),
        };
        self.end_window_shot(shot, outcome);
    }

    /// Hands the oldest shot read back to a writer thread, if none writes: it makes its
    /// picture and writes it into its ticket's file in the spool. A shot whose file cannot be
    /// begun (no spool, or its files hold [`super::spool::SPOOL_MAX`] bytes: [`Spool::has_room`])
    /// fails, and the next one is looked at.
    fn write_next_window_shot(&mut self) {
        let (at, to) = loop {
            let shots = &mut self.screenshots.window;
            if shots.writing {
                return;
            }
            let Some(at) = (shots.shots.iter()).position(|s| matches!(s.stage, Stage::Queued(_)))
            else {
                return;
            };
            let room = match (&shots.shots[at].taker, &mut shots.spool) {
                (Taker::Memory(reply, _), _) => Ok(WriteTo::Memory(reply.clone())),
                (Taker::Spool(ticket), Some(Ok(spool))) => (spool.has_room())
                    .map(|()| WriteTo::Spool(spool.dir().clone(), ticket.clone()))
                    .map_err(|e| format!("its file cannot be begun: {e}")),
                _ => Err("kokeWM has no spool for window shots".into()),
            };
            match room {
                Ok(to) => break (at, to),
                Err(why) => {
                    let shot = shots.shots.remove(at);
                    self.end_window_shot(shot, Err(why));
                }
            }
        };
        let shots = &mut self.screenshots.window;
        let shot = &mut shots.shots[at];
        let Stage::Queued(image) = std::mem::replace(&mut shot.stage, Stage::Writing) else {
            unreachable!("the shot was found queued");
        };
        let (n, held) = (shot.n, std::mem::take(&mut shot.held));
        let send = shots.done.0.clone();
        #[cfg(test)]
        let panics = std::mem::take(&mut shots.panics);
        let wake = self.screenshots.wake.clone();
        #[cfg(test)]
        let gate = self.screenshots.writer_gate.clone();
        let spawned = std::thread::Builder::new()
            .name("koke-screenshot".into())
            .spawn(move || {
                let outcome = to.guarded(|| {
                    #[cfg(test)]
                    if panics {
                        panic!("a window shot's writer stops (tests)");
                    }
                    to.write(image)
                });
                drop(held);
                #[cfg(test)]
                if let Some(gate) = gate {
                    gate.pass();
                }
                let _ = send.send(Written { n, outcome });
                wake.wake();
            });
        match spawned {
            Ok(_) => self.screenshots.window.writing = true,
            Err(e) => self.window_shot_failed(n, format!("no thread to write it: {e}")),
        }
    }

    /// When the window shots are to be followed next, after now: a waiting shot's readiness
    /// bound while it is to come, else its deadline, and a drawn shot's deadline until it is
    /// read back; the next ticket's and spool file's expiry.
    pub(crate) fn window_shots_deadline(&self) -> Option<MonoTime> {
        let now = self.clock.now();
        let shots = &self.screenshots.window;
        let per_shot = shots.shots.iter().filter_map(|shot| {
            let deadline = shot.asked.checked_add(SHOT_DEADLINE);
            match shot.stage {
                Stage::Waiting => shot
                    .asked
                    .checked_add(READY_WAIT)
                    .filter(|&bound| bound > now)
                    .or(deadline),
                Stage::Due | Stage::Riding { .. } | Stage::Drawn { .. } => deadline,
                Stage::Queued(_) | Stage::Writing => None,
            }
        });
        let spool = match &shots.spool {
            Some(Ok(spool)) => spool.deadline(),
            _ => None,
        };
        per_shot
            .chain(shots.tickets.deadline())
            .chain(spool)
            .filter(|&due| due > now)
            .min()
    }

    /// How many window shots are under way (asked, not written or failed yet).
    pub(crate) fn window_shots_under_way(&self) -> usize {
        self.screenshots.window.shots.len()
    }

    /// The text viewers of the window shots that wait for the draw step (their holders stay;
    /// a drawn shot's went with its encode).
    pub(crate) fn window_shot_viewers(&self) -> Vec<ShotViewer> {
        (self.screenshots.window.shots.iter())
            .filter(|shot| matches!(shot.stage, Stage::Waiting))
            .map(|shot| ShotViewer {
                shot: shot.n,
                shadows: shot.shadows,
            })
            .collect()
    }

    /// Whether the loop owner is to iterate again for the window shots: the draw step left a
    /// due shot for the next loop and a shot still waits (one that ended since, by a lock, its
    /// window's going or its deadline, wakes no loop: only a step resets the mark), or a shot
    /// read back waits for its pool to be taken back.
    pub(crate) fn window_shots_behind(&self) -> bool {
        let shots = &self.screenshots.window;
        let waiting = (shots.shots.iter()).any(|s| matches!(s.stage, Stage::Waiting));
        (shots.behind && waiting) || shots.read_back
    }

    /// Whether a shot was read back since the last call: the runtime then gives the pool back
    /// what the shot's layer and capture held (once).
    pub(crate) fn take_window_shot_read_back(&mut self) -> bool {
        std::mem::take(&mut self.screenshots.window.read_back)
    }

    /// The session began to lock: every shot not read back fails (one read back is written:
    /// its pixels were read before the lock).
    pub(crate) fn window_shots_locked(&mut self) {
        self.fail_window_shots(|_| true, "the session locked before the window was drawn");
    }

    /// Window `id` went: its shots not read back fail.
    pub(super) fn window_shots_window_gone(&mut self, id: WindowId) {
        self.fail_window_shots(|shot| shot.id == id, "the window went before it was drawn");
    }

    /// The device was lost: the shots drawn on it and not read back fail (a waiting one is
    /// drawn on the next device).
    pub(super) fn window_shots_device_lost(&mut self) {
        self.fail_window_shots(
            |shot| !matches!(shot.stage, Stage::Waiting),
            "the device was lost while the window was drawn",
        );
    }

    /// Fails each shot not read back that `which` picks, with `why`.
    fn fail_window_shots(&mut self, which: impl Fn(&WindowShot) -> bool, why: &str) {
        self.fail_window_shots_of(|shot| !shot.stage.read_back() && which(shot), why);
    }

    /// Fails each shot `which` picks, with `why`.
    fn fail_window_shots_of(&mut self, which: impl Fn(&WindowShot) -> bool, why: &str) {
        let shots = std::mem::take(&mut self.screenshots.window.shots);
        let (failed, kept): (Vec<WindowShot>, Vec<WindowShot>) = shots.into_iter().partition(which);
        self.screenshots.window.shots = kept;
        for shot in failed {
            self.end_window_shot(shot, Err(why.into()));
        }
    }

    /// The bytes the window shots under way hold of the shots' in flight (tests).
    #[cfg(test)]
    pub(crate) fn window_shots_in_flight(&self) -> (u64, u64) {
        (
            self.screenshots.in_flight.bytes(),
            self.screenshots.window.in_flight.bytes(),
        )
    }

    /// The next window shot's writer thread panics before it writes (tests).
    #[cfg(test)]
    pub(crate) fn panic_next_window_shot_writer(&mut self) {
        self.screenshots.window.panics = true;
    }

    /// Puts a file in the spool that counts `bytes` (as if another shot wrote it) now (tests).
    #[cfg(test)]
    pub(crate) fn count_window_shot_file(&mut self, bytes: u64) {
        let now = self.clock.now();
        let Some(Ok(spool)) = &mut self.screenshots.window.spool else {
            panic!("no spool");
        };
        let ticket = Ticket::parse("shot-00000000000000aa").expect("a ticket");
        drop(spool.dir().create(&ticket).expect("a file"));
        spool.written(ticket, bytes, now);
    }
}

impl WindowShots {
    /// Moves `shot`'s capture on at `now`: its renderer's answer, its readback; `Err` with why
    /// it failed.
    fn progress(&mut self, shot: &mut WindowShot, now: MonoTime) -> Result<(), String> {
        if let Stage::Riding { receipt, .. } = &mut shot.stage {
            match receipt.take() {
                Receipt::Waiting => {}
                Receipt::Answered(CaptureOutcome::Drawn(drawn)) => {
                    let Stage::Riding { pixels, .. } =
                        std::mem::replace(&mut shot.stage, Stage::Waiting)
                    else {
                        unreachable!("the shot rides");
                    };
                    shot.stage = Stage::Drawn {
                        delivery: drawn.delivery,
                        pixels,
                    };
                }
                Receipt::Answered(CaptureOutcome::Refused) => {
                    return Err("the renderer cannot draw it".into());
                }
                Receipt::Answered(CaptureOutcome::Unchanged) | Receipt::Dropped => {
                    return Err("the renderer dropped its capture".into());
                }
            }
        }
        if let Stage::Drawn { delivery, pixels } = &mut shot.stage {
            match delivery.poll() {
                Poll::Pending => {}
                Poll::Ready(Ok(())) => {
                    let image = pixels
                        .take()
                        .ok_or_else(|| "its pixels were not read back".to_owned())?;
                    shot.stage = Stage::Queued(image);
                    self.read_back = true;
                }
                Poll::Ready(Err(e)) => return Err(e.to_string()),
            }
        }
        let late = now.saturating_duration_since(shot.asked) >= SHOT_DEADLINE;
        if late && !shot.stage.read_back() {
            return Err(format!(
                "it was not drawn within {} s",
                SHOT_DEADLINE.as_secs()
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(in_use: u64, budget: u64) -> OffscreenUse {
        OffscreenUse { in_use, budget }
    }

    /// Plan D10 [R7]: a shot leases its layer only if every live window stream's layers still
    /// fit beside it and what is in use.
    #[test]
    fn a_shot_leaves_room_for_every_streams_layer() {
        assert_eq!(
            pool_admits(pool(600, 1000), 200, 300),
            Err(PoolRefusal::Short),
            "the streams' layers would not fit"
        );
        assert_eq!(pool_admits(pool(600, 1000), 200, 100), Ok(()));
        assert_eq!(pool_admits(pool(600, 1000), 200, 200), Ok(()), "exactly");
    }

    /// Plan D10 [R7]: one shot takes at most a quarter of the pool's budget.
    #[test]
    fn a_shot_past_a_quarter_of_the_budget_is_refused() {
        assert_eq!(
            pool_admits(pool(0, 1000), 251, 0),
            Err(PoolRefusal::TooLarge)
        );
        assert_eq!(pool_admits(pool(0, 1000), 250, 0), Ok(()));
    }

    /// Plan D10: a shot's bytes are its layer's size classes in FP16 (64-px steps to 1024,
    /// then 256), and a rounded client's layer of its own on top.
    #[test]
    fn a_shots_bytes_are_its_size_classes_and_a_rounded_clients_layer() {
        assert_eq!(shot_bytes((100, 100), None), 128 * 128 * 8);
        assert_eq!(shot_bytes((1100, 10), None), 1280 * 64 * 8);
        assert_eq!(
            shot_bytes((100, 100), Some((64, 65))),
            128 * 128 * 8 + 64 * 128 * 8,
            "the client's layer"
        );
    }

    /// Plan D15 [R23]: an undressed shot says why in its own words, none of a share's.
    #[test]
    fn every_undressed_reason_has_a_shots_words() {
        for reason in [
            Undressed::OtherScale,
            Undressed::NoDecoration,
            Undressed::Unplaced,
            Undressed::ManagedColor,
            Undressed::NothingDrawn,
            Undressed::LayerRefused,
        ] {
            let words = shot_words(reason);
            assert!(!words.contains("share"), "{reason:?}: {words}");
        }
        assert_eq!(
            shot_words(Undressed::OtherScale),
            "no output has the window's scale"
        );
        assert_eq!(
            shot_words(Undressed::NoDecoration),
            "kokeWM draws no decoration for it"
        );
    }

    /// Plan D13: the spool lies beside the IPC socket, named after it.
    #[test]
    fn the_spool_lies_beside_the_socket() {
        assert_eq!(
            spool_beside(Path::new("/run/user/7/kokewm-wayland-1.sock")),
            Some("/run/user/7/kokewm-wayland-1-shots".into())
        );
    }
}
