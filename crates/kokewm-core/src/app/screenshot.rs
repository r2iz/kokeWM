// SPDX-License-Identifier: GPL-3.0-or-later
//! Screenshots for `Shell.Screenshot` (m3-plan P6a, 4.4; ADR-024, ADR-010): the desktop, an
//! area of it or the focused window, drawn by the capture engine and written as a new PNG
//! file.
//!
//! - A shot covers an area of the desktop: the outputs' bounding box (the screen), the area
//!   asked for within it, or the focused window's frame or geometry. It is taken at the
//!   largest scale of the outputs under it that keeps its picture within the limits
//!   ([`PictureSize::fit`]), each of which draws the part of its scene the picture shows
//!   ([`region_shown`]) once into the compositor's memory (a forced capture that rides the
//!   output's next frame or an encode of its scene as it is: `CaptureDest::Host`), with the
//!   cursor if asked.
//! - A shot whose picture would be past the limits, or that would take the bytes the shots
//!   under way hold past theirs, is refused before anything is drawn ([`limits`]).
//! - Once every output's pixels are read back, a thread of the shot's own composes the
//!   picture (`compose`) and writes it (`save`), then answers the D-Bus thread: the main
//!   loop neither encodes nor writes.
//! - A capture the renderer drops (a frame that failed, the device lost) rides again; one it
//!   refuses, an output that goes or changes before its part is read back (its bytes were
//!   held, and its picture is composed, for the output as it was asked: CP-M6-4 I1-2; after,
//!   it ends nothing, its part's pixels being those asked), or a caller that stopped waiting
//!   ends the shot; so does the going of the window a pick's click took, before its picture
//!   is read back (I1-3), or its hiding another way (minimized, moved to a group its output
//!   does not show, hidden by the policy: J-5088 (4)), after which its shot rides no frame. A
//!   move of the window leaves the shot of its area be.
//! - The window shot is the desktop under the window's rectangle: what lies above the
//!   focused window shows too, until the toplevels' offscreen (m3-plan C3).
//!
//! The picks on kokeWM's own UI (m6-plan 4.6: `InteractiveScreenshot`, `SelectArea`,
//! `PickColor`) are one operation each ([`op`]), driven by the app ([`pick`]) over its
//! cover ([`cover`]); the picture one makes is a shot of this module's, answered through
//! the operation's one answer.
//!
//! | Module | One sentence |
//! |---|---|
//! | [`op`] | one pick's phases and its one answer, whatever ends it |
//! | [`pick`] | the pick as `State` drives it: its start, the input it owns, what ends it, its picture |
//! | [`cover`] | what the cover of one output shows while the user picks |
//! | [`select`] | what the user's pointer selects on the cover: an area, a window or a screen |
//! | [`label`] | the selection's size as strokes |
//! | [`compose`] | the picture of an area, made of the outputs' read back pixels |
//! | [`limits`] | the picture's size and the bytes the shots under way hold, within their limits |
//! | [`color`] | the color pick's readbacks of the pixels under the pointer, its magnifier and its answer |
//! | [`layer_picture`] | a window's layer read back with its alpha, and its pixels as a PNG's picture: straight alpha, cut to what shows |
//! | [`memory`] | a picture of a window or the desktop given back in memory, for kokeWM itself |
//! | [`tickets`] | the window shots' tickets: issued, looked at, fetched, expired |
//! | [`spool`] | the directory a window shot's file waits in until kokectl takes it |
//! | [`window`] | a window's picture drawn from its own layers, with its decoration and its shadow, on a transparent background, for kokectl |

#[cfg(all(test, feature = "testkit"))]
mod bus_tests;
mod color;
mod compose;
mod cover;
mod label;
mod layer_picture;
mod limits;
pub(crate) mod memory;
mod op;
mod pick;
#[cfg(all(test, feature = "testkit"))]
mod pick_tests;
mod save;
mod select;
mod spool;
#[cfg(all(test, feature = "testkit"))]
mod tests;
mod tickets;
mod window;
#[cfg(all(test, feature = "testkit"))]
pub(crate) mod window_tests;

