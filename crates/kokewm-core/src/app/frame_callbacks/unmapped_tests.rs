// SPDX-License-Identifier: GPL-3.0-or-later
//! The held commits of a surface without content, against the headless fixture (GX-02,
//! judgment-log J-11938): a first buffer commit held for its time (wp_commit_timer_v1) or by
//! the fifo barrier a commit without a buffer set (wp_fifo_v1, which Mesa's WSI uses for
//! FIFO) applies at what paces the surface, the fallback for a window not shown yet, its
//! output for a layer surface; the frame callbacks of a surface without content wait for it,
//! and ask nothing of the fallback after its tick. The held commits of the surfaces below a
//! surface without content go too, a synchronized subsurface's held with its parent's first
//! buffer commit among them, and a fifo barrier there asks its output for the frame that
//! clears it (W6C-2); the presentation feedback of a commit that leaves a surface without
//! content is discarded (W6C-4). The clock is pinned (W6C-5).

use std::time::Duration;

use koke_time::{Clock, MonoTime};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{get_children, with_states};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::Asks;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::input::OutputId;
use crate::testkit::client::{
    ClientLayerSurface, ClientToplevel, FeedbackEvent, LayerSpec, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;

/// A frame of a 60 Hz output.
const FRAME_60: Duration = Duration::from_nanos(16_666_667);

fn now() -> MonoTime {
    MonotonicClock.now()
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

/// A client's toplevel with a fifo object and a commit timer, configured but without a
/// buffer: its initial commit made (setting a fifo barrier if `barrier`), its configure
/// received. The clock is pinned while the [`Pin`] lives.
fn configured_toplevel(barrier: bool) -> (Fixture, TestClient, ClientToplevel, WindowId, Pin) {
    let pin = Pin::at(MonotonicClock.now());
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.create_fifo(toplevel).expect("a fifo");
    client
        .create_commit_timer(toplevel)
        .expect("a commit timer");
    client
        .fifo(toplevel, barrier, false)
        .expect("fifo requests");
    client.commit(toplevel).expect("the initial commit");
    fixture
        .pump_until(&mut [&mut client], |_, clients| {
            clients[0].is_configured(toplevel)
        })
        .expect("configured");
    let windows = fixture.state().windows();
    let ids: Vec<WindowId> = windows.iter().map(|(id, _)| id).collect();
    let [id] = ids[..] else {
        panic!("one window: {ids:?}");
    };
    assert!(!fixture.state().is_mapped(id), "no buffer yet");
    (fixture, client, toplevel, id, pin)
}

/// A client's top panel with a fifo object and a commit timer, configured but without a
/// buffer. The clock is pinned while the [`Pin`] lives.
fn configured_layer() -> (Fixture, TestClient, ClientLayerSurface, Pin) {
    let pin = Pin::at(MonotonicClock.now());
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let layer = client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30))
        .expect("a layer surface");
    fixture
        .pump_until(&mut [&mut client], |_, clients| {
            clients[0].is_layer_configured(layer)
        })
        .expect("configured");
    client.create_fifo(layer).expect("a fifo");
    client.create_commit_timer(layer).expect("a commit timer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!layer_mapped(&fixture), "no buffer yet");
    (fixture, client, layer, pin)
}

/// A client's mapped window, the clock pinned while the [`Pin`] lives.
fn mapped_window() -> (Fixture, TestClient, ClientToplevel, WindowId, Pin) {
    let pin = Pin::at(MonotonicClock.now());
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let windows = fixture.state().windows();
    let ids: Vec<WindowId> = windows.iter().map(|(id, _)| id).collect();
    let [id] = ids[..] else {
        panic!("one window: {ids:?}");
    };
    (fixture, client, toplevel, id, pin)
}

/// The server's surface of window `id`.
fn window_surface(fixture: &Fixture, id: WindowId) -> WlSurface {
    fixture
        .state()
        .windows()
        .get(id)
        .and_then(|record| record.window().toplevel().map(|t| t.wl_surface().clone()))
        .expect("the window's surface")
}

/// The only subsurface of `surface`, on the server.
fn only_child(surface: &WlSurface) -> WlSurface {
    let children = get_children(surface);
    let [child] = &children[..] else {
        panic!("one subsurface: {children:?}");
    };
    child.clone()
}

/// Whether `surface` shows a buffer.
fn has_buffer(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
}

/// Whether the fixture's only layer surface has its buffer.
fn layer_mapped(fixture: &Fixture) -> bool {
    let roots = fixture.state().layer_roots();
    let [(_, root)] = &roots[..] else {
        panic!("one layer surface: {roots:?}");
    };
    with_renderer_surface_state(root, |state| state.buffer().is_some()).unwrap_or(false)
}

/// A frame of 60 Hz output `id` at `t`, and the client sees what it did.
fn frame(fixture: &mut Fixture, client: &mut TestClient, id: OutputId, t: MonoTime) {
    fixture
        .state_mut()
        .send_frame_callbacks(id, t, Some(FRAME_60));
    fixture.roundtrip(client).expect("a roundtrip");
}

/// The fallback's next tick, when it waits.
fn fallback_tick(fixture: &mut Fixture, client: &mut TestClient) {
    let deadline = fixture
        .state()
        .frame_callbacks_deadline()
        .expect("the fallback waits");
    fixture.state_mut().frame_callbacks_due(deadline);
    fixture.roundtrip(client).expect("a roundtrip");
}

/// A window's first buffer commit held for its time applies at the fallback's tick, no output
/// pacing a window not shown yet: the fallback lets go of the held commits of a surface
/// without content too (before, it walked the mapped surfaces alone, and the window never
/// mapped).
#[test]
fn a_first_buffer_commit_held_for_its_time_maps_at_the_fallbacks_tick() {
    let (mut fixture, mut client, toplevel, id, _pin) = configured_toplevel(false);
    client
        .set_commit_timestamp(toplevel, now().since_origin())
        .expect("a timestamp");
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("the first buffer commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!fixture.state().is_mapped(id), "held for its time");

    fallback_tick(&mut fixture, &mut client);
    assert!(
        fixture.state().is_mapped(id),
        "applied at the fallback's tick"
    );
}

/// A window's first buffer commit that waits for the fifo barrier its initial commit set
/// applies at once: the fallback's first tick, which that commit asked for, cleared the
/// barrier of content no output shows (no redraw latches it).
#[test]
fn a_first_buffer_commit_waiting_for_the_initial_commits_barrier_maps() {
    let (mut fixture, mut client, toplevel, id, _pin) = configured_toplevel(true);
    client.fifo(toplevel, false, true).expect("wait for it");
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("the first buffer commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        fixture.state().is_mapped(id),
        "the fallback's first tick cleared the barrier"
    );
}

/// A barrier set by a later commit without a buffer, the fallback having ticked less than a
/// second before, holds the first buffer commit that waits for it until the fallback's next
/// tick.
#[test]
fn a_first_buffer_commit_waiting_for_a_later_barrier_maps_at_the_fallbacks_tick() {
    let (mut fixture, mut client, toplevel, id, _pin) = configured_toplevel(true);
    client.fifo(toplevel, true, true).expect("fifo requests");
    client.commit(toplevel).expect("a commit without a buffer");
    client.fifo(toplevel, false, true).expect("wait for it");
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("the first buffer commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!fixture.state().is_mapped(id), "held by the second barrier");

    fallback_tick(&mut fixture, &mut client);
    assert!(
        fixture.state().is_mapped(id),
        "applied at the fallback's tick"
    );
}

/// A frame callback of a window without content waits for its content: the fallback's tick
/// does not answer it, nor waits for its next one; the window's output answers it once the
/// window shows.
#[test]
fn the_frame_callbacks_of_a_window_without_content_wait_for_it() {
    let (mut fixture, mut client, toplevel, id, _pin) = configured_toplevel(false);
    client.request_frame(toplevel).expect("a frame callback");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let later = after(now(), Duration::from_secs(2));
    fixture.state_mut().frame_callbacks_due(later);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.frames_done(toplevel), 0, "not answered");
    assert_eq!(
        fixture.state().frame_callbacks_deadline(),
        None,
        "the fallback waits for nothing"
    );

    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("the first buffer commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(fixture.state().is_mapped(id));
    let output = fixture.output_id();
    frame(&mut fixture, &mut client, output, after(later, FRAME_60));
    assert_eq!(client.frames_done(toplevel), 1, "answered once it shows");
}

/// A layer surface is paced by its output before it has a buffer: its first buffer commit
/// held for its time applies at that output's frame.
#[test]
fn a_layer_surfaces_first_buffer_commit_held_for_its_time_maps_at_its_outputs_frame() {
    let (mut fixture, mut client, layer, _pin) = configured_layer();
    let id = fixture.output_id();
    fixture.state_mut().take_redraw();
    let t = now();
    client
        .set_commit_timestamp(layer, t.since_origin())
        .expect("a timestamp");
    client
        .ack_layer_and_attach(layer)
        .expect("the first buffer commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!layer_mapped(&fixture), "held for its time");
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&id),
        "its output is asked for its frame"
    );

    frame(&mut fixture, &mut client, id, t);
    assert!(layer_mapped(&fixture), "applied at its output's frame");
}

/// A fifo barrier a layer surface's commit without a buffer set asks its output for its
/// frame, which clears it (no redraw latches it): the first buffer commit that waits for it
/// applies there.
#[test]
fn a_layer_surfaces_first_buffer_commit_waiting_for_a_barrier_maps_at_its_outputs_frame() {
    let (mut fixture, mut client, layer, _pin) = configured_layer();
    let id = fixture.output_id();
    fixture.state_mut().take_redraw();
    client.fifo(layer, true, false).expect("a barrier");
    client
        .commit_layer(layer)
        .expect("a commit without a buffer");
    client.fifo(layer, false, true).expect("wait for it");
    client
        .ack_layer_and_attach(layer)
        .expect("the first buffer commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!layer_mapped(&fixture), "held by the barrier");
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&id),
        "its output is asked for its frame"
    );

    frame(&mut fixture, &mut client, id, now());
    assert!(layer_mapped(&fixture), "applied at its output's frame");
}

/// A synchronized subsurface's commit held for its time, under a window not mapped yet, holds
/// the window's first buffer commit (Smithay applies a synchronized subsurface's commit with
/// its parent's): the fallback waits for that time and lets go of the held commit below the
/// surface without content at its tick, and both map (W6C-2).
#[test]
fn a_synchronized_subsurfaces_commit_held_for_its_time_maps_with_its_window_at_the_fallbacks_tick()
{
    let (mut fixture, mut client, toplevel, id, _pin) = configured_toplevel(false);
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .set_subsurface_sync(subsurface, true)
        .expect("synchronized");
    client
        .create_commit_timer(subsurface)
        .expect("a commit timer");
    client.commit(toplevel).expect("a commit without a buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let child = only_child(&window_surface(&fixture, id));
    client
        .set_commit_timestamp(subsurface, after(now(), FRAME_60).since_origin())
        .expect("a timestamp");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("its buffer, held for its time");
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("the first buffer commit, held with it");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!fixture.state().is_mapped(id), "held with the subsurface's");
    assert!(
        fixture.state().frame_callbacks_deadline().is_some(),
        "the fallback waits for the subsurface's time"
    );

    fallback_tick(&mut fixture, &mut client);
    assert!(
        fixture.state().is_mapped(id),
        "applied at the fallback's tick"
    );
    assert!(has_buffer(&child), "the subsurface's with it");
}

/// Below a mapped window's synchronized subsurface without content, a synchronized
/// subsurface's commit held for its time holds the window's commit: the window's output lets
/// go of it at its frame (W6C-2: before, the output walked no surface below one without
/// content, and the window's commits were held for ever).
#[test]
fn a_commit_held_for_its_time_below_a_subsurface_without_content_applies_at_its_outputs_frame() {
    let (mut fixture, mut client, toplevel, id, _pin) = mapped_window();
    let output = fixture.output_id();
    let empty = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .set_subsurface_sync(empty, true)
        .expect("synchronized");
    let inner = client
        .create_subsurface(empty, (0, 0))
        .expect("its subsurface");
    client
        .set_subsurface_sync(inner, true)
        .expect("synchronized");
    client.create_commit_timer(inner).expect("a commit timer");
    client
        .unmap_subsurface(empty)
        .expect("a commit without a buffer");
    client.commit(toplevel).expect("the window's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let empty_surface = only_child(&window_surface(&fixture, id));
    let inner_surface = only_child(&empty_surface);
    assert!(
        with_states(&empty_surface, super::is_unmapped),
        "no content"
    );
    assert_eq!(
        fixture.state().paced_output(&inner_surface),
        Some(output),
        "paced by the window's output"
    );
    fixture.state_mut().take_redraw();

    let t = now();
    client
        .set_commit_timestamp(inner, t.since_origin())
        .expect("a timestamp");
    client
        .attach_subsurface_shm(inner, ShmContents::Zero)
        .expect("its buffer, held for its time");
    client
        .unmap_subsurface(empty)
        .expect("its parent's commit, with it");
    client
        .commit(toplevel)
        .expect("the window's commit, held with them");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!has_buffer(&inner_surface), "held for its time");
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&output),
        "its output is asked for its frame"
    );

    frame(&mut fixture, &mut client, output, t);
    assert!(has_buffer(&inner_surface), "applied at its output's frame");
}

