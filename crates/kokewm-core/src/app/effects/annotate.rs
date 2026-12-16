// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's annotate (m4-plan E19): Alt+Super and the left button draw a line where the
//! pointer goes (`method = draw`), on the output it is on, over everything but the lock and
//! the cursor; Alt+Super+C clears what that output shows. What is drawn belongs to the
//! output and the group it shows (Wayfire's workspace): another group shows its own. The
//! line is `[effects.annotate]`'s (Wayfire's: 3 logical pixels of `#FF0000FF`).
//!
//! Wayfire's `from_center` places the shapes of its other methods (a line, a rectangle, a
//! circle) about their first point; a drawing has none (J-1173).

use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, OutputLogical, Point};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Id;

use crate::app::State;
use crate::elements::scene::{SceneAnnotations, SceneMark};
use crate::input::OutputId;
use crate::wm::groups::GroupId;

/// The left button (linux/input-event-codes.h): with Alt and Super, it draws.
const BTN_LEFT: u32 = 0x110;

/// How far the pointer goes, in logical pixels, before the line takes another piece: a
/// motion shorter than that waits for the next (the pieces' count stays that of the line's
/// length, not of the events'; J-1174).
pub(super) const MIN_PIECE: f64 = 1.0;

/// What each output shows of its group: one sketch per output and group shown there.
pub(super) type SketchKey = (OutputId, Option<GroupId>);

/// One piece of a line, in its output's logical coordinates, and its element's id.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    pub(crate) id: Id,
    pub(crate) from: Point<f64, OutputLogical>,
    pub(crate) to: Point<f64, OutputLogical>,
}

/// The lines drawn on each output and group.
#[derive(Debug, Default)]
pub(crate) struct Sketches {
    marks: BTreeMap<SketchKey, Vec<Mark>>,
}

impl Sketches {
    /// The line on `key` goes from `from` to `to`: a piece if it went [`MIN_PIECE`] or
    /// further. Whether it took one.
    pub(super) fn draw(
        &mut self,
        key: SketchKey,
        from: Point<f64, OutputLogical>,
        to: Point<f64, OutputLogical>,
    ) -> bool {
        if (to.x() - from.x()).hypot(to.y() - from.y()) < MIN_PIECE {
            return false;
        }
        self.marks.entry(key).or_default().push(Mark {
            id: Id::new(),
            from,
            to,
        });
        true
    }

    /// What `key` shows, oldest first.
    pub(super) fn marks(&self, key: SketchKey) -> &[Mark] {
        self.marks.get(&key).map_or(&[], Vec::as_slice)
    }

    /// `key` shows nothing any more. Whether it showed something.
    pub(super) fn clear(&mut self, key: SketchKey) -> bool {
        self.marks.remove(&key).is_some()
    }

    /// `output` went: nothing of it is kept.
    pub(super) fn output_gone(&mut self, output: OutputId) {
        self.marks.retain(|&(on, _), _| on != output);
    }
}

/// One drag of annotate: the output it draws on and where the pointer was there.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Stroke {
    pub(crate) output: OutputId,
    pub(crate) last: Point<f64, OutputLogical>,
}

impl State {
    /// The press of `button`: the left one with Alt and Super held (and neither Ctrl nor
    /// Shift) on an output starts a line there; anything else is no line.
    pub(super) fn begin_stroke(&mut self, button: u32) -> Option<Stroke> {
        let mods = self.seat.keyboard.modifier_state();
        if button != BTN_LEFT || !(mods.alt && mods.logo) || mods.ctrl || mods.shift {
            return None;
        }
        let output = self.pointer_output()?;
        Some(Stroke {
            output,
            last: self.output_local(output, self.pointer_location())?,
        })
    }