pub(crate) use self::op::Abort;
pub(crate) use self::window::{Due, ShotJob, ShotLook, ShotRefusal, ShotStatus, spool_beside};

use std::path::PathBuf;
use std::sync::Arc;
use std::task::Poll;

use koke_dbus::Answer;
use koke_dbus::mutter::{ShotArea, ShotError, ShotKind, ShotName, ShotRequest, ShotResult};
use koke_geom::{Framebuffer, GlobalLogical, OutputFrame, Point, Rect, Size};

use self::compose::{OutputPicture, compose, region_shown};
use self::limits::{Held, InFlight, PictureSize, readback_bytes};
use self::memory::{Drawn, PictureReply, Witness};
use self::op::{PictureAnswer, PictureFacts, ScreenshotOp};
use super::State;
use super::outputs::OutputEntry;
use super::windows::geometry_size;
use crate::input::OutputId;
use crate::output::capture::{
    CaptureDelivery, CaptureDest, CaptureEncode, CaptureImageKey, CaptureOutcome, CaptureReceipt,
    CaptureTone, HostFormat, HostPixels, Receipt, capture_ticket,
};
use crate::wm::{Desk, WindowId};

/// Why a shot whose window a click took fails once that window is hidden before it is read
/// back.
const HIDDEN: &str = "the window was hidden before its picture was drawn";

/// The shots being taken, the pick under way, and where shots are written.
#[derive(Debug, Default)]
pub(crate) struct Screenshots {
    pending: Vec<Shot>,
    /// The bytes the shots under way hold (until their pictures are written).
    in_flight: InFlight,
    /// The pick under way, until it is done.
    pick: Option<ScreenshotOp>,
    /// What the user's pointer selects on the pick's cover.
    selection: select::Selection,
    /// The window a click on the cover would take, framed on it.
    candidate: Option<WindowId>,
    /// The identities of the cover's shapes, the n-th shape's the n-th (kept while it shows).
    cover_ids: Vec<smithay::backend::renderer::element::Id>,
    /// What the color pick under way reads (m6-plan X4).
    color: color::ColorPick,
    /// The directory shots are written in instead of the environment's (tests).
    dir: Option<PathBuf>,
    /// What each shot's writer calls once it answered: the loop's wake.
    wake: WriterWake,
    /// The window shots of `kokectl screenshot window`.
    window: window::WindowShots,
    /// Where the writers of the shots started from now on stop before they answer (tests).
    #[cfg(test)]
    writer_gate: Option<WriterGate>,
}

/// The loop's wake (a calloop ping), which a shot's writer calls once it answered: a quiet
/// loop then takes the answer at once (the pick it ends ends, and its picture is logged),
/// not at the next input or maintenance (m6-s11 2.1's s11-screenshot).
#[derive(Clone, Default)]
struct WriterWake(Option<Arc<dyn Fn() + Send + Sync>>);

impl WriterWake {
    fn wake(&self) {
        if let Some(wake) = &self.0 {
            wake();
        }
    }
}

impl std::fmt::Debug for WriterWake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("WriterWake")
            .field(&self.0.is_some())
            .finish()
    }
}

/// Who a shot's file is for.
#[derive(Debug)]
enum ShotTo {
    /// The caller of a `Screenshot` call.
    Caller(Answer<ShotResult>),
    /// The pick whose picture it is.
    Pick(PictureAnswer),
    /// Whoever holds the receipt: no file is written.
    Memory(PictureReply),
}

impl ShotTo {
    /// Whether nobody waits for the shot any more.
    fn is_abandoned(&self) -> bool {
        match self {
            Self::Caller(answer) => answer.is_abandoned(),
            Self::Pick(answer) => answer.is_unwanted(),
            Self::Memory(reply) => reply.is_abandoned(),
        }
    }