/// Below a mapped window's subsurface without content, a subsurface whose content set a fifo
/// barrier asks the window's output for the frame that clears it, as no redraw latches it
/// there; that frame clears it (W6C-2).
#[test]
fn a_barrier_below_a_subsurface_without_content_asks_its_output_for_the_frame_that_clears_it() {
    let (mut fixture, mut client, toplevel, id, _pin) = mapped_window();
    let output = fixture.output_id();
    let empty = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .unmap_subsurface(empty)
        .expect("a commit without a buffer");
    let inner = client
        .create_subsurface(empty, (0, 0))
        .expect("its subsurface");
    client.create_fifo(inner).expect("a fifo");
    client.commit(toplevel).expect("the window's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let empty_surface = only_child(&window_surface(&fixture, id));
    let inner_surface = only_child(&empty_surface);
    assert!(
        with_states(&empty_surface, super::is_unmapped),
        "no content"
    );
    assert_eq!(
        fixture.state().paced_output(&inner_surface),
        Some(output),
        "paced by the window's output"
    );
    fixture.state_mut().take_redraw();

    client.fifo(inner, true, false).expect("a barrier");
    client
        .attach_subsurface_shm(inner, ShmContents::Zero)
        .expect("its content, with the barrier");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(has_buffer(&inner_surface), "applied at once");
    assert!(
        with_states(&inner_surface, Asks::of).barrier,
        "its barrier waits"
    );
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&output),
        "its output is asked for the frame that clears it"
    );

    frame(&mut fixture, &mut client, output, now());
    assert!(
        !with_states(&inner_surface, Asks::of).barrier,
        "cleared at its output's frame"
    );
}

/// The presentation feedback of a commit that leaves a window without content is discarded at
/// once: no output shows it (W6C-4: before, it waited, and Smithay kept it for the first
/// buffer commit that asked for no feedback of its own, which presented it). That of the
/// first buffer commit waits for its frame.
#[test]
fn the_feedback_of_a_commit_without_content_is_discarded() {
    let (mut fixture, mut client, toplevel, id, _pin) = configured_toplevel(false);
    let without = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    client.commit(toplevel).expect("a commit without a buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.feedback_event(without),
        Some(&FeedbackEvent::Discarded),
        "no output shows it"
    );

    let first = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("the first buffer commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(fixture.state().is_mapped(id));
    assert_eq!(
        client.feedback_event(first),
        None,
        "it waits for the frame that shows it"
    );
}
