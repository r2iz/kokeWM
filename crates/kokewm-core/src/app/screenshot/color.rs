// SPDX-License-Identifier: GPL-3.0-or-later
//! The color pick (`PickColor`; m6-plan X4, 3 の 40, 4.6, 4.9): the color of the pixel the
//! user clicks, read back through the capture engine (M3's C2: a forced capture of the
//! output's scene into the compositor's memory, encoded as the output's captures are, so that
//! an HDR output's value is its captures' SDR copy), and shown magnified next to the pointer
//! while the user picks.
//!
//! - While the color pick is active, the output under the pointer is read back each time the
//!   pointer moved (one readback at a time, of the whole output, as a screenshot's part): the
//!   magnifier ([`magnifier`]) shows the 9×9 pixels around the pointer ([`grid`]) of the
//!   latest one. Nothing dims the outputs: what the user sees is what is picked.
//! - A left click on the cover chooses the pixel under the pointer: the output is read back
//!   once more (the magnifier is gone from the click on, so that the frames it rides show
//!   the desktop alone, wherever the pointer went meanwhile and however small the output), and
//!   the pixel's SDR codes over 255 are the answer ([`ScreenshotOp::pick`]). The pick is done
//!   at the loop's next look at it (`super::pick`), which gives the input back.
//! - A readback the renderer drops (a frame that failed), or one whose output changed (its
//!   position, scale, transform or mode) before it was read back (CP-M6-4 I1-1: its pixels
//!   would be read through the output as it was), rides again on the output as it is, unless
//!   that output no longer shows the point it reads: the magnifier's is then asked again at
//!   the pointer, the chosen pixel's fails the pick. One the renderer refuses or that cannot
//!   be completed fails the pick ([`ScreenshotOp::fail`]: `PickColor`'s error), as does the
//!   chosen pixel's past the bytes the shots under way may hold: each readback holds its
//!   output's of them (`super::limits`, CP-M6-4 I1-2; the magnifier's is then not read).
//!   The lock, the VT, the device's rebuild, an output's going and the caller's going end it
//!   as they end every pick (`super::pick`; an output's going only if it was the last one):
//!   the readback under way is the pick's and is let go with it at once, so that a rebuild
//!   drops the lost device. An output that goes while another is left ends nothing: the
//!   magnifier's readback of it is asked again at the pointer, the chosen pixel's fails the
//!   pick, as when its output moved off it.
//! - The color answered is logged once it is the answer (INFO `a color is picked`: the
//!   pick's id, the output read back, whether that output showed HDR when its pixels rode a
//!   frame, the color; m6-s11 2.1's s11-screenshot).
//!
//! | Module | One sentence |
//! |---|---|
//! | [`grid`] | the 9×9 pixels read around the pixel under a point, and the color answered of them |
//! | [`magnifier`] | where the magnifier shows next to the pointer and what its pieces are |

mod grid;
mod magnifier;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::task::Poll;

use koke_color::Tf;
use koke_dbus::mutter::{PickId, PickKind, Picked};
use koke_geom::{GlobalLogical, OutputFrame, Point};

use self::grid::Grid;
use super::limits::{Held, readback_bytes};
use super::op::{Phase, ScreenshotOp};
use crate::app::State;
use crate::elements::scene::ScanoutShape;
use crate::input::OutputId;
use crate::output::capture::{
    CaptureDelivery, CaptureDest, CaptureEncode, CaptureImageKey, CaptureOutcome, CaptureReceipt,
    CaptureTone, HostFormat, HostPixels, Receipt, capture_ticket,
};

/// What the color pick under way read and reads.
#[derive(Debug, Default)]
pub(crate) struct ColorPick {
    /// The pick it is of; what it holds is forgotten once that pick is not the active color
    /// pick any more.
    id: Option<PickId>,
    /// What the magnifier shows: the latest grid read around the pointer.
    look: Option<Look>,
    /// The readback under way.
    reading: Option<Reading>,
    /// Where the pointer was when the outputs were last asked to draw the magnifier.
    drawn_at: Option<Point<f64, GlobalLogical>>,
    /// Where the pointer was when the magnifier's grid was last asked to be read.
    read_at: Option<Point<f64, GlobalLogical>>,
    /// The key of the image every readback of the pick is encoded into (J-4726): one image
    /// for the pick, not one each time the pointer moves; it goes with the pick.
    image: CaptureImageKey,
}