    /// Answers what became of the shot (a pick's file nobody takes is removed).
    fn send(self, result: ShotResult) {
        match self {
            Self::Caller(answer) => {
                answer.send(result);
            }
            Self::Pick(answer) => answer.deliver(result, None),
            Self::Memory(reply) => {
                if let Err(ShotError(why)) = result {
                    reply.fail(why);
                }
            }
        }
    }

    /// Answers the picture written at `path`, which `facts` tells (a pick is told it once
    /// it is its answer).
    fn written(self, path: PathBuf, facts: PictureFacts) {
        match self {
            Self::Caller(answer) => {
                answer.send(Ok(path));
            }
            Self::Pick(answer) => answer.deliver(Ok(path), Some(facts)),
            Self::Memory(reply) => reply.fail("its picture went to a file"),
        }
    }
}

/// A shot whose outputs draw.
#[derive(Debug)]
struct Shot {
    answer: ShotTo,
    name: ShotName,
    /// What it shows of the desktop.
    area: Rect<i32, GlobalLogical>,
    /// Its pixels per logical pixel.
    scale: f64,
    /// Its picture's size.
    size: PictureSize,
    /// The bytes it holds of the shots' in flight, until its picture is written.
    held: Held,
    cursor: bool,
    /// The window a pick's click took, whose going or hiding fails the shot until it is
    /// read back.
    window: Option<WindowId>,
    /// The outputs under its area: their connectors' names and their scales.
    outputs: Vec<(String, f64)>,
    parts: Vec<Part>,
    /// Told as each output draws its part.
    witness: Option<Witness>,
}

/// What one output draws of a shot.
#[derive(Debug)]
struct Part {
    output: OutputId,
    /// The output as it was asked.
    frame: OutputFrame,
    /// The part of its framebuffer the picture shows, encoded and read back alone.
    region: Rect<i32, Framebuffer>,
    image: CaptureImageKey,
    pixels: HostPixels,
    stage: Stage,
}

#[derive(Debug)]
enum Stage {
    /// Waits to ride the output's next frame.
    Waiting,
    /// Rides it: the renderer answers.
    Riding(CaptureReceipt),
    /// Drawn: completes once the GPU did and the pixels are read back.
    Drawn(Box<dyn CaptureDelivery>),
    /// Read back.
    Done,
}

/// What became of a shot this loop iteration.
enum Progress {
    Waits { again: bool },
    Ready,
    Failed(String),
}

/// What a shot shows: `area`, as the outputs of `desk` show it.
#[derive(Copy, Clone, Debug)]
struct Framed {
    area: Rect<i32, GlobalLogical>,
    desk: Desk,
}

impl State {
    /// Takes the shot `request` asks for, answered through `answer` once written (or at
    /// once if it cannot be taken).
    pub(crate) fn take_screenshot(&mut self, request: ShotRequest, answer: Answer<ShotResult>) {
        let framed = match self.framed(request.kind) {
            Ok(framed) => framed,
            Err(e) => {
                tracing::info!(%e, kind = ?request.kind, "a screenshot cannot be taken");
                answer.send(Err(e));
                return;
            }
        };
        tracing::info!(kind = ?request.kind, area = ?framed.area, "taking a screenshot");
        if let Err((e, answer)) = self.start_shot(
            framed,
            request.include_cursor,
            request.name,
            None,
            ShotTo::Caller(answer),
        ) {
            answer.send(Err(e));
        }
    }

