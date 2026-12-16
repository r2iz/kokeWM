// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan W1 (3 の 14; ADR-029 decision 18) in the nested loop: a window drawn in color
//! (a PQ surface, a `ColorSurfaceElement`) is answered as a plain one is: its frame callback
//! at the host's frame done, its presentation feedback presented, the buffer it showed
//! released once a new one replaces it and the GPU is done with it.

use koke_gpu::testing::GpuSlot;
use koke_time::Clock;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::Session;
use crate::app::clock::MonotonicClock;
use crate::app::color::surface_color_plan;
use crate::testkit::client::{FeedbackEvent, ParamsRequest, ShmContents};
use crate::testkit::fake_wl_host::HostScript;

const PERCEPTUAL: u32 = 0;

#[test]
fn a_window_in_color_is_answered_and_released_as_a_plain_one() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    let mut client = s.connect();
    let manager = client.bind_color_manager(2).expect("a manager");
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let description = client.create_from_params(creator).expect("a create");
    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    client
        .set_surface_description(color, description, PERCEPTUAL)
        .expect("a set");
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit in color");
    s.until(&mut client, "the window maps", |s, _| {
        s.app.runtime.state().windows().world().windows.len() == 1
    });
    let surface = {
        let windows = s.app.runtime.state().windows();
        let (_, record) = windows.iter().next().expect("the window");
        record
            .window()
            .toplevel()
            .expect("a toplevel")
            .wl_surface()
            .clone()
    };
    assert!(
        surface_color_plan(&surface)
            .is_some_and(|plan| plan.decode.is_some_and(|d| !d.is_identity())),
        "drawn in color"
    );

    client.request_frame(toplevel).expect("a frame request");
    let feedback = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback request");
    let drawn = client.shm_buffer(toplevel).expect("the buffer in color");
    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("a commit with the frame request");
    let replaced = drawn;
    let drawn = client.shm_buffer(toplevel).expect("the new buffer");
    s.until(&mut client, "the frame callback is done", |s, c| {
        if c.frames_done(toplevel) == 0 {
            s.host.script(HostScript::FrameDone);
        }
        c.frames_done(toplevel) >= 1
    });
    let time = MonotonicClock.now().since_origin();
    s.until(&mut client, "the feedback is told", |s, c| {
        // Each step tells the oldest commit's, as the host's presentation feedback does.
        s.host.script(HostScript::FrameDone);
        s.host.script(HostScript::PresentFeedback {
            time,
            refresh_ns: 16_666_667,
            seq: 1,
            flags: 0,
        });
        c.feedback_event(feedback).is_some()
    });
    assert!(
        matches!(
            client.feedback_event(feedback),
            Some(FeedbackEvent::Presented(_))
        ),
        "{:?}",
        client.feedback_event(feedback)
    );
    s.until(&mut client, "the replaced buffer is released", |_, c| {
        c.is_released(replaced)
    });

    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("another buffer replaces the one in color");
    s.until(&mut client, "the buffer in color is released", |s, c| {
        if !c.is_released(drawn) {
            s.host.script(HostScript::FrameDone);
        }
        c.is_released(drawn)
    });
    drop(client);
    s.end();
}
