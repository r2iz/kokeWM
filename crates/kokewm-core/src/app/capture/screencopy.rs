// SPDX-License-Identifier: GPL-3.0-or-later
//! One-shot output copies for wlr-screencopy v1–v3. The manager owns only damage
//! history. Frames reserve a session slot at offer and start capturing on copy.
//!
//! A copy into an shm buffer is encoded into an image of the compositor's (`images`) and read
//! back. A copy of a whole output into a dmabuf is encoded right into it, once the buffer's
//! pending readers and writers are done (`super::dest_wait`, as an image-copy frame's).

mod history;
mod images;
mod region;
#[cfg(test)]
mod tests;
mod wire;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;

use koke_geom::{Framebuffer, OutputFrame, Rect, Size};
use koke_resource::census::Tracked;
use koke_time::MonoTime;
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::zwlr_screencopy_frame_v1::{
    Flags, ZwlrScreencopyFrameV1 as Frame,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};

use self::history::{History, Sample, View};
use self::images::{Idle, IdleImages};
use self::region::crop;
use super::dest_wait::{DestWaitHandle, DestWaitId};
use crate::app::outputs::Outputs;
use crate::capture::{CursorMode, ScenePoint};
use crate::input::OutputId;
use crate::output::capture::{
    CaptureDest, CaptureDrawn, CaptureEncode, CaptureOutcome, CaptureReceipt, CaptureTone, Receipt,
    capture_ticket,
};

#[derive(Clone, Default)]
struct ManagerData(Arc<Mutex<History>>);

impl ManagerData {
    fn history(&self) -> MutexGuard<'_, History> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) struct Screencopy {
    pending: Vec<Pending>,
    images: IdleImages,
}

struct Pending {
    client: ClientId,
    resource: Frame,
    manager: ManagerData,
    output: OutputId,
    frame: OutputFrame,
    crop: Rect<i32, Framebuffer>,
    /// A dmabuf was offered beside the shm buffer.
    dmabuf: bool,
    cursor: bool,
    copy: Option<CopyRequest>,
    _session: Tracked,
}

struct CopyRequest {
    buffer: WlBuffer,
    /// Where it is encoded: into `buffer`, or into an image read back into it.
    dest: CaptureDest,
    /// What it takes of [`MAX_IN_FLIGHT`].
    bytes: u64,
    /// `buffer`'s pending users, which it waits for before it rides.
    until: Option<DestWaitHandle>,
    damage: bool,
    stage: Stage,
    _tracked: Tracked,
}

const MAX_IN_FLIGHT: u64 = 512 * 1024 * 1024;

/// The full XRGB8888 image for the encode and the region read back from it.
fn copy_bytes(scene: Size<i32, Framebuffer>, crop: Size<i32, Framebuffer>) -> Option<u64> {
    let pixels = |size: Size<i32, Framebuffer>| {
        u64::from(size.w().unsigned_abs()) * u64::from(size.h().unsigned_abs())
    };
    pixels(scene).checked_add(pixels(crop))?.checked_mul(4)
}

enum Stage {
    Waiting,
    Riding(CaptureReceipt, Sample, MonoTime),
    Drawn(CaptureDrawn, Sample, MonoTime),
}

enum Progress {
    Pending,
    Retry,
    Failed,
    Ready(Sample, ScenePoint, MonoTime),
}