    /// Starts the shot of what is `framed` into a new file of `name`, with the cursor if
    /// `cursor`, for `answer`: each output that shows it draws its part at the largest scale
    /// of them that the picture's limits allow ([`PictureSize::fit`]). The going of
    /// `window` (the one a pick's click took) before it is read back fails it. Without an
    /// output under it, or past the limits, the error and the answer back.
    fn start_shot(
        &mut self,
        framed: Framed,
        cursor: bool,
        name: ShotName,
        window: Option<WindowId>,
        answer: ShotTo,
    ) -> Result<(), (ShotError, ShotTo)> {
        let area = framed.area;
        let scales = self.scales_of(framed);
        if scales.is_empty() {
            return Err((ShotError("no output shows that area".into()), answer));
        }
        let (scale, size) = match PictureSize::fit(area, scales) {
            Ok(fit) => fit,
            Err(e) => return Err((ShotError(e.to_string()), answer)),
        };
        let parts: Vec<Part> = self
            .outputs_showing(framed)
            .map(|(output, entry)| Part {
                output,
                frame: entry.frame,
                region: region_shown(&entry.frame, area, scale, size),
                image: CaptureImageKey::new(),
                pixels: HostPixels::new(),
                stage: Stage::Waiting,
            })
            .collect();
        let readback = parts
            .iter()
            .map(|p| readback_bytes(p.region.width(), p.region.height()))
            .fold(size.bytes(), u64::saturating_add);
        let held = match self.screenshots.in_flight.reserve(readback) {
            Ok(held) => held,
            Err(e) => return Err((ShotError(e.to_string()), answer)),
        };
        let outputs = parts
            .iter()
            .filter_map(|p| self.outputs.get(p.output))
            .map(|entry| {
                (
                    entry.identity.connector.clone(),
                    entry.frame.scale().as_f64(),
                )
            })
            .collect();
        self.screenshots.pending.push(Shot {
            answer,
            name,
            area,
            scale,
            size,
            held,
            cursor,
            window,
            outputs,
            parts,
            witness: None,
        });
        self.redraw_moved();
        Ok(())
    }

    /// The outputs that show a part of what is `framed`.
    fn outputs_showing(&self, framed: Framed) -> impl Iterator<Item = (OutputId, &OutputEntry)> {
        let Framed { area, desk } = framed;
        (self.outputs.on_desk(desk))
            .filter(move |(_, entry)| entry.frame.logical_rect().intersects(&area))
    }

    /// The scales a shot of what is `framed` may be taken at: those of the outputs showing it.
    fn scales_of(&self, framed: Framed) -> Vec<f64> {
        self.outputs_showing(framed)
            .map(|(_, entry)| entry.frame.scale().as_f64())
            .collect()
    }

    /// What a shot of `kind` shows, within the bounding box of the outputs it is of: the
    /// screen's are the monitors, a window's those of its desk, and an area's the monitors if
    /// it reaches one, else the virtual output it reaches.
    fn framed(&self, kind: ShotKind) -> Result<Framed, ShotError> {
        let desk = match kind {
            ShotKind::Screen => Desk::Monitors,
            ShotKind::Window { .. } => {
                (self.windows.focus()).map_or(Desk::Monitors, |focus| self.windows.desk(focus))
            }
            ShotKind::Area(area) => framed_area(area).map_or(Desk::Monitors, |area| {
                let reaches =
                    |(_, entry): &(_, &OutputEntry)| entry.frame.logical_rect().intersects(&area);
                let virtual_one = || self.outputs.iter().find(reaches).map(|(id, _)| id);
                match self.outputs.monitors().find(reaches) {
                    Some(_) => Desk::Monitors,
                    None => virtual_one().map_or(Desk::Monitors, |id| self.outputs.desk_of(id)),
                }
            }),
        };
        let bounds = (self.outputs.on_desk(desk))
            .map(|(_, entry)| entry.frame.logical_rect())
            .reduce(|a, b| bounding(&a, &b))
            .ok_or_else(|| ShotError("there is no output".into()))?;
        let wanted = match kind {
            ShotKind::Screen => bounds,
            ShotKind::Area(area) => framed_area(area)
                .ok_or_else(|| ShotError("the area is past the desktop's coordinates".into()))?,
            ShotKind::Window { .. } if self.session_locked() => {
                return Err(ShotError("the session is locked".into()));
            }
            ShotKind::Window { include_frame } => self.focused_window_rect(include_frame)?,
        };
        let area = (wanted.intersection(&bounds))
            .ok_or_else(|| ShotError("no output shows that area".into()))?;
        Ok(Framed { area, desk })
    }

