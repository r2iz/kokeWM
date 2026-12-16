// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pointer hits of a declared mode: the last drawn frame's nodes (m7-plan 4.6
//! "当たり": hover and clicks hit what the output showed, never a frame evaluated since).

use koke_geom::{GlobalLogical, OutputFrame, OutputPhysical, Point};

use crate::app::overview::declared::scene::{Frame, Hit, Node};

/// The nodes of the frame drawn last on an output, far to near, hit near to far by their
/// inverse maps (`Node::drawn_at`), with the instance of the open they were drawn of.
#[derive(Clone, Debug)]
pub(crate) struct HitList {
    instance: u32,
    frame: Frame,
}

impl HitList {
    /// The hits of `nodes` (far to near), the frame drawn of open `instance`.
    pub(crate) fn new(instance: u32, nodes: Vec<Node>) -> Self {
        Self {
            instance,
            frame: Frame {
                nodes,
                ..Frame::default()
            },
        }
    }

    /// The instance of the open the frame was drawn of.
    pub(crate) fn instance(&self) -> u32 {
        self.instance
    }

    /// The frame drawn: its nodes, far to near, and their hits (`declared::rules` reads it).
    pub(crate) fn frame(&self) -> &Frame {
        &self.frame
    }

    /// The nearest node at output point `p` (physical).
    pub(crate) fn hit(&self, p: Point<f64, OutputPhysical>) -> Option<Hit> {
        self.frame.hit(p)
    }

    /// The nearest node at global point `at` on output `out` (none off the output).
    pub(crate) fn hit_global(
        &self,
        at: Point<f64, GlobalLogical>,
        out: &OutputFrame,
    ) -> Option<Hit> {
        self.hit(on_output(at, out)?)
    }
}

/// Global point `at` on output `out`, in its physical pixels from its top left; `None` off
/// the output (a node drawn past its edge shows nothing there).
pub(crate) fn on_output(
    at: Point<f64, GlobalLogical>,
    out: &OutputFrame,
) -> Option<Point<f64, OutputPhysical>> {
    if !out.logical_rect().to_f64().contains_point(at) {
        return None;
    }
    let k = out.scale().as_f64();
    let origin = out.origin();
    Some(Point::new(
        (at.x() - f64::from(origin.x())) * k,
        (at.y() - f64::from(origin.y())) * k,
    ))
}
