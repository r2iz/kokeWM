// SPDX-License-Identifier: GPL-3.0-or-later
//! The pictures of the live cursors of the policy's that the outputs drew last, one a scale
//! (judgment-log 140: `[capture] policy_cursor = "image"`): a capture's image of the cursor
//! is the picture the screen shows, without asking the live cursor for one at another time
//! (which would raster on the loop and take the outputs' requests' places). A cursor declared
//! anew keeps its pictures until an output draws one of the new declaration, which replaces
//! them at every scale: the captures meanwhile show what the screen showed last, not the
//! plain cursor.

use koke_geom::Scale120;

use super::declared::CursorId;
use super::look::Picture;

/// The pictures drawn last, the newest last.
#[derive(Debug, Default)]
pub(super) struct DrawnPictures {
    drawn: Vec<(Scale120, CursorId, Picture)>,
    /// The cursors declared anew whose pictures here are of their declaration before.
    outdated: Vec<CursorId>,
}

impl DrawnPictures {
    /// An output of `scale` drew `picture` of the live cursor `id`: whether it is another
    /// picture than the one drawn last at that scale (new pixels, or another cursor's).
    pub(super) fn record(&mut self, scale: Scale120, id: CursorId, picture: &Picture) -> bool {
        if let Some(at) = self.outdated.iter().position(|c| *c == id) {
            self.outdated.swap_remove(at);
            self.drawn.retain(|(_, c, _)| *c != id);
        }
        let at = self.drawn.iter().position(|(s, ..)| *s == scale);
        let same = at.is_some_and(|at| {
            let (_, was, old) = &self.drawn[at];
            *was == id && std::rc::Rc::ptr_eq(&old.pixels, &picture.pixels)
        });
        if let Some(at) = at {
            self.drawn.remove(at);
        }
        self.drawn.push((scale, id, picture.clone()));
        !same
    }

    /// The picture of the live cursor `id` drawn last at `scale`, else the newest drawn of it
    /// at another scale; `None` if no output drew it.
    pub(super) fn picture(&self, id: CursorId, scale: Scale120) -> Option<Picture> {
        let of = || self.drawn.iter().rev().filter(|(_, c, _)| *c == id);
        of().find(|(s, ..)| *s == scale)
            .or_else(|| of().next())
            .map(|(.., picture)| picture.clone())
    }

    /// The live cursor `id` was declared anew: its pictures stay until an output draws one
    /// of the new declaration ([`Self::record`]), which replaces them all.
    pub(super) fn outdate(&mut self, id: CursorId) {
        if !self.outdated.contains(&id) {
            self.outdated.push(id);
        }
    }

    /// Forgets the pictures of `id` (forgotten).
    pub(super) fn forget(&mut self, id: CursorId) {
        self.drawn.retain(|(_, c, _)| *c != id);
        self.outdated.retain(|c| *c != id);
    }

    /// Forgets the pictures at the scales not in `scales` (those the outputs draw at).
    pub(super) fn retain_scales(&mut self, scales: &[Scale120]) {
        self.drawn.retain(|(s, ..)| scales.contains(s));
    }

    /// Forgets every picture.
    pub(super) fn clear(&mut self) {
        self.drawn.clear();
        self.outdated.clear();
    }
}