    /// The focused window's frame (`include_frame`) or geometry, its edges rounded out.
    fn focused_window_rect(
        &self,
        include_frame: bool,
    ) -> Result<Rect<i32, GlobalLogical>, ShotError> {
        let id = self
            .windows
            .focus()
            .ok_or_else(|| ShotError("no window has the focus".into()))?;
        self.window_shot_rect(id, include_frame)
            .ok_or_else(|| ShotError("the focused window is not shown".into()))
    }

    /// Window `id`'s frame (`include_frame`) or geometry where it is shown, its edges
    /// rounded out; none if it is not shown or has no area.
    fn window_shot_rect(
        &self,
        id: WindowId,
        include_frame: bool,
    ) -> Option<Rect<i32, GlobalLogical>> {
        let at = self.windows.shown_at(id)?;
        let window = self.windows.get(id)?.window();
        let (origin, size) = if include_frame {
            (at, self.frame_size(window))
        } else {
            (self.geometry_corner(window, at), geometry_size(window))
        };
        Rect::from_edges(
            origin.x().floor() as i32,
            origin.y().floor() as i32,
            (origin.x() + size.w()).ceil() as i32,
            (origin.y() + size.h()).ceil() as i32,
        )
        .ok()
    }

    /// Whether a part of a shot, or the color pick's readback, waits for output `id`'s next
    /// frame.
    pub(super) fn screenshots_wait_on(&self, id: OutputId) -> bool {
        self.screenshots.pending.iter().any(|shot| {
            shot.parts
                .iter()
                .any(|p| p.output == id && matches!(p.stage, Stage::Waiting))
        }) || self.color_pick_waits_on(id)
    }

    /// The captures of output `id`'s next frame for the shots: each part of it that waits,
    /// forced, into the compositor's memory, encoded with `tone` (the output's captures'),
    /// and the color pick's readback of it (`color`). A part asked of the output as it no
    /// longer is rides nothing (its bytes are the old frame's: CP-M6-4 I1-2); the loop's
    /// look fails its shot.
    pub(super) fn screenshot_plan(
        &mut self,
        id: OutputId,
        tone: CaptureTone,
    ) -> Vec<CaptureEncode> {
        let now = self.output_frame(id);
        let mut plan = Vec::new();
        let mut witnesses = Vec::new();
        let windows = &self.windows;
        // A shot of a window hidden since its click rides no frame (the loop's look fails it).
        for shot in self
            .screenshots
            .pending
            .iter_mut()
            .filter(|shot| shot.window.is_none_or(|w| windows.is_shown(w)))
            .filter(|shot| !shot.answer.is_abandoned())
        {
            for part in shot.parts.iter_mut().filter(|p| {
                p.output == id && matches!(p.stage, Stage::Waiting) && Some(p.frame) == now
            }) {
                let (ticket, receipt) = capture_ticket();
                part.stage = Stage::Riding(receipt);
                plan.push(CaptureEncode {
                    dest: CaptureDest::Host {
                        image: part.image.clone(),
                        pixels: part.pixels.clone(),
                        format: HostFormat::Opaque,
                        crop: Some(part.region),
                    },
                    damage: Vec::new(),
                    cursor: shot.cursor,
                    since: None,
                    news_since: None,
                    force: true,
                    tone,
                    ticket,
                });
                witnesses.extend(shot.witness.clone());
            }
        }
        for witness in witnesses {
            witness.saw(self, Drawn::Output(id));
        }
        plan.extend(self.color_pick_plan(id, tone));
        plan
    }