/// The grid read around the pointer on `output`.
#[derive(Debug)]
struct Look {
    output: OutputId,
    grid: Grid,
}

/// A readback of one output, for the magnifier or for the answer.
#[derive(Debug)]
struct Reading {
    answers: bool,
    output: OutputId,
    /// The output as it was asked.
    frame: OutputFrame,
    /// The point whose pixel is read.
    at: Point<f64, GlobalLogical>,
    image: CaptureImageKey,
    pixels: HostPixels,
    stage: Stage,
    /// Whether its output showed HDR when it rode a frame of it.
    hdr: bool,
    /// Its bytes of those the shots under way hold.
    _held: Held,
}

#[derive(Debug)]
enum Stage {
    /// Waits to ride the output's next frame.
    Waiting,
    /// Rides it: the renderer answers.
    Riding(CaptureReceipt),
    /// Drawn: completes once the GPU did and the pixels are read back.
    Drawn(Box<dyn CaptureDelivery>),
}

/// What became of a readback this loop iteration.
enum Progress {
    Waits,
    /// To ride again (a frame that dropped it, or an output that changed meanwhile).
    Again,
    Read(Box<Grid>),
    /// Its output went.
    Gone,
    Failed(String),
}

impl State {
    /// The active color pick, if the pick under way is one.
    fn color_op(&mut self) -> Option<&mut ScreenshotOp> {
        self.screenshots
            .pick
            .as_mut()
            .filter(|op| op.kind() == PickKind::Color && op.phase() == Phase::Active)
    }

    /// The id of the active color pick, if the pick under way is one.
    fn color_pick_id(&self) -> Option<PickId> {
        self.screenshots
            .pick
            .as_ref()
            .filter(|op| op.kind() == PickKind::Color && op.phase() == Phase::Active)
            .map(ScreenshotOp::id)
    }

    /// The pick ended: what the color pick read and reads is let go at once (a readback
    /// drawn holds the device it was drawn on, which a rebuild must be able to drop).
    pub(super) fn color_pick_ended(&mut self) {
        self.screenshots.color = ColorPick::default();
    }

    /// What is held is of the active color pick (else it is forgotten): whether there is one.
    fn color_pick_live(&mut self) -> bool {
        let id = self.color_pick_id();
        if self.screenshots.color.id != id {
            self.screenshots.color = ColorPick {
                id,
                ..ColorPick::default()
            };
        }
        id.is_some()
    }

    /// The left button went down on the cover of the active color pick: the pixel under the
    /// pointer is chosen, read back for the answer (instead of a readback for the magnifier
    /// under way). A second click while it is read is nothing.
    pub(super) fn color_chosen(&mut self) {
        if !self.color_pick_live()
            || self
                .screenshots
                .color
                .reading
                .as_ref()
                .is_some_and(|r| r.answers)
        {
            return;
        }
        let at = self.pointer_location();
        tracing::info!(?at, "a color is chosen");
        self.read_color_at(at, true);
    }

    /// The magnifier on output `id` while the color pick is active, as shapes of its
    /// scanout alone: the latest grid read, next to the pointer when it is on that output;
    /// none once a pixel is chosen (the pointer may have moved on to where the magnifier
    /// would cover the pixel read).
    pub(super) fn color_pick_shapes(&self, id: OutputId) -> Vec<ScanoutShape> {
        let color = &self.screenshots.color;
        if color.reading.as_ref().is_some_and(|r| r.answers) {
            return Vec::new();
        }
        let (Some(look), Some(frame)) = (&color.look, self.output_frame(id)) else {
            return Vec::new();
        };
        let pointer = self.pointer_location();
        let output = frame.logical_rect().to_f64();
        if color.id.is_none()
            || color.id != self.color_pick_id()
            || look.output != id
            || !output.contains_point(pointer)
        {
            return Vec::new();
        }
        magnifier::shapes(&look.grid, pointer, output)
    }