impl Screencopy {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        wire::register(display);
        Self {
            pending: Vec::new(),
            images: IdleImages::default(),
        }
    }

    pub(super) fn held(&self) -> usize {
        self.pending.len()
    }

    pub(super) fn clients(&self) -> impl Iterator<Item = &ClientId> {
        self.pending.iter().map(|p| &p.client)
    }

    pub(super) fn running(&self) -> usize {
        self.pending.iter().filter(|p| p.copy.is_some()).count()
    }

    fn available_bytes(&self) -> u64 {
        self.pending
            .iter()
            .filter_map(|p| p.copy.as_ref())
            .try_fold(MAX_IN_FLIGHT, |left, copy| left.checked_sub(copy.bytes))
            .unwrap_or(0)
    }

    pub(super) fn cursor_modes(&self, output: OutputId) -> impl Iterator<Item = CursorMode> {
        self.pending
            .iter()
            .filter(move |p| p.output == output && p.copy.is_some())
            .map(|p| {
                if p.cursor {
                    CursorMode::Embedded
                } else {
                    CursorMode::Hidden
                }
            })
    }

    pub(super) fn waits_on(&self, output: OutputId) -> bool {
        self.pending
            .iter()
            .any(|p| p.output == output && p.copy.as_ref().is_some_and(CopyRequest::waits_to_ride))
    }

    pub(super) fn plan(
        &mut self,
        output: OutputId,
        outputs: &Outputs,
        tone: CaptureTone,
        now: MonoTime,
    ) -> impl Iterator<Item = CaptureEncode> {
        self.pending
            .iter_mut()
            .filter(move |p| p.output == output && p.current(outputs))
            .filter_map(move |p| p.ride(tone, now))
    }

    /// The wait `id` of a copy for its buffer ended: it may ride. True if it was one of these.
    pub(super) fn dest_ready(&mut self, id: DestWaitId) -> bool {
        self.pending
            .iter_mut()
            .filter_map(|p| p.copy.as_mut())
            .find(|copy| copy.waits_for(id))
            .and_then(|copy| copy.until.take())
            .is_some()
    }

    /// The wait `id` of a copy for its buffer cannot be made in the loop: the copy fails.
    /// True if it was one of these.
    pub(super) fn dest_unwaitable(&mut self, id: DestWaitId) -> bool {
        let waits = |p: &Pending| p.copy.as_ref().is_some_and(|copy| copy.waits_for(id));
        let Some(index) = self.pending.iter().position(waits) else {
            return false;
        };
        self.pending.remove(index).resource.failed();
        true
    }

    /// A dropped ticket needs another draw. Unchanged damage requests sleep until
    /// an output frame arrives on its own.
    pub(super) fn follow(&mut self, outputs: &Outputs, now: MonoTime) -> bool {
        let mut again = false;
        let Self { pending, images } = self;
        pending.retain_mut(|p| {
            if !p.resource.is_alive() {
                return false;
            }
            if !p.current(outputs) || p.copy.as_ref().is_some_and(|copy| !copy.buffer.is_alive()) {
                p.resource.failed();
                return false;
            }
            let Some(copy) = &mut p.copy else { return true };
            match copy.stage.progress() {
                Progress::Pending => true,
                Progress::Retry => {
                    again = true;
                    true
                }
                Progress::Failed => {
                    p.resource.failed();
                    false
                }
                Progress::Ready(sample, scene, at) => {
                    p.manager.history().delivered(sample, scene);
                    p.resource.flags(Flags::empty());
                    if copy.damage {
                        p.resource
                            .damage(0, 0, p.crop.width() as u32, p.crop.height() as u32);
                    }
                    let time = at.since_origin();
                    let secs = time.as_secs();
                    p.resource
                        .ready((secs >> 32) as u32, secs as u32, time.subsec_nanos());
                    if let CaptureDest::Shm { image, .. } = &copy.dest {
                        images.keep(Idle {
                            output: p.output,
                            size: p.frame.mode_size(),
                            image: image.clone(),
                            manager: Arc::downgrade(&p.manager.0),
                            since: now,
                        });
                    }
                    false
                }
            }
        });
        images.sweep(now, |output| Some(outputs.get(output)?.frame.mode_size()));
        again
    }

    /// What the outputs showed until now is not to be seen any more: a copy that rides or is
    /// drawn is not handed over, but made again.
    pub(super) fn withdraw(&mut self) {
        for copy in self.pending.iter_mut().filter_map(|p| p.copy.as_mut()) {
            copy.stage = Stage::Waiting;
        }
    }

    pub(super) fn device_lost(&mut self) -> usize {
        self.images.clear();
        let before = self.held();
        self.pending.retain(|p| {
            if p.copy.is_none() {
                return true;
            }
            p.resource.failed();
            false
        });
        before - self.held()
    }
}

impl Pending {
    fn current(&self, outputs: &Outputs) -> bool {
        outputs
            .get(self.output)
            .is_some_and(|o| o.lit && o.frame == self.frame)
    }

    fn ride(&mut self, tone: CaptureTone, now: MonoTime) -> Option<CaptureEncode> {
        let copy = self.copy.as_mut()?;
        if !copy.waits_to_ride() || !copy.buffer.is_alive() {
            return None;
        }
        let view = View {
            frame: self.frame,
            cursor: self.cursor,
            tone,
        };
        let (sample, previous) = self.manager.history().begin(self.output, view);
        let (ticket, receipt) = capture_ticket();
        copy.stage = Stage::Riding(receipt, sample, now);
        Some(CaptureEncode {
            dest: copy.dest.clone(),
            // Every buffer needs a complete copy, including on copy_with_damage.
            damage: vec![self.crop],
            since: None,
            force: !copy.damage,
            news_since: if copy.damage { previous } else { None },
            cursor: self.cursor,
            tone,
            ticket,
        })
    }
}

impl CopyRequest {
    /// No output's frame carries it yet, and its buffer is idle.
    fn waits_to_ride(&self) -> bool {
        matches!(self.stage, Stage::Waiting) && self.until.is_none()
    }

    fn waits_for(&self, id: DestWaitId) -> bool {
        self.until.as_ref().is_some_and(|wait| wait.id() == id)
    }
}

impl Stage {
    fn progress(&mut self) -> Progress {
        if let Stage::Riding(receipt, sample, at) = self {
            match receipt.take() {
                Receipt::Waiting => return Progress::Pending,
                Receipt::Dropped => {
                    *self = Stage::Waiting;
                    return Progress::Retry;
                }
                Receipt::Answered(CaptureOutcome::Refused) => return Progress::Failed,
                Receipt::Answered(CaptureOutcome::Unchanged) => {
                    *self = Stage::Waiting;
                    return Progress::Pending;
                }
                Receipt::Answered(CaptureOutcome::Drawn(drawn)) => {
                    *self = Stage::Drawn(drawn, *sample, *at);
                }
            }
        }
        let Stage::Drawn(drawn, sample, at) = self else {
            return Progress::Pending;
        };
        match drawn.delivery.poll() {
            Poll::Pending => Progress::Pending,
            Poll::Ready(Ok(())) => Progress::Ready(*sample, drawn.scene, *at),
            Poll::Ready(Err(_)) => Progress::Failed,
        }
    }
}