    /// Follows the shots (once per loop iteration): takes the renderer's answers, completes
    /// the drawn parts, writes each shot whose outputs are all read back, and ends those
    /// that failed or that nobody waits for any more. A part that must ride again asks the
    /// outputs to draw.
    pub(super) fn follow_screenshots(&mut self) {
        self.follow_pick();
        self.follow_color_pick();
        self.follow_window_shots();
        let mut again = false;
        let pending = std::mem::take(&mut self.screenshots.pending);
        for mut shot in pending {
            if shot.answer.is_abandoned() {
                tracing::info!("a screenshot nobody waits for any more is dropped");
                continue;
            }
            match self.progress(&mut shot) {
                Progress::Waits { again: more } => {
                    again |= more;
                    self.screenshots.pending.push(shot);
                }
                Progress::Ready => self.write_screenshot(shot),
                Progress::Failed(why) => {
                    tracing::warn!(why, "a screenshot failed");
                    shot.answer.send(Err(ShotError(why)));
                }
            }
        }
        if again {
            self.redraw_moved();
        }
    }

    /// A batch of the window manager's applied, or the part of one that waited for sizes
    /// (`app::arrange`): each shot whose window is hidden before it is read back fails now, as
    /// the loop's look would ([`Self::progress`]), though a later batch of the same turn of
    /// the loop shows it again (CP-M6-R B3-1: its picture would ride a frame as if it was
    /// never hidden). What a batch does on its way is not looked at.
    pub(super) fn fail_hidden_window_shots(&mut self) {
        if !self
            .screenshots
            .pending
            .iter()
            .any(|shot| self.lost_its_window(shot))
        {
            return;
        }
        let pending = std::mem::take(&mut self.screenshots.pending);
        for shot in pending {
            if self.lost_its_window(&shot) {
                tracing::warn!(why = HIDDEN, "a screenshot failed");
                shot.answer.send(Err(ShotError(HIDDEN.into())));
            } else {
                self.screenshots.pending.push(shot);
            }
        }
    }

    /// Whether the window a click took for `shot` is no longer shown (unmapped, minimized, in
    /// a group its output does not show, hidden by the policy) before every part of it is
    /// read back: it fails, as its going does (m6-plan 4.6; J-5088 (4)).
    fn lost_its_window(&self, shot: &Shot) -> bool {
        let read = shot.parts.iter().all(|p| matches!(p.stage, Stage::Done));
        !read && shot.window.is_some_and(|w| !self.windows.is_shown(w))
    }

    /// Takes each part of `shot` a step further; a shot that lost its window fails
    /// ([`Self::lost_its_window`]).
    fn progress(&self, shot: &mut Shot) -> Progress {
        if self.lost_its_window(shot) {
            return Progress::Failed(HIDDEN.into());
        }
        let mut again = false;
        for part in &mut shot.parts {
            // A part read back holds its output's pixels as it was asked (CP-M6-4 I1-2): what
            // its output does after does not change its picture.
            if matches!(part.stage, Stage::Done) {
                continue;
            }
            if self.outputs.get(part.output).is_none() {
                return Progress::Failed("an output went while it was drawn".into());
            }
            if self.output_frame(part.output) != Some(part.frame) {
                return Progress::Failed("an output changed while it was drawn".into());
            }
            if let Stage::Riding(receipt) = &mut part.stage {
                part.stage = match receipt.take() {
                    Receipt::Waiting => continue,
                    Receipt::Answered(CaptureOutcome::Drawn(drawn)) => Stage::Drawn(drawn.delivery),
                    Receipt::Answered(CaptureOutcome::Refused) => {
                        return Progress::Failed("the renderer cannot draw it".into());
                    }
                    Receipt::Answered(CaptureOutcome::Unchanged) | Receipt::Dropped => {
                        again = true;
                        Stage::Waiting
                    }
                };
            }
            if let Stage::Drawn(delivery) = &mut part.stage {
                match delivery.poll() {
                    Poll::Pending => {}
                    Poll::Ready(Ok(())) => part.stage = Stage::Done,
                    Poll::Ready(Err(e)) => return Progress::Failed(e.to_string()),
                }
            }
        }
        if shot.parts.iter().all(|p| matches!(p.stage, Stage::Done)) {
            Progress::Ready
        } else {
            Progress::Waits { again }
        }
    }