    /// The pointer of `stroke` went to `at`: the line goes on there, on its output (beyond
    /// its edge too: Wayfire's draws there, its output shows what it can). Whether its
    /// output is still there.
    pub(super) fn stroke_to(&mut self, stroke: &mut Stroke, at: Point<f64, GlobalLogical>) -> bool {
        let Some(to) = self.output_local(stroke.output, at) else {
            return false;
        };
        let key = (stroke.output, self.windows.shown_group(stroke.output));
        if self.sketches.draw(key, stroke.last, to) {
            stroke.last = to;
            self.redraw_moved();
        }
        true
    }

    /// annotate's clear: the output under the pointer (else the focused window's) shows no
    /// line of its group any more.
    pub(crate) fn clear_annotations(&mut self) {
        let Some(output) = self.pointer_output().or_else(|| {
            self.windows
                .focus()
                .and_then(|id| self.windows.output_of(id))
        }) else {
            return;
        };
        if self
            .sketches
            .clear((output, self.windows.shown_group(output)))
        {
            self.redraw_moved();
        }
    }

    /// The lines output `output` shows (of its group), in global logical coordinates.
    pub(crate) fn scene_annotations(&self, output: OutputId) -> Option<SceneAnnotations> {
        let marks = self
            .sketches
            .marks((output, self.windows.shown_group(output)));
        if marks.is_empty() {
            return None;
        }
        let origin = self.output_frame(output)?.origin().to_f64();
        let global =
            |p: Point<f64, OutputLogical>| Point::new(origin.x() + p.x(), origin.y() + p.y());
        let look = self.config().effects.annotate;
        let [r, g, b, a] = look.color.premultiplied();
        Some(SceneAnnotations {
            marks: marks
                .iter()
                .map(|mark| SceneMark {
                    id: mark.id.clone(),
                    from: global(mark.from),
                    to: global(mark.to),
                })
                .collect(),
            width: look.line_width,
            color: Color32F::new(r, g, b, a),
        })
    }

    /// `at` relative to output `output`'s logical origin, if the output is there.
    fn output_local(
        &self,
        output: OutputId,
        at: Point<f64, GlobalLogical>,
    ) -> Option<Point<f64, OutputLogical>> {
        let origin = self.output_frame(output)?.origin().to_f64();
        Some(Point::new(at.x() - origin.x(), at.y() - origin.y()))
    }

    /// `output` went: its lines with it.
    pub(crate) fn annotations_output_gone(&mut self, output: OutputId) {
        self.sketches.output_gone(output);
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{OutputLogical, Point};

    use super::Sketches;
    use crate::input::OutputId;
    use crate::wm::groups::GroupId;

    fn at(x: f64, y: f64) -> Point<f64, OutputLogical> {
        Point::new(x, y)
    }

    const DP2: OutputId = OutputId(1);
    const HDMI: OutputId = OutputId(2);

    /// A line takes a piece for each motion of a logical pixel or more, from where the last
    /// one ended; a shorter motion waits.
    #[test]
    fn a_line_takes_a_piece_per_pixel_of_motion() {
        let mut sketches = Sketches::default();
        let key = (DP2, Some(GroupId(0)));
        assert!(sketches.draw(key, at(10.0, 10.0), at(20.0, 10.0)));
        assert!(
            !sketches.draw(key, at(20.0, 10.0), at(20.5, 10.2)),
            "too short"
        );
        assert!(sketches.draw(key, at(20.0, 10.0), at(20.0, 30.0)));
        let marks = sketches.marks(key);
        assert_eq!(marks.len(), 2);
        assert_eq!(
            (marks[0].from, marks[0].to),
            (at(10.0, 10.0), at(20.0, 10.0))
        );
        assert_eq!(
            (marks[1].from, marks[1].to),
            (at(20.0, 10.0), at(20.0, 30.0))
        );
        assert_ne!(marks[0].id, marks[1].id, "an element each");
    }

    /// Each output and group keeps its own lines; a clear and an output that goes take only
    /// their own.
    #[test]
    fn each_output_and_group_keeps_its_own_lines() {
        let mut sketches = Sketches::default();
        let keys = [
            (DP2, Some(GroupId(0))),
            (DP2, Some(GroupId(1))),
            (HDMI, None),
        ];
        for key in keys {
            sketches.draw(key, at(0.0, 0.0), at(5.0, 5.0));
        }
        assert!(sketches.clear(keys[0]));
        assert!(!sketches.clear(keys[0]), "nothing left");
        assert!(sketches.marks(keys[0]).is_empty());
        assert_eq!(sketches.marks(keys[1]).len(), 1);
        sketches.output_gone(DP2);
        assert!(sketches.marks(keys[1]).is_empty());
        assert_eq!(sketches.marks(keys[2]).len(), 1);
    }
}

#[cfg(all(test, feature = "testkit"))]
mod l2_tests {
    use koke_geom::Point;

