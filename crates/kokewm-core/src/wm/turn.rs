// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's plane in desktop coordinates, shared by drawing, picking and resizing.

use koke_geom::{Affine2, GlobalLogical, Homography, Point, Projective, Rect};

/// The window's orientation under 3D rotation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tilt(koke_geom::Orientation);

impl Tilt {
    pub(crate) fn rotated(self, yaw: f64, pitch: f64) -> Self {
        Self(self.0.rotated(pitch, yaw, 0.0))
    }

    pub(crate) fn is_flat(self) -> bool {
        self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WindowTurn {
    pub(crate) rotation: f64,
    pub(crate) tilt: Tilt,
}

impl WindowTurn {
    /// Turn about the frame center, then project both sides of the plane.
    pub(crate) fn projection(
        self,
        frame: Rect<f64, GlobalLogical>,
    ) -> Homography<GlobalLogical, GlobalLogical> {
        let x = frame.left() + frame.width() / 2.0;
        let y = frame.top() + frame.height() / 2.0;
        if self.tilt.is_flat() {
            return Affine2::rotation(self.rotation)
                .about(Point::new(x, y))
                .homography();
        }
        // The frame's depth cannot exceed half its diagonal. Allow room for shadows too.
        let distance = frame.width().hypot(frame.height()).max(512.0);
        Projective::translation(-x, -y, 0.0)
            .then(&self.tilt.0.rotation())
            .then(&Projective::rotation_z(self.rotation))
            .then(&Projective::perspective(distance))
            .then(&Projective::translation(x, y, 0.0))
            .plane()
    }
}