    /// Composes and writes `shot`, whose parts are read back, on a thread of its own, which
    /// answers its caller.
    fn write_screenshot(&self, shot: Shot) {
        let Shot {
            answer,
            name,
            area,
            scale,
            size,
            held,
            outputs,
            parts,
            ..
        } = shot;
        let mut pictures = Vec::with_capacity(parts.len());
        for part in parts {
            let Some(image) = part.pixels.take() else {
                answer.send(Err(ShotError(
                    "an output's pixels were not read back".into(),
                )));
                return;
            };
            pictures.push(OutputPicture {
                frame: part.frame,
                region: part.region,
                image,
            });
        }
        let dir = self.screenshots.dir.clone();
        let wake = self.screenshots.wake.clone();
        #[cfg(test)]
        let gate = self.screenshots.writer_gate.clone();
        let written = std::thread::Builder::new()
            .name("koke-screenshot".into())
            .spawn(move || {
                if let ShotTo::Memory(reply) = answer {
                    let picture = compose(area, scale, size, pictures);
                    let outcome = memory::encoded(&picture);
                    drop((picture, held));
                    #[cfg(test)]
                    if let Some(gate) = gate {
                        gate.pass();
                    }
                    reply.settle(outcome);
                    wake.wake();
                    return;
                }
                let result = shots_dir(dir).and_then(|dir| {
                    let picture = compose(area, scale, size, pictures);
                    let facts = PictureFacts {
                        width: picture.width,
                        height: picture.height,
                        scale,
                        logical: (area.width(), area.height()),
                        outputs,
                    };
                    save::write_new(&dir, &name, &picture).map(|path| (path, facts))
                });
                drop(held);
                #[cfg(test)]
                if let Some(gate) = gate {
                    gate.pass();
                }
                match result {
                    Ok((path, facts)) => {
                        tracing::info!(path = %path.display(), "a screenshot is written");
                        answer.written(path, facts);
                    }
                    Err(e) => {
                        tracing::warn!(%e, "a screenshot cannot be written");
                        answer.send(Err(ShotError(e.to_string())));
                    }
                }
                wake.wake();
            });
        if let Err(e) = written {
            tracing::warn!(%e, "no thread to write a screenshot");
        }
    }

    /// Window `id` unmapped or went (CP-M6-4 I1-3; m6-plan 4.6: the target's window going):
    /// the picture of a pick whose click took it fails if it is not read back yet (its area
    /// would show what lay under it); one whose writer has it goes on. So do its window shots.
    pub(crate) fn screenshot_window_gone(&mut self, id: WindowId) {
        self.window_shots_window_gone(id);
        let (gone, kept): (Vec<Shot>, Vec<Shot>) = std::mem::take(&mut self.screenshots.pending)
            .into_iter()
            .partition(|shot| shot.window == Some(id));
        self.screenshots.pending = kept;
        for shot in gone {
            tracing::info!("the window a pick's picture is of went before it was read back");
            shot.answer.send(Err(ShotError(
                "the window went before its picture was drawn".into(),
            )));
        }
    }

    /// The session begins to lock: every shot not read back whole fails (its picture would be
    /// the desktop's, or part of it the lock's), as the window shots do; one read back is
    /// written. A shot asked for from now on shows the lock.
    pub(super) fn screenshots_locked(&mut self) {
        self.window_shots_locked();
        for shot in std::mem::take(&mut self.screenshots.pending) {
            if shot.answer.is_abandoned() {
                continue;
            }
            let why = "the session locked before the screen was drawn";
            tracing::warn!(why, "a screenshot failed");
            shot.answer.send(Err(ShotError(why.into())));
        }
    }