    use crate::testkit::client::{SeatEvent, ShmContents};
    use crate::testkit::fixture::Fixture;
    use crate::testkit::input_codes::{BTN_LEFT, KEY_C, KEY_LEFTALT, KEY_LEFTMETA};

    /// m4-plan E19: Alt+Super and the left button draw a line along the pointer's way on the
    /// output under it, over a window whose client gets none of it and which neither moves
    /// (Mod+left's) nor takes the focus; the line is Wayfire's, 3 logical pixels of red, and
    /// stays after the button; Alt+Super+C clears it.
    #[test]
    fn alt_super_and_the_left_button_draw_a_line_until_alt_super_c() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        fixture
            .map_toplevel_with(
                &mut client,
                ShmContents::White {
                    width: 300,
                    height: 200,
                },
                |_, _| Ok(()),
            )
            .expect("a toplevel");
        let id = fixture.state().windows().focus().expect("the window");
        let rect = fixture.state().windows().rect(id);
        let mut other = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut other).expect("a toplevel");
        let focus = fixture.state().windows().focus();
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client.take_seat_events();
        let output = fixture.output_id();
        let (x, y) = rect.map_or((0.0, 0.0), |r| (r.left(), r.top()));

        fixture.pointer_at(x + 10.0, y + 10.0);
        fixture.key(KEY_LEFTALT, true);
        fixture.key(KEY_LEFTMETA, true);
        fixture.button(BTN_LEFT, true);
        fixture.pointer_at(x + 60.0, y + 10.0);
        fixture.pointer_at(x + 60.0, y + 10.4);
        fixture.pointer_at(x + 60.0, y + 50.0);
        fixture.button(BTN_LEFT, false);
        fixture.pointer_at(x + 100.0, y + 100.0);

        let scene = fixture.state_mut().scene_for(output);
        let lines = scene.annotations.expect("a line");
        let ends: Vec<_> = lines.marks.iter().map(|m| (m.from, m.to)).collect();
        let p = |dx: f64, dy: f64| Point::new(x + dx, y + dy);
        assert_eq!(
            ends,
            [
                (p(10.0, 10.0), p(60.0, 10.0)),
                (p(60.0, 10.0), p(60.0, 50.0))
            ]
        );
        assert_eq!(lines.width, 3.0);
        assert_eq!(lines.color.components(), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(fixture.state().windows().rect(id), rect, "not moved");
        assert_eq!(fixture.state().windows().focus(), focus, "nor focused");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.roundtrip(&mut other).expect("a roundtrip");
        for c in [&client, &other] {
            assert!(
                !c.seat_events()
                    .iter()
                    .any(|e| matches!(e, SeatEvent::Button { .. })),
                "{:?}",
                c.seat_events()
            );
        }

        fixture.key(KEY_C, true);
        fixture.key(KEY_C, false);
        assert!(fixture.state_mut().scene_for(output).annotations.is_none());
        fixture.key(KEY_LEFTMETA, false);
        fixture.key(KEY_LEFTALT, false);
    }
}
