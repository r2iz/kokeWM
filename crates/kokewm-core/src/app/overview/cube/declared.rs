// SPDX-License-Identifier: GPL-3.0-or-later
//! The declared mode that draws the cube (the default package's `Cube`): what config.toml's
//! `[effects.cube]` puts around the built-in cube is put around it too. A mode is taken for
//! the cube by what it declares (a row's groups, each whole on a node of its own, over the
//! cube's own background) and by where its program puts them: every node where the built-in
//! cube's face is at the mode's own drag, wheel and opening. A mode of another geometry is
//! drawn as it declares, over its plain background. Its faces bend as the built-in cube's do,
//! also in a frame where a tube shows some and every flat face is turned away.

use koke_geom::{Homography, OutputPhysical, Point, Rect, Size};

use super::prism::{BentFace, MAX_ZOOM, OPEN_BACK, Pose, Prism};
use crate::app::overview::declared::check::DeclaredMode;
use crate::app::overview::declared::mode::{Source, View};
use crate::app::overview::declared::scene::Node;
use crate::app::overview::modes::{ModeFrame, OpenState};
use crate::config::CubeConfig;

/// The config path of the color behind the cube.
const BACKGROUND: &str = "effects.cube.background";
/// How far a node's corner may be from the face's, in physical pixels.
const TOLERANCE: f64 = 0.1;

/// An open declared mode that may be the cube.
#[derive(Clone, Debug)]
pub(in crate::app::overview) struct DeclaredCube {
    /// `[effects.cube]` as the mode opened: what its program reads, and how its faces bend.
    look: CubeConfig,
    /// Its frames' nodes are the cube's faces.
    is_cube: bool,
    /// A face as the mode last drew one: what its faces look like where a frame draws none.
    face: Option<Node>,
    seen: Option<(Prism, Pose)>,
}

impl DeclaredCube {
    /// Of `mode` as it opens with the config's `look`, if what it declares may be the cube.
    pub(in crate::app::overview) fn of(mode: &DeclaredMode, look: CubeConfig) -> Option<Self> {
        let [face] = &mode.templates[..] else {
            return None;
        };
        let cube = mode.properties.source == Source::GroupRow
            && face.for_each
            && face.view == View::Group
            && mode.background.from_config.as_deref() == Some(BACKGROUND);
        cube.then_some(Self {
            look,
            is_cube: false,
            face: None,
            seen: None,
        })
    }

    /// The mode drew `frame` with its state `open` on an output of `size`.
    pub(in crate::app::overview) fn follow(
        &mut self,
        size: Size<i32, OutputPhysical>,
        open: &OpenState,
        frame: &ModeFrame,
    ) {
        let size = Size::new(f64::from(size.w()), f64::from(size.h())).ok();
        // A row of one group is on a cube of two faces (`CubeFrame`).
        let prism = size.and_then(|size| Prism::new(frame.items.len().max(2), size));
        let Some(prism) = prism else {
            self.seen = None;
            return;
        };
        // Of the output as it was.
        self.face = (self.face.take()).filter(|face| Some(face.clip.size()) == size);
        let zoom = (self.look.zoom + open.wheel).clamp(-OPEN_BACK, MAX_ZOOM);
        let pose = Pose {
            spin: open.drag_x,
            tilt: -open.drag_y * open.open,
            back: (open.open * (OPEN_BACK + zoom)).max(0.0),
            bend: open.open.clamp(0.0, 1.0),
        };
        // Nodes that kept their places of a frame before, for want of time, tell nothing, nor
        // does a frame without one.
        if frame.measured().reused == 0 && !frame.draws().is_empty() {
            self.is_cube = (frame.draws().iter()).all(|node| {
                node.item
                    .is_some_and(|(index, _)| same(&node.map, &prism.map(index, &pose), node.clip))
            });
            let drawn = frame.draws().first();
            self.face = drawn.filter(|_| self.is_cube).cloned();
        }
        self.seen = self.is_cube.then_some((prism, pose));
    }

    /// The cube of the last frame, as the eye sees it; `None` if it was not the cube.
    pub(in crate::app::overview) fn seen(&self) -> Option<(Prism, Pose)> {
        self.seen
    }

    /// Bends the faces of `frame`, the last it followed, if the cube bends them.
    pub(in crate::app::overview) fn bend(&self, frame: &mut ModeFrame) {
        if let Some(faces) = self.bent() {
            frame.bend(faces, self.face.as_ref());
        }
    }

    /// Its faces as they are bent, nearest first; `None` if they are as the frame has them.
    fn bent(&self) -> Option<Vec<BentFace>> {
        let (prism, pose) = self.seen?;
        prism.bent(&pose, self.look.deform, self.look.light)
    }
}

/// Whether both maps take the corners of `rect` to the same points.
fn same(
    a: &Homography<OutputPhysical, OutputPhysical>,
    b: &Homography<OutputPhysical, OutputPhysical>,
    rect: Rect<f64, OutputPhysical>,
) -> bool {
    let corners = [
        (rect.left(), rect.top()),
        (rect.right(), rect.top()),
        (rect.right(), rect.bottom()),
        (rect.left(), rect.bottom()),
    ];
    corners.iter().all(|&(x, y)| {
        let p = Point::new(x, y);
        match (a.map(p), b.map(p)) {
            (Ok(a), Ok(b)) => (a.x() - b.x()).hypot(a.y() - b.y()) <= TOLERANCE,
            _ => false,
        }
    })
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
