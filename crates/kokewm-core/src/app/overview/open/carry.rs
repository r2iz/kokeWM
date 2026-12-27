// SPDX-License-Identifier: GPL-3.0-or-later
//! What an open mode draws of the windows it carries (m8-plan 3.3; the state's side of
//! [`super::flight`]): the window the pointer lifted, and the windows flying to their tiles
//! after a drop or a send, each frame until they land.
//!
//! | When | What |
//! |---|---|
//! | a lift | its window's flight, if it flew, lands; the pointer's velocity is sampled from there |
//! | a lift's release | the window flies from where it is drawn to its tile as the frame draws it then: another group's after a send, its own after none (the release off the tiles, off the output, a send not sent), at the pointer's velocity |
//! | a send | each other window that went (its family's, or a key's) flies from where it was drawn to its new tile, from still |
//! | each frame | the lift: its tile's map, moved by the pointer's way from the point the press held; then the flights, newest first, each on the way to where the frame's tile of its group draws it; a flight at its tile by then, of a window the mode's output no longer shows, or with no tile of its group lands |
//! | a press, the window under the pointer | a window it carries (lifted, or flying until the frame that lands it) is in no tile: the window its tile draws there is found (M8 R C4-4) |
//! | the mode closes | every flight lands; the mode's end takes them with it (a rebuild in a flight: the send stays applied, the flight goes) |
//!
//! A tile is a GROUP node of a mode drawn from thumbnails (the expo's path), the nearest of its
//! template and group in the frame; a mode over a group row has none (J-8442).

use koke_geom::{Homography, OutputPhysical, Point, Rect, Size};
use koke_time::{Clock as _, MonoTime};
use koke_ui::animate::Velocity;

use super::OpenDeclared;
use super::flight::{Corners, Flight, lifted};
use super::pointer::{Lift, Press};
use crate::app::State;
use crate::app::overview::declared::facts::{DrawPath, draw_path};
use crate::app::overview::declared::mode::{ItemId, View};
use crate::app::overview::declared::scene::Node;
use crate::app::overview::machine::Phase;
use crate::app::overview_draw::nodes::Carried;
use crate::input::OutputId;
use crate::wm::WindowId;
use crate::wm::groups::GroupId;

/// The nearest tile of `group` (of `template`, if one is given) in `open`'s frame evaluated
/// last.
fn tile(open: &OpenDeclared, template: Option<usize>, item: ItemId) -> Option<&Node> {
    draw_path(View::Group, open.mode.properties.source).filter(|&p| p == DrawPath::Expo)?;
    let frame = open.frame.as_ref()?;
    frame.draws().iter().rev().find(|node| {
        node.view == View::Group
            && template.is_none_or(|t| node.template == t)
            && node.item.map(|(_, id)| id) == Some(item)
    })
}

fn corners_of(
    map: &Homography<OutputPhysical, OutputPhysical>,
    rect: Rect<f64, OutputPhysical>,
) -> Option<Corners> {
    map.project(rect).ok().map(|quad| quad.corners())
}

impl OpenDeclared {
    /// Whether it draws window `id` on its own, out of its tile: lifted, or flying to its tile
    /// (until the frame drawn after the flight's end lands it), or drawn so by the frame drawn
    /// last (a flight landed since, for a newer one's room). Such a window is in no tile a press
    /// or the window under the pointer finds (M8 R C4-4, W1C-8).
    pub(super) fn carries(&self, id: WindowId) -> bool {
        self.flights.of(id).is_some()
            || matches!(self.press, Some(Press::Lifted(lift)) if lift.window == id)
            || self.carried.iter().any(|c| c.window == id)
    }
}

impl State {
    /// The pointer on `output`'s physical space, from its top left (past its edges too).
    fn pointer_on(&self, output: OutputId) -> Option<Point<f64, OutputPhysical>> {
        let frame = self.output_frame(output)?;
        let (at, origin, k) = (
            self.pointer_location(),
            frame.origin(),
            frame.scale().as_f64(),
        );
        Some(Point::new(
            (at.x() - f64::from(origin.x())) * k,
            (at.y() - f64::from(origin.y())) * k,
        ))
    }

    /// Window `id`'s frame on `output`'s physical space, if it is mapped on that output.
    fn window_on(&self, output: OutputId, id: WindowId) -> Option<Rect<f64, OutputPhysical>> {
        if !self.windows.is_mapped(id) || self.windows.output_of(id) != Some(output) {
            return None;
        }
        let frame = self.output_frame(output)?;
        let (r, origin, k) = (
            self.windows.rect(id)?,
            frame.origin(),
            frame.scale().as_f64(),
        );
        let size = Size::new(r.width() * k, r.height() * k).ok()?;
        Rect::new(
            Point::new(
                (r.left() - f64::from(origin.x())) * k,
                (r.top() - f64::from(origin.y())) * k,
            ),
            size,
        )
        .ok()
    }

