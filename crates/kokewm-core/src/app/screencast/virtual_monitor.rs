// SPDX-License-Identifier: GPL-3.0-or-later
//! The cast of a virtual monitor (`RecordVirtual`, ADR-051): of an output with no monitor
//! (`app::virtual_outputs`), made for the cast and gone with it.
//!
//! - The stream offers a range of sizes. The output takes the size and the rate its consumer
//!   took (within what a virtual output shows), and follows it to another one.
//! - The cast shows black until the output is there in the size of the stream's buffers, and
//!   again while the output changes.
//! - If the output cannot be made, or shows no more, the cast ends.
//! - `[capture] virtual_monitor` lets them start (off by default). One that runs goes on when a
//!   reload turns it off.

use koke_dbus::mutter::CastId;
use koke_pipewire::{SizeRange, StreamOffer, VideoFormat};

use super::{DEFAULT_FPS, Subject};
use crate::app::State;
use crate::app::capture::SourceKey;
use crate::app::virtual_outputs::{self, SIDE, VirtualId, VirtualOutputError};
use crate::input::OutputId;

/// The size a consumer that takes any gets.
const SIZE: (u32, u32) = (1920, 1080);
/// The least size offered: a placeholder a consumer names for want of a better one (320x240,
/// say) is below it, and gets [`SIZE`].
const LEAST: (u32, u32) = (640, 480);

impl State {
    /// Whether the configuration lets a cast have a monitor made for it (a WARN if not).
    pub(in crate::app) fn allows_virtual_monitors(&self) -> bool {
        let allowed = self.config().capture.virtual_monitor;
        if !allowed {
            tracing::warn!("a virtual monitor is refused: [capture] virtual_monitor is off");
        }
        allowed
    }

    /// Whether one more cast of a virtual monitor can start (a WARN if not).
    pub(super) fn has_room_for_virtual_cast(&self) -> bool {
        let casts = self.screencast.casts.iter();
        let running = casts
            .filter(|cast| matches!(cast.subject, Subject::Virtual(_)))
            .count();
        let room = running < virtual_outputs::MOST;
        if !room {
            tracing::warn!(running, "a cast of one more virtual monitor is refused");
        }
        room
    }

    /// The offer of a cast of a virtual monitor: black of the size its consumer wishes; the
    /// cursor told as metadata if `cursor`.
    pub(super) fn any_size_offer(&self, cursor: bool) -> StreamOffer {
        let sizes = SizeRange {
            least: LEAST,
            most: (SIDE.1, SIDE.1),
        };
        StreamOffer {
            sizes: Some(sizes),
            ..self.black_offer((SIZE.0, SIZE.1, DEFAULT_FPS), cursor)
        }
    }

    /// The consumer of the cast `id` took `format`: the output made for it is wanted so.
    pub(super) fn virtual_cast_took(&mut self, id: CastId, format: VideoFormat) {
        let Some(index) = self.screencast.casts.iter().position(|c| c.id == id) else {
            return;
        };
        let of = match self.screencast.casts[index].subject {
            Subject::Virtual(of) => of,
            Subject::Fixed | Subject::Switchable => return,
        };
        match self.fit_virtual_output(of, format) {
            Ok(of) => self.screencast.casts[index].subject = Subject::Virtual(Some(of)),
            Err(e) => {
                tracing::warn!(cast = id.get(), %e, "no virtual output for a cast");
                self.end_cast(id, "its virtual output cannot be made");
            }
        }
    }

    /// The virtual output `of` (a new one without it) shows frames as `format` has them.
    fn fit_virtual_output(
        &mut self,
        of: Option<VirtualId>,
        format: VideoFormat,
    ) -> Result<VirtualId, VirtualOutputError> {
        let fps = match format.max_fps {
            (0, _) | (_, 0) => DEFAULT_FPS,
            (num, den) => num.div_ceil(den),
        };
        let mode = virtual_outputs::mode(format.width, format.height, fps)?;
        match of {
            Some(of) => {
                self.change_virtual_output(of, mode);
                Ok(of)
            }
            None => self.want_virtual_output(mode),
        }
    }

    /// The virtual outputs the casts `of` show: the one made for a cast while that waits for it
    /// to have another size, too.
    pub(in crate::app) fn virtual_outputs_of(&self, of: &[CastId]) -> Vec<OutputId> {
        let casts = (self.screencast.casts.iter()).filter(|cast| of.contains(&cast.id));
        let shown = casts.filter_map(|cast| match (cast.subject, cast.shows) {
            (Subject::Virtual(made), _) => {
                let (id, _) = self.outputs.virtual_output(made?.get())?;
                Some(id)
            }
            (_, Some(SourceKey::Output(id))) => (!self.is_monitor(id)).then_some(id),
            (_, Some(SourceKey::Toplevel(_)) | None) => None,
        });
        let mut outputs: Vec<OutputId> = shown.collect();
        outputs.sort_unstable();
        outputs.dedup();
        outputs
    }

    /// Each cast of a virtual monitor shows its output while that has the size its consumer
    /// took, and black else.
    pub(super) fn follow_virtual_casts(&mut self) {
        let mut turned = false;
        for index in 0..self.screencast.casts.len() {
            let cast = &self.screencast.casts[index];
            let Subject::Virtual(of) = cast.subject else {
                continue;
            };
            let output = of.and_then(|of| self.outputs.virtual_output(of.get()));
            let fits = output
                .filter(|(_, entry)| cast.sink.size() == Some(entry.frame.mode_size()))
                .map(|(id, _)| SourceKey::Output(id));
            if fits != cast.shows {
                self.point_cast(index, fits, None);
                turned = true;
            }
        }
        if turned {
            self.follow_cast_streams();
        }
    }

    /// The virtual output `of` shows no more, because of `why`: the cast it was made for ends.
    pub(in crate::app) fn end_cast_of_virtual(&mut self, of: VirtualId, why: &str) {
        let mut casts = self.screencast.casts.iter();
        let cast = casts.find(|cast| cast.subject == Subject::Virtual(Some(of)));
        if let Some(id) = cast.map(|cast| cast.id) {
            self.end_cast(id, why);
        }
    }
}