    /// Whether the color pick's readback rides a frame or was drawn (its GPU work not yet
    /// read back): after a frame drew it, it holds the device it was drawn on.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn color_readback_drawn(&self) -> bool {
        self.screenshots
            .color
            .reading
            .as_ref()
            .is_some_and(|r| !matches!(r.stage, Stage::Waiting))
    }

    /// Whether the color pick's readback waits for output `id`'s next frame.
    pub(super) fn color_pick_waits_on(&self, id: OutputId) -> bool {
        let color = &self.screenshots.color;
        color.id.is_some()
            && color.id == self.color_pick_id()
            && color
                .reading
                .as_ref()
                .is_some_and(|r| r.output == id && matches!(r.stage, Stage::Waiting))
    }

    /// The capture output `id`'s next frame carries for the color pick: its readback if it
    /// waits for that output, forced, into the compositor's memory, without the cursor,
    /// encoded with `tone` (the output's captures'). One asked of the output as it no longer
    /// is rides nothing (it holds the old frame's bytes: CP-M6-4 I1-1, I1-2); the loop's look
    /// asks it again of the output as it is.
    pub(super) fn color_pick_plan(
        &mut self,
        id: OutputId,
        tone: CaptureTone,
    ) -> Vec<CaptureEncode> {
        if !self.color_pick_waits_on(id) {
            return Vec::new();
        }
        let hdr = self.output_shows_hdr(id);
        let now = self.output_frame(id);
        let Some(reading) = self
            .screenshots
            .color
            .reading
            .as_mut()
            .filter(|r| Some(r.frame) == now)
        else {
            return Vec::new();
        };
        let (ticket, receipt) = capture_ticket();
        reading.stage = Stage::Riding(receipt);
        reading.hdr = hdr;
        vec![CaptureEncode {
            dest: CaptureDest::Host {
                image: reading.image.clone(),
                pixels: reading.pixels.clone(),
                format: HostFormat::Opaque,
            },
            damage: Vec::new(),
            cursor: false,
            since: None,
            news_since: None,
            force: true,
            tone,
            ticket,
        }]
    }

    /// Follows the color pick (once per loop iteration, after the pick): the magnifier is
    /// drawn again once the pointer moved; the readback is taken a step further, the chosen
    /// color answered once read (the pick is then done), the magnifier's grid kept; the
    /// output under the pointer is read again once it moved since the last one was asked.
    pub(super) fn follow_color_pick(&mut self) {
        if !self.color_pick_live() {
            return;
        }
        let pointer = self.pointer_location();
        if self.screenshots.color.drawn_at != Some(pointer) {
            self.screenshots.color.drawn_at = Some(pointer);
            self.redraw_moved();
        }
        if let Some(mut reading) = self.screenshots.color.reading.take() {
            match self.read_progress(&mut reading) {
                Progress::Waits => {
                    self.screenshots.color.reading = Some(reading);
                    return;
                }
                Progress::Again => {
                    // An output moved or rescaled off the point would read nothing for ever.
                    let frame = self
                        .output_frame(reading.output)
                        .filter(|f| f.logical_rect().to_f64().contains_point(reading.at));
                    match frame {
                        // Another mode is another readback's bytes.
                        Some(frame) if frame.mode_size() != reading.frame.mode_size() => {
                            let (at, answers) = (reading.at, reading.answers);
                            drop(reading);
                            self.read_color_at(at, answers);
                            return;
                        }
                        Some(frame) => {
                            reading.stage = Stage::Waiting;
                            reading.frame = frame;
                            self.screenshots.color.reading = Some(reading);
                            self.redraw_moved();
                            return;
                        }
                        None if reading.answers => {
                            tracing::warn!("the chosen pixel's output moved off it");
                            if let Some(op) = self.color_op() {
                                op.fail("the color cannot be read back: its output moved");
                            }
                            self.follow_pick();
                            return;
                        }
                        None => self.screenshots.color.read_at = None,
                    }
                }
                Progress::Read(grid) if reading.answers => {
                    let color = grid.color();
                    let id = self.color_pick_id();
                    let picked = self
                        .color_op()
                        .is_some_and(|op| op.pick(Picked::Color(color)));
                    if let (true, Some(id)) = (picked, id) {
                        let output = self
                            .outputs
                            .get(reading.output)
                            .map_or("", |entry| entry.identity.connector.as_str());
                        tracing::info!(
                            id = id.get(),
                            output = %output,
                            hdr = reading.hdr,
                            ?color,
                            at = ?reading.at,
                            "a color is picked"
                        );
                    }
                    self.follow_pick();
                    return;
                }
                Progress::Read(grid) => {
                    self.screenshots.color.look = Some(Look {
                        output: reading.output,
                        grid: *grid,
                    });
                    self.redraw_moved();
                }
                Progress::Gone if reading.answers => {
                    tracing::warn!("the chosen pixel's output went");
                    if let Some(op) = self.color_op() {
                        op.fail("the color cannot be read back: its output went");
                    }
                    self.follow_pick();
                    return;
                }
                // Another output is left (else the pick ended: `super::pick`).
                Progress::Gone => self.screenshots.color.read_at = None,
                Progress::Failed(why) => {
                    tracing::warn!(why, "a color cannot be read back");
                    if let Some(op) = self.color_op() {
                        op.fail(&format!("the color cannot be read back: {why}"));
                    }
                    self.follow_pick();
                    return;
                }
            }
        }
        if self.screenshots.color.read_at != Some(pointer) {
            self.screenshots.color.read_at = Some(pointer);
            self.read_color_at(pointer, false);
        }
    }

    /// Reads back the output under `at` for the answer (`answers`) or for the magnifier,
    /// instead of the readback under way. Past the bytes the shots under way may hold, the
    /// answer's fails the pick and the magnifier's is not read (until the pointer moves).
    fn read_color_at(&mut self, at: Point<f64, GlobalLogical>, answers: bool) {
        self.screenshots.color.reading = None;
        let Some((output, frame)) = self
            .outputs
            .iter()
            .find(|(_, entry)| entry.frame.logical_rect().to_f64().contains_point(at))
            .map(|(id, entry)| (id, entry.frame))
        else {
            return;
        };
        let mode = frame.mode_size();
        let held = match self
            .screenshots
            .in_flight
            .reserve(readback_bytes(mode.w(), mode.h()))
        {
            Ok(held) => held,
            Err(e) if answers => {
                tracing::warn!(%e, "the chosen pixel cannot be read back");
                if let Some(op) = self.color_op() {
                    op.fail(&format!("the color cannot be read back: {e}"));
                }
                self.follow_pick();
                return;
            }
            Err(e) => {
                tracing::debug!(%e, "the magnifier's pixels are not read back");
                return;
            }
        };
        self.screenshots.color.reading = Some(Reading {
            answers,
            output,
            frame,
            at,
            image: self.screenshots.color.image.clone(),
            pixels: HostPixels::new(),
            stage: Stage::Waiting,
            hdr: false,
            _held: held,
        });
        self.redraw_moved();
    }

    /// Whether output `id` shows HDR now: its screen's description is PQ's (m5b-plan Q4).
    fn output_shows_hdr(&self, id: OutputId) -> bool {
        self.output_color_description(id)
            .is_some_and(|description| description.tf() == Tf::St2084Pq)
    }

    /// Takes `reading` a step further: once its output changed, it rides again (when it
    /// waits, or once what rode is read back).
    fn read_progress(&self, reading: &mut Reading) -> Progress {
        if self.outputs.get(reading.output).is_none() {
            return Progress::Gone;
        }
        let changed = self.output_frame(reading.output) != Some(reading.frame);
        if changed && matches!(reading.stage, Stage::Waiting) {
            return Progress::Again;
        }
        if let Stage::Riding(receipt) = &mut reading.stage {
            reading.stage = match receipt.take() {
                Receipt::Waiting => return Progress::Waits,
                Receipt::Answered(CaptureOutcome::Drawn(drawn)) => Stage::Drawn(drawn.delivery),
                Receipt::Answered(CaptureOutcome::Refused) => {
                    return Progress::Failed("the renderer cannot draw it".into());
                }
                Receipt::Answered(CaptureOutcome::Unchanged) | Receipt::Dropped => {
                    return Progress::Again;
                }
            };
        }
        let Stage::Drawn(delivery) = &mut reading.stage else {
            return Progress::Waits;
        };
        match delivery.poll() {
            Poll::Pending => Progress::Waits,
            Poll::Ready(Err(e)) => Progress::Failed(e.to_string()),
            Poll::Ready(Ok(())) if changed => {
                reading.pixels.take();
                Progress::Again
            }
            Poll::Ready(Ok(())) => {
                let Some(image) = reading.pixels.take() else {
                    return Progress::Failed("its pixels were not read back".into());
                };
                Grid::read(&image, &reading.frame, reading.at)
                    .map_or(Progress::Again, |grid| Progress::Read(Box::new(grid)))
            }
        }
    }
}
