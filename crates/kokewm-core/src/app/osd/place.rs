// SPDX-License-Identifier: GPL-3.0-or-later
//! Where an overlay lies on its output (ADR-047): at a part of it ([`OverlayAnchor`]), moved by
//! a margin, whole inside the output where it fits.

use koke_geom::OutputFrame;
use koke_policy::contract::OverlayAnchor;
use koke_policy::contract::ui::UiVec2;
use smithay::utils::{Physical, Point};

/// Where along one axis an overlay lies.
#[derive(Clone, Copy, Debug)]
enum Along {
    Start,
    Middle,
    End,
}

impl Along {
    /// The offset of something `length` long in `room`, moved by `margin`.
    fn offset(self, room: f64, length: f64, margin: f64) -> f64 {
        let at = match self {
            Self::Start => margin,
            Self::Middle => (room - length) / 2.0 + margin,
            Self::End => room - length - margin,
        };
        at.clamp(0.0, (room - length).max(0.0))
    }
}

/// The top-left corner of an overlay of `size` (logical px) on `out`, in whole physical px.
pub(super) fn corner(
    out: &OutputFrame,
    anchor: OverlayAnchor,
    margin: UiVec2,
    size: (u32, u32),
) -> Point<i32, Physical> {
    use Along::{End, Middle, Start};
    use OverlayAnchor as At;
    let (x, y) = match anchor {
        At::Center => (Middle, Middle),
        At::Top => (Middle, Start),
        At::Bottom => (Middle, End),
        At::Left => (Start, Middle),
        At::Right => (End, Middle),
        At::TopLeft => (Start, Start),
        At::TopRight => (End, Start),
        At::BottomLeft => (Start, End),
        At::BottomRight => (End, End),
    };
    let room = out.logical_rect().to_f64();
    let scale = out.scale().as_f64();
    let px = |along: Along, room, length, margin| {
        (along.offset(room, f64::from(length), f64::from(margin)) * scale).round() as i32
    };
    Point::from((
        px(x, room.width(), size.0, margin.x),
        px(y, room.height(), size.1, margin.y),
    ))
}

#[cfg(test)]
mod tests {
    use koke_geom::{Point as At, Scale120, Size, Transform};

    use super::*;

    fn output(scale120: u32) -> OutputFrame {
        OutputFrame::new(
            At::new(1000, 500),
            Size::new(1200, 900).unwrap(),
            Scale120::from_wire(scale120).unwrap(),
            Transform::Normal,
        )
        .unwrap()
    }

    fn lies(anchor: OverlayAnchor, margin: (f32, f32), size: (u32, u32)) -> (i32, i32) {
        let margin = UiVec2 {
            x: margin.0,
            y: margin.1,
        };
        corner(&output(120), anchor, margin, size).into()
    }

    #[test]
    fn each_anchor_moves_inwards_by_the_margin() {
        use OverlayAnchor as To;
        for (anchor, at) in [
            (To::Center, (510, 420)),
            (To::Top, (510, 20)),
            (To::Bottom, (510, 780)),
            (To::Left, (10, 420)),
            (To::Right, (990, 420)),
            (To::TopLeft, (10, 20)),
            (To::TopRight, (990, 20)),
            (To::BottomLeft, (10, 780)),
            (To::BottomRight, (990, 780)),
        ] {
            assert_eq!(lies(anchor, (10.0, 20.0), (200, 100)), at, "{anchor:?}");
        }
    }

    #[test]
    fn it_stays_inside_its_output() {
        use OverlayAnchor as To;
        assert_eq!(lies(To::Top, (0.0, -50.0), (200, 100)), (500, 0));
        assert_eq!(lies(To::Center, (4000.0, 0.0), (200, 100)), (1000, 400));
        assert_eq!(lies(To::BottomRight, (4000.0, 4000.0), (200, 100)), (0, 0));
        // Larger than the output, it begins at its corner.
        assert_eq!(lies(To::BottomRight, (0.0, 0.0), (1300, 1000)), (0, 0));
    }

    #[test]
    fn it_lies_on_whole_pixels_at_any_scale() {
        // 1200x900 px at 1.5 are 800x600 logical px.
        let none = UiVec2 { x: 0.0, y: 0.0 };
        let at = corner(&output(180), OverlayAnchor::Bottom, none, (201, 100));
        assert_eq!((at.x, at.y), (449, 750), "299.5 and 500 logical px");
    }
}
