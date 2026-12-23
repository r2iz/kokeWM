// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (W8 B8, judgment-log J-11437; feature `gpu-tests`, run through `scripts/check-gpu.sh`):
//! a rounded window's corner springing under a pointer that does not move, through the
//! frames the runtime prepares and presents on the GPU. Every frame's preparation and present
//! goes through the input clips' path (`State::adopt_input_clips`): the client loses the
//! pointer once, right after the present of the first frame that cuts its corner's pixel, and
//! never at a frame only prepared; the decoration then has the hover there.

use std::time::Duration;

use koke_geom::{Point, Scale120};
use koke_policy::contract::ui::{UiAnimation, UiCase, UiMask, UiRole, UiSpring, UiStyle};
use koke_policy::contract::{
    Answer, Command, DecorationMode as PolicyDecoration, FromPolicy, ManageReply, Reply,
    RequestKind, ToPolicy, WindowState,
};
use koke_time::{Clock as _, MonoTime};

use super::declare;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::policy::bridge;
use crate::app::ui::test_support::bar;
use crate::elements::layer::client_geometry;
use crate::elements::scene::tree_origin_at;
use crate::testkit::client::{ClientSurface, DecorationMode, SeatEvent, ShmContents};
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::gpu_fixture::GpuFixture;

/// The output's mode (physical px, scale 1).
const OUTPUT: (i32, i32) = (480, 320);

/// A window whose frame (a 30 px bar over its client, the whole of it a resize band) has
/// square corners, and corners of 16 once maximized, springing between them (critically
/// damped, a response of 1 s).
fn springing() -> koke_policy::contract::ui::UiDecoration {
    let mut decoration = bar(30);
    decoration.insets_cases.clear();
    decoration.root.children[0].present = None;
    decoration.root.role = Some(UiRole::ResizeEdge);
    decoration.root.style.as_mut().unwrap().corner_radius = Some(0.0);
    decoration.root.cases.push(UiCase {
        when: UiMask::of([1]),
        style: UiStyle {
            corner_radius: Some(16.0),
            ..UiStyle::default()
        },
    });
    decoration.root.animation = Some(UiAnimation::Spring(UiSpring {
        response: 1.0,
        damping_fraction: 1.0,
    }));
    decoration
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

/// A maximized window's corner rounds from square to 16 under a still pointer on the
/// client's lower-left pixel: frames 25 ms apart over the spring, each first prepared alone
/// (the client keeps what it had), then presented. The client is left once, after the
/// present of the frame that cuts the pixel (the radius past about 1.7 px), and not entered
/// again; the frame's resize band is hovered there from then on.
#[test]
fn a_corner_that_rounds_under_a_still_pointer_takes_it_once_after_the_frame_that_cuts_it() {
    let mut gpu = GpuFixture::new(
        "a_corner_that_rounds_under_a_still_pointer_takes_it_once_after_the_frame_that_cuts_it",
    );
    gpu.set_output(OUTPUT.0, OUTPUT.1, Scale120::ONE);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);

    let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
    let conn = gpu
        .fixture()
        .state_mut()
        .connect_policy(ours)
        .expect("connected");
    host.hello_in(3);
    assert!(gpu.fixture().state_mut().policy_readable(conn));
    let _welcome = host.pending();
    host.send(FromPolicy::Commands(vec![declare(1, 1, springing())]));
    assert!(gpu.fixture().state_mut().policy_readable(conn));
    gpu.fixture().settle(&mut []).expect("settled");

    let mut client = gpu.fixture().connect().expect("a client");
    let top = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(top, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(top).expect("the initial commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let request = loop {
        match host.recv() {
            Some(ToPolicy::Request(request)) => break request,
            Some(_) => {}
            None => panic!("no request came"),
        }
    };
    assert!(matches!(request.kind, RequestKind::Manage { .. }));
    host.send(FromPolicy::Answer(Answer {
        seq: request.seq,
        reply: Reply::Manage(ManageReply {
            x: 0.0,
            y: 0.0,
            size: None,
            state: WindowState::Normal,
            focus: true,
            decoration: PolicyDecoration::Server,
            open: None,
            group: None,
            tiled: koke_policy::contract::TiledEdges::NONE,
        }),
        along: Vec::new(),
    }));
    assert!(gpu.fixture().state_mut().policy_readable(conn));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            top,
            ShmContents::White {
                width: 64,
                height: 48,
            },
        )
        .expect("mapped");
    gpu.fixture().settle(&mut [&mut client]).expect("settled");
    let id = gpu.fixture().state().windows().focus().expect("the window");

    host.send(FromPolicy::Commands(vec![Command::SetState {
        id: bridge::policy_window(id),
        state: WindowState::Maximized,
        transition: None,
    }]));
    assert!(gpu.fixture().state_mut().policy_readable(conn));
    gpu.fixture().settle(&mut [&mut client]).expect("settled");
    let size = client.configures(top).last().expect("a configure").1.size;
    client
        .ack_configure_and_attach_shm(
            top,
            ShmContents::White {
                width: size.0,
                height: size.1,
            },
        )
        .expect("maximized");
    gpu.fixture().settle(&mut [&mut client]).expect("settled");

    let output = gpu.fixture().output_id();
    let state = gpu.fixture().state();
    let out = state.output_frame(output).expect("the output");
    let window = state
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .clone();
    let loc = state.geometry_corner(&window, state.windows.shown_at(id).expect("shown"));
    let tree = tree_origin_at(&window, loc, &out).expect("placed");
    let rect = client_geometry(&window, tree, out.scale()).expect("its client");
    let corner = out.physical_to_global(Point::new(rect.loc.x, rect.loc.y + rect.size.h - 1));
    gpu.fixture().pointer_at(corner.x() + 0.5, corner.y() + 0.5);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let on_client = |c: &crate::testkit::client::TestClient| matches!(c.pointer_focus(), Some(ClientSurface::Toplevel(t)) if t == top);
    assert!(
        on_client(&client),
        "the square corner's pixel is the client's"
    );
    client.take_seat_events();

    let mut left_at = None;
    for step in 1..=40u32 {
        let target = after(t0, Duration::from_millis(25) * step);
        pin.set(target);
        let before = client.pointer_focus();
        let _prepared = gpu.prepared_scene_at(target);
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            client.pointer_focus(),
            before,
            "step {step}: a frame only prepared changes nothing"
        );
        assert!(gpu.present_at(target), "step {step}: a frame");
        // The fake host has consumed this frame. The next animation step
        // must not depend on the number of slots in the host swapchain.
        gpu.release_host_buffers();
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        let leaves = client
            .seat_events()
            .iter()
            .filter(|e| matches!(e, SeatEvent::PointerLeave { .. }))
            .count();
        match (leaves, left_at) {
            (0, None) => assert!(on_client(&client), "step {step}: still the client's"),
            (1, None) => left_at = Some(step),
            (1, Some(_)) => {}
            _ => panic!("step {step}: left {leaves} times"),
        }
        if left_at.is_some() {
            assert!(
                client.pointer_focus().is_none(),
                "step {step}: never the client's again"
            );
        }
    }
    let left_at = left_at.expect("the spring cut the corner's pixel");
    assert!(
        left_at > 1,
        "the first frame is near square: left at {left_at}"
    );
    assert!(
        !gpu.fixture().state().decoration_hovered(id).is_empty(),
        "the frame's band is hovered there"
    );

    drop(pin);
    client.destroy_toplevel(top).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    drop(host);
    gpu.settle();
    gpu.finish();
}
