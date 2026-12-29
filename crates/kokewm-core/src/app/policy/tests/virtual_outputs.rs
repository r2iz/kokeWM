// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: what a host's `Place` does over a virtual output (ADR-051): the coordinates alone take no
//! window there, whenever they come, and the host hears where the window is.

use koke_policy::contract::Rect as WireRect;

use super::*;
use crate::app::virtual_outputs::{VirtualId, mode};
use crate::input::OutputId;
use crate::wm::Desk;

impl Hosted {
    /// A virtual output of 1280x720 comes.
    fn share(&mut self) -> (VirtualId, OutputId) {
        let mode = mode(1280, 720, 60).expect("a mode");
        let of = (self.fixture.state_mut())
            .want_virtual_output(mode)
            .expect("room");
        let ids = self.fixture.follow_virtual_outputs();
        (of, *ids.last().expect("an output"))
    }

    fn end_share(&mut self, of: VirtualId) {
        self.fixture.state_mut().drop_virtual_output(of);
        self.fixture.follow_virtual_outputs();
    }

    /// A rectangle the size of the fixture's windows, inside output `on`.
    fn inside(&self, on: OutputId) -> WireRect {
        let frame = self.fixture.state().output_frame(on).expect("an output");
        let area = frame.logical_rect().to_f64();
        WireRect {
            x: area.left() + 100.0,
            y: area.top() + 50.0,
            width: 64.0,
            height: 48.0,
        }
    }

    /// The whole world, as kokeWM tells it when the host asks.
    fn world(&mut self) -> World {
        self.host.pending();
        self.host.send(FromPolicy::Resync);
        assert!(self.readable());
        let told = self.host.pending();
        let world = told.into_iter().find_map(|msg| match msg {
            ToPolicy::FullState(world) => Some(world),
            _ => None,
        });
        world.expect("the whole world")
    }
}

fn place(id: WindowId, rect: WireRect) -> Command {
    Command::Place {
        id: bridge::policy_window(id),
        rect,
        transition: None,
    }
}

/// A host that sends its window over a virtual output finds it on the monitor in the world, and
/// asking for the same again changes nothing: there is nothing for the two to go on about.
#[test]
fn a_place_over_a_virtual_output_settles_on_the_monitor() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 200.0, 100.0);
    let window = hosted.corners()[0].0;
    let monitor = hosted.fixture.output_id();
    let (_, made) = hosted.share();
    let there = hosted.inside(made);

    hosted.send(vec![place(window, there)]);
    let world = hosted.world();
    let told = &world.windows[0];
    let rect = hosted.fixture.state().windows().rect(window);
    let rect = rect.expect("placed");
    let on = hosted.fixture.state().output_frame(monitor);
    let on = on.expect("the monitor").logical_rect().to_f64();
    assert!(on.contains_point(rect.origin()), "{rect:?}");
    assert_eq!((told.rect.x, told.rect.y), (rect.left(), rect.top()));
    assert_eq!(told.output, Some(bridge::policy_output(monitor)));
    let windows = hosted.fixture.state().windows();
    assert_eq!(windows.desk(window), Desk::Monitors);

    for _ in 0..3 {
        hosted.send(vec![place(window, there)]);
        assert_eq!(hosted.host.pending(), [], "nothing to answer");
        assert_eq!(hosted.corners(), [(window, rect.origin())]);
    }
    let again = hosted.world();
    assert_eq!(again.windows, world.windows);
}

/// What the host sent for a share that ended before kokeWM read it is not in the next share,
/// though that lies in the same place: neither a window it moved there, nor a dialog it placed.
#[test]
fn a_late_place_is_in_no_later_virtual_output() {
    let mut hosted = Hosted::tier2();
    let mut client = hosted.fixture.connect().expect("a client");
    let parent = hosted.map_placed(&mut client, 200.0, 100.0);
    let window = hosted.corners()[0].0;
    let monitor = hosted.fixture.output_id();
    let (first, made) = hosted.share();
    let there = hosted.inside(made);
    let state = hosted.fixture.state_mut();
    state
        .send_window(window, None, Some("VIRTUAL-1"))
        .expect("sent");
    let dialog = client.create_toplevel().expect("a toplevel");
    client.set_parent(dialog, parent).expect("a request");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let request = hosted.request();

    // The host wrote both before it heard of the end.
    hosted
        .host
        .send(FromPolicy::Commands(vec![place(window, there)]));
    hosted.host.send(FromPolicy::Answer(Answer {
        seq: request.seq,
        reply: placed(there.x + 10.0, there.y + 10.0),
        along: Vec::new(),
    }));
    hosted.end_share(first);
    let (_, next) = hosted.share();
    let same = hosted.inside(next);
    assert_eq!((same.x, same.y), (there.x, there.y), "the same place");
    assert!(hosted.readable());
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    client.ack_configure_and_attach(dialog).expect("attached");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");

    let windows = hosted.fixture.state().windows();
    let on: Vec<_> = (hosted.corners().iter())
        .map(|(id, _)| (windows.desk(*id), windows.output_of(*id)))
        .collect();
    assert_eq!(on, [(Desk::Monitors, Some(monitor)); 2]);
}