    /// The device was lost (ADR-010 decision 14): a pick ends ([`Abort::Rebuilt`]: the
    /// picture it makes is dropped, and the color pick's readback drawn on the lost device is
    /// let go), and the shots' parts drawn on it ride again on the new device; the window shots
    /// drawn on it fail. Called before the lost device is dropped: nothing drawn on it is held
    /// after.
    pub(super) fn screenshots_device_lost(&mut self) {
        self.end_pick(Abort::Rebuilt);
        self.color_pick_ended();
        self.window_shots_device_lost();
        for part in self
            .screenshots
            .pending
            .iter_mut()
            .flat_map(|shot| shot.parts.iter_mut())
        {
            if !matches!(part.stage, Stage::Waiting) {
                part.stage = Stage::Waiting;
                part.pixels.take();
            }
        }
    }

    /// Writes the shots into `dir` instead of the pictures directory of the environment.
    #[cfg(test)]
    pub(crate) fn set_screenshot_dir(&mut self, dir: PathBuf) {
        self.screenshots.dir = Some(dir);
    }

    /// Has each shot's writer call `wake` once it answered (the loop's ping: a quiet loop
    /// takes the answer at once).
    pub(crate) fn set_screenshot_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.screenshots.wake = WriterWake(Some(wake));
    }

    /// Stops the writers of the shots started from now on once their pictures are written,
    /// before they answer, until the gate returned opens (CP-M6-4 H1-3: the race of a writer
    /// and what ends its pick, in either order).
    #[cfg(test)]
    pub(crate) fn hold_screenshot_writers(&mut self) -> WriterGate {
        let gate = WriterGate::default();
        self.screenshots.writer_gate = Some(gate.clone());
        gate
    }
}

/// `area` on the desktop, if its coordinates are there.
fn framed_area(area: ShotArea) -> Option<Rect<i32, GlobalLogical>> {
    let size = Size::new(
        i32::try_from(area.width).unwrap_or(i32::MAX),
        i32::try_from(area.height).unwrap_or(i32::MAX),
    );
    Rect::new(Point::new(area.x, area.y), size.ok()?).ok()
}

/// Where the writers of shots stop before they answer, until it opens (tests).
#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub(crate) struct WriterGate(std::sync::Arc<(std::sync::Mutex<(usize, bool)>, std::sync::Condvar)>);

#[cfg(test)]
impl WriterGate {
    /// A writer arrives: it waits until the gate opens.
    fn pass(&self) {
        let (lock, changed) = &*self.0;
        let mut at = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        at.0 += 1;
        changed.notify_all();
        while !at.1 {
            at = changed
                .wait(at)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Whether `writers` arrived within `within`.
    pub(crate) fn arrived(&self, writers: usize, within: std::time::Duration) -> bool {
        let (lock, changed) = &*self.0;
        let at = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (at, _) = changed
            .wait_timeout_while(at, within, |at| at.0 < writers)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        at.0 >= writers
    }

    /// Lets every writer, waiting or to come, go on.
    pub(crate) fn open(&self) {
        let (lock, changed) = &*self.0;
        lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .1 = true;
        changed.notify_all();
    }
}

/// Where shots are written: `dir` if given, else the pictures directory of kokeWM's
/// environment. A test build writes only where it was told.
fn shots_dir(dir: Option<PathBuf>) -> Result<PathBuf, save::SaveError> {
    match dir {
        Some(dir) => Ok(dir),
        #[cfg(not(test))]
        None => save::shots_dir(|name| std::env::var_os(name)),
        #[cfg(test)]
        None => Err(save::SaveError::NoDirectory),
    }
}

/// The smallest rectangle around `a` and `b`.
fn bounding(
    a: &Rect<i32, GlobalLogical>,
    b: &Rect<i32, GlobalLogical>,
) -> Rect<i32, GlobalLogical> {
    Rect::from_edges(
        a.left().min(b.left()),
        a.top().min(b.top()),
        a.right().max(b.right()),
        a.bottom().max(b.bottom()),
    )
    .unwrap_or(*a)
}