    /// `lift`'s map in `open`'s frame evaluated last, with its tile: the point the press held
    /// under the pointer (the module's table).
    fn lift_drawn<'a>(
        &self,
        open: &'a OpenDeclared,
        lift: &Lift,
    ) -> Option<(Homography<OutputPhysical, OutputPhysical>, &'a Node)> {
        let node = tile(open, Some(lift.template), lift.from?)?;
        let rect = self.window_on(open.output, lift.window)?;
        let k = self.output_frame(open.output)?.scale().as_f64();
        let held = Point::new(rect.left() + lift.grab.0 * k, rect.top() + lift.grab.1 * k);
        let under = node.map.map(held).ok()?;
        let pointer = self.pointer_on(open.output)?;
        let map = lifted(
            &node.map,
            (pointer.x() - under.x(), pointer.y() - under.y()),
        );
        Some((map, node))
    }

    /// Where `lift`'s window is drawn now.
    pub(super) fn declared_lift_corners(&self, lift: &Lift) -> Option<Corners> {
        let open = self.overview.declared.as_ref()?;
        let (map, _) = self.lift_drawn(open, lift)?;
        corners_of(&map, self.window_on(open.output, lift.window)?)
    }

    /// Where `flight`'s window's tile draws it in `open`'s frame evaluated last, and the
    /// window's frame (before the map).
    fn flight_target<'a>(
        &self,
        open: &'a OpenDeclared,
        flight: &Flight,
    ) -> Option<(Corners, Rect<f64, OutputPhysical>, &'a Node)> {
        let id = flight.window();
        let rect = self.window_on(open.output, id)?;
        let group = self.windows.group(id)?;
        let node = tile(open, Some(flight.template()), ItemId::Group(group))?;
        Some((corners_of(&node.map, rect)?, rect, node))
    }

    /// Where the open mode draws window `id` now (lifted, flying or in its tile), with the
    /// template of its tile; none where it draws it on no tile's path.
    pub(super) fn declared_drawn_at(&self, id: WindowId) -> Option<(usize, Corners)> {
        let open = self.overview.declared.as_ref()?;
        if let Some(Press::Lifted(lift)) = open.press
            && lift.window == id
        {
            return Some((lift.template, self.declared_lift_corners(&lift)?));
        }
        if let Some(flight) = open.flights.of(id) {
            let (to, _, _) = self.flight_target(open, flight)?;
            return Some((flight.template(), flight.corners_at(&to, self.clock.now())));
        }
        let group: GroupId = self.windows.group(id)?;
        let node = tile(open, None, ItemId::Group(group))?;
        Some((
            node.template,
            corners_of(&node.map, self.window_on(open.output, id)?)?,
        ))
    }

    /// Window `id` flies from `from` to its tile of `template` as the frame evaluated last draws
    /// it, at `velocity` (output physical px a second); it lands at once when that tile is not
    /// drawn (the module's table).
    pub(super) fn declared_flies(
        &mut self,
        id: WindowId,
        template: usize,
        from: Corners,
        velocity: [f64; 2],
    ) {
        let now = self.clock.now();
        let Some(open) = &self.overview.declared else {
            return;
        };
        if !matches!(self.overview_phase(), Phase::Opening | Phase::Active) {
            // A send that follows closed the mode: what closes flies no more.
            return;
        }
        let flight = self.window_on(open.output, id).and_then(|rect| {
            let group = self.windows.group(id)?;
            let to = corners_of(&tile(open, Some(template), ItemId::Group(group))?.map, rect)?;
            Flight::new(id, template, from, to, velocity, now)
        });
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        match flight {
            Some(flight) => {
                if let Some(landed) = open.flights.start(flight) {
                    tracing::debug!(window = ?landed, "a fifth flight: the oldest lands");
                }
            }
            None => {
                open.flights.land(id);
            }
        }
        self.redraw_moved();
    }

    /// The pointer lifted window `id`: its flight lands, and the pointer's velocity is
    /// sampled from here.
    pub(super) fn declared_lift_starts(&mut self, id: WindowId) {
        if let Some(open) = &mut self.overview.declared {
            open.flights.land(id);
            open.lift_velocity = Velocity::new();
        }
    }

    /// The pointer that carries a window moved to `at` (global logical) at `now`.
    pub(super) fn declared_lift_moved(
        &mut self,
        at: Point<f64, koke_geom::GlobalLogical>,
        now: MonoTime,
    ) {
        if let Some(open) = &mut self.overview.declared {
            open.lift_velocity.push(now, [at.x(), at.y()]);
        }
        self.redraw_moved();
    }

    /// The pointer's velocity since the lift, on the mode's output's physical space (px a
    /// second).
    pub(super) fn declared_lift_velocity(&self) -> [f64; 2] {
        let Some(open) = &self.overview.declared else {
            return [0.0; 2];
        };
        let k = (self.output_frame(open.output)).map_or(1.0, |frame| frame.scale().as_f64());
        let [x, y] = open.lift_velocity.at(self.clock.now());
        [x * k, y * k]
    }

    /// What `open` draws on its own for the frame of `target`, nearest first: its lift, then
    /// its flights newest first; a flight at its tile by `target`, or that cannot be drawn,
    /// lands (the module's table).
    pub(super) fn declared_carried(
        &self,
        open: &mut OpenDeclared,
        target: MonoTime,
    ) -> Vec<Carried> {
        let mut carried = Vec::new();
        if let Some(Press::Lifted(lift)) = open.press
            && let Some((map, node)) = self.lift_drawn(open, &lift)
        {
            carried.push(Carried {
                window: lift.window,
                template: lift.template,
                map,
                clip: node.clip,
                tint: node.tint,
            });
        }
        open.flights.landed_by(target);
        let mut landing = Vec::new();
        for flight in open.flights.newest_first() {
            let drawn = self
                .flight_target(open, flight)
                .and_then(|(to, rect, node)| {
                    let map = flight.map_at(rect, &to, target)?;
                    Some(Carried {
                        window: flight.window(),
                        template: flight.template(),
                        map,
                        clip: node.clip,
                        tint: node.tint,
                    })
                });
            match drawn {
                Some(c) => carried.push(c),
                None => landing.push(flight.window()),
            }
        }
        for id in landing {
            tracing::debug!(window = ?id, "a flight with nothing to draw it on lands at once");
            open.flights.land(id);
        }
        carried
    }
}
