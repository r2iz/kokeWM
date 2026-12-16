// SPDX-License-Identifier: GPL-3.0-or-later
//! INPUT's side of the DRAW–INPUT seam (O2 and O3, joined; `app::overview_draw`'s module
//! documentation): hover and clicks read the hits of the frame DRAW drew last of this open,
//! never one of an open before it on the same output (whose frame may still be the output's
//! last when the mode opens again before a frame), nor one drawn before its output changed.

use crate::app::State;
use crate::app::overview_draw::HitList;
use crate::input::OutputId;

impl State {
    /// The hits of the frame drawn last of the mode open on `output`, if one was drawn of it
    /// since its output last changed (J-6853).
    pub(super) fn declared_hits(&self, output: OutputId) -> Option<&HitList> {
        let open = self.open_declared(output).filter(|open| !open.hits_stale)?;
        self.declared_overview_hits(output)
            .filter(|hits| hits.instance() == open.instance)
    }
}
