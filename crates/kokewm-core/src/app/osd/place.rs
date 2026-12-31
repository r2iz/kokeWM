// SPDX-License-Identifier: GPL-3.0-or-later
//! Where an overlay lies on its output (ADR-047): at a part of it ([`OverlayAnchor`]), moved by
//! a margin, whole inside the output where it fits. Reckoned in the output's pixels: its size is
//! seldom a whole number of logical ones.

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
    /// The offset of something `length` long in `room`, moved by `margin`, on a whole px.
    fn offset(self, room: i32, length: f64, margin: f64) -> i32 {
        let left = f64::from(room) - length;
        let at = match self {
            Self::Start => margin,
            Self::Middle => left / 2.0 + margin,
            Self::End => left - margin,
        };
        // What it covers of its last px is inside too.
        (at.round() as i32).clamp(0, (left.floor() as i32).max(0))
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
    let room = out.physical_size();
    let scale = out.scale();
    let px = |along: Along, room, length: u32, margin: f32| {
        let length = scale.logical_to_physical_f64(f64::from(length));
        along.offset(
            room,
            length,
            scale.logical_to_physical_f64(f64::from(margin)),
        )
    };
    Point::from((
        px(x, room.w(), size.0, margin.x),
        px(y, room.h(), size.1, margin.y),
    ))
}

#[cfg(test)]
mod tests {
    use koke_geom::{Point as At, Scale120, Size, Transform};

    use super::*;

    fn output(scale120: u32) -> OutputFrame {
        turned((1200, 900), scale120, Transform::Normal)
    }

    /// An output of `mode` pixels, turned by `transform`.
    fn turned(mode: (i32, i32), scale120: u32, transform: Transform) -> OutputFrame {
        OutputFrame::new(
            At::new(1000, 500),
            Size::new(mode.0, mode.1).unwrap(),
            Scale120::from_wire(scale120).unwrap(),
            transform,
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

    /// 2560 px at 1.5 are 1706.67 logical px, which are not laid out as 1707 of them.
    #[test]
    fn it_ends_at_its_outputs_last_pixel_at_any_scale() {
        use OverlayAnchor as To;
        let none = UiVec2 { x: 0.0, y: 0.0 };
        let lies = |out: OutputFrame, anchor, size| -> (i32, i32) {
            corner(&out, anchor, none, size).into()
        };
        let wide = turned((2560, 1440), 180, Transform::Normal);
        assert_eq!(lies(wide, To::Right, (320, 100)), (2080, 645));
        assert_eq!(lies(wide, To::BottomRight, (320, 100)), (2080, 1290));
        let tall = turned((2560, 1440), 180, Transform::_90);
        assert_eq!(lies(tall, To::Bottom, (320, 100)), (480, 2410));
        // 201 logical px are 301.5 px, which take 302.
        assert_eq!(lies(wide, To::Right, (201, 100)), (2258, 645));
        // 100 logical px at 1.1 are 110 px and no more.
        let tenths = turned((2560, 1440), 132, Transform::Normal);
        assert_eq!(lies(tenths, To::Right, (100, 100)), (2450, 665));
    }
}
