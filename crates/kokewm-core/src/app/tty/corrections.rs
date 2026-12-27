// SPDX-License-Identifier: GPL-3.0-or-later
//! What corrects the picture of each head ([`OutputCorrection`]; ADR-046, ADR-048), and its
//! first stage: the LUT the head's frames are encoded through. The last one, the gamma ramp of
//! the output's client, is `ramps`'. A LUT is its head's, not its output's: a mirror shows the
//! picture it composes through its own.

use std::collections::BTreeSet;
use std::sync::Arc;

use koke_color::Lut3;

use super::TtyApp;
use super::heads::DrivenHeads;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::InvalidateReason;
use crate::output::configure::HeadId;
use crate::output::correction::OutputCorrection;
use crate::output::drm::ScanoutChain;

impl<C: ScanoutChain> DrivenHeads<C> {
    /// The frames of `head` go through `lut` from the next one on, or are shown as they are;
    /// so are those of a head that is driven later.
    pub(super) fn show_through(&mut self, head: HeadId, lut: Option<Arc<Lut3>>) {
        match lut {
            Some(lut) => self.luts.insert(head, lut),
            None => self.luts.remove(&head),
        };
    }

    /// The LUT the frames of `head` go through.
    pub(super) fn lut(&self, head: HeadId) -> Option<Arc<Lut3>> {
        self.luts.get(&head).cloned()
    }
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// What corrects all that `head` shows. No client sets a ramp of a mirror.
    pub(super) fn correction(&self, head: HeadId) -> OutputCorrection {
        let output = self.heads.get(head).filter(|h| h.mirror.is_none());
        OutputCorrection {
            lut: self.heads.lut(head),
            ramp: output.and_then(|h| self.runtime.state().gamma_ramp(h.id)),
        }
    }

    /// Shows each connected monitor through the LUT of its profile's files, as far as they are
    /// read; before a head is driven, so that its first frame is, and before the renders.
    pub(super) fn follow_corrections(&mut self) {
        let wanted = self.configured.heads().iter().filter_map(|head| {
            let files = self.wishes.correction(&head.identity)?;
            Some((head.id, &head.identity, files))
        });
        let now = self.runtime.now();
        for (head, lut) in self.corrections.follow(wanted, now) {
            self.heads.show_through(head, lut);
        }
        let next = self.corrections.next_turn();
        self.arm(|app| &mut app.corrections_timer, next);
    }

    /// The timer of the files' turns fired: the iteration it ends follows them.
    pub(super) fn on_corrections_timer(&mut self) {
        self.corrections_timer.fired();
    }

    /// Before the renders: a head whose LUT is another one than its scene was drawn with is
    /// drawn anew, and no other head.
    pub(super) fn follow_luts(&mut self) {
        let mut outputs = BTreeSet::new();
        for head in self.heads.ids() {
            let lut = self.correction(head).lut;
            let Some(h) = self.heads.get_mut(head) else {
                continue;
            };
            if !h.output.scene_mut().correct(lut) {
                continue;
            }
            h.output
                .invalidate_render_state(InvalidateReason::ColorChanged);
            match &mut h.mirror {
                Some(mirror) => mirror.redraw(),
                None => {
                    outputs.insert(h.id);
                }
            }
        }
        self.runtime.state_mut().redraw_scanout_of(outputs);
    }
}
