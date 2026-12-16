// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: m5a-plan 4.5's scenarios of the holds of real client buffers, as far as the holds'
//! side writes them with fake flips and events (the presenter's side is D1 and D3's): in
//! each, a client's buffer is released only after the evidence that retires its holds and
//! after every other user (the GPU's frames, another output) is done. The numbers are 4.5's.
//! Scenarios 5 and 9 (release points) need a render node (`gpu-tests`); 2, 3 and 8 on the
//! presenter's side are D3's.

use koke_resource::census::Census;
use koke_resource::retire::{CompletionSource as _, GpuPoint, ManualCompletion};
use smithay::backend::renderer::utils::{Buffer, with_renderer_surface_state};

use super::{HoldState, ScanoutHolds, ScanoutPlane, ScanoutRetirement, f};
use crate::app::census_keys::SCANOUT_HOLDS;
use crate::app::in_flight::ClientBuffersInFlight;
use crate::testkit::client::{ClientToplevel, ShmBufferId, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;

/// A mapped toplevel whose shm buffers a fake output scans out.
struct Scanout {
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    census: Census,
    holds: ScanoutHolds,
}

impl Scanout {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
            .expect("a mapped toplevel");
        let census = fixture.state().census().clone();
        let holds = ScanoutHolds::new(&census);
        Self {
            fixture,
            client,
            toplevel,
            census,
            holds,
        }
    }

    /// The client's buffer the surface shows now, and Smithay's copy of it.
    fn shown(&self) -> (ShmBufferId, Buffer) {
        let id = self.client.shm_buffer(self.toplevel).expect("a buffer");
        let (_, record) = self
            .fixture
            .state()
            .windows()
            .iter()
            .next()
            .expect("the toplevel");
        let toplevel = record.window().toplevel().expect("a Wayland toplevel");
        let buffer = with_renderer_surface_state(toplevel.wl_surface(), |s| s.buffer().cloned())
            .flatten()
            .expect("the committed buffer");
        (id, buffer)
    }

    /// The client commits a new buffer, which replaces the one shown.
    fn commit_next(&mut self) {
        self.client
            .attach_shm(self.toplevel, ShmContents::Zero)
            .expect("a new buffer");
        self.sync();
    }

    /// Delivers what the compositor sent (a release among it).
    fn sync(&mut self) {
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    fn released(&mut self, buffer: ShmBufferId) -> bool {
        self.sync();
        self.client.is_released(buffer)
    }

    /// A frame `id` whose primary plane scans out `buffer`, queued and flipped.
    fn scan_out(&mut self, id: u64, buffer: &Buffer) {
        self.holds
            .drawn(vec![(ScanoutPlane::Primary, buffer.clone())]);
        self.holds.queued(f(id));
        self.holds.flipped(f(id));
    }

    /// A composited frame `id` (no plane takes a client buffer), queued and flipped.
    fn composite(&mut self, id: u64) -> super::Settled {
        self.holds.drawn(Vec::new());
        self.holds.queued(f(id));
        self.holds.flipped(f(id))
    }

    fn held(&self) -> u64 {
        self.census.snapshot().count(SCANOUT_HOLDS)
    }
}

/// (1) A fullscreen client commits its next buffer and wants the one scanned out back at
/// once: it gets it only once the flip of the frame that replaced it is seen.
#[test]
fn a_replaced_buffer_is_released_only_after_the_replacing_flip() {
    let mut s = Scanout::new();
    let (a_id, a) = s.shown();
    s.scan_out(1, &a);
    drop(a);

    s.commit_next();
    assert!(!s.released(a_id), "a is on screen");
    let (b_id, b) = s.shown();
    s.holds.drawn(vec![(ScanoutPlane::Primary, b.clone())]);
    s.holds.queued(f(2));
    assert!(!s.released(a_id), "the flip to b is not seen yet");

    let settled = s.holds.flipped(f(2));
    assert_eq!(settled.evidence, Some(ScanoutRetirement::ReplacedBy(f(2))));
    assert!(s.released(a_id), "released on the flip");
    assert!(!s.released(b_id), "b is on screen");
    assert_eq!(s.held(), 1);
}

/// (2) on the holds' side: from scanout to composition. The composited frame's flip retires
/// the hold.
#[test]
fn a_composited_frame_retires_the_scanout() {
    let mut s = Scanout::new();
    let (a_id, a) = s.shown();
    s.scan_out(1, &a);
    drop(a);
    s.commit_next();

    s.holds.queued(f(2));
    assert!(
        !s.released(a_id),
        "the flip to the composited frame is not seen"
    );
    s.holds.flipped(f(2));
    assert!(s.released(a_id));
    assert_eq!(s.held(), 0);
}

/// (3) on the holds' side: from composition to scanout. The GPU finishing the composited
/// frame does not release the buffer now on screen.
#[test]
fn a_buffer_scanned_out_after_its_composition_stays_held_after_the_gpu() {
    let mut s = Scanout::new();
    let (a_id, a) = s.shown();
    let mut in_flight = ClientBuffersInFlight::new(&s.census);
    in_flight.hold(GpuPoint::new(1), vec![a.clone()]);
    s.scan_out(2, &a);
    drop(a);
    s.commit_next();

    let gpu = ManualCompletion::new();
    gpu.advance_to(GpuPoint::new(1));
    in_flight.release_completed(gpu.completed());
    assert!(!s.released(a_id), "a is on screen");

    s.composite(3);
    assert!(s.released(a_id));
}

/// (4) A refused queue and an abandoned flip: the frame that never reached KMS lets go of
/// its hold at once (the surface still shows its buffer), and what may be on screen is kept
/// until the next flip.
#[test]
fn a_refused_queue_and_an_abandoned_flip_keep_what_may_show() {
    let mut s = Scanout::new();
    let (a_id, a) = s.shown();
    s.scan_out(1, &a);
    drop(a);
    s.commit_next();
    let (b_id, b) = s.shown();

    s.holds.drawn(vec![(ScanoutPlane::Primary, b.clone())]);
    let refused = s.holds.not_queued();
    assert_eq!(refused.unsent, 1);
    assert!(!s.released(a_id), "a is still on screen");

    s.holds.drawn(vec![(ScanoutPlane::Primary, b.clone())]);
    s.holds.queued(f(2));
    s.holds.flip_abandoned();
    drop(b);
    s.commit_next();
    assert!(!s.released(a_id), "a may still show");
    assert!(!s.released(b_id), "b may show");
    assert_eq!(s.holds.flipped(f(2)), super::Settled::default(), "late");
    assert!(!s.released(b_id), "a late event is no evidence");

    s.composite(3);
    assert!(s.released(a_id));
    assert!(s.released(b_id));
}

/// (6) A device rebuild lets go of the lost device's frames (the quiesce proved them done)
/// but not of the holds, which are KMS's side; `LostUnproven` lets go of nothing at all.
#[test]
fn a_rebuild_keeps_the_scanout_holds() {
    let mut s = Scanout::new();
    let (a_id, a) = s.shown();
    let mut in_flight = ClientBuffersInFlight::new(&s.census);
    in_flight.hold(GpuPoint::new(1), vec![a.clone()]);
    s.scan_out(1, &a);
    drop(a);
    s.commit_next();

    in_flight.drop_all_holds();
    assert!(!s.released(a_id), "a is on screen through the rebuild");
    assert_eq!(s.held(), 1);

    s.composite(2);
    assert!(s.released(a_id));
}

/// (7) The same buffer scanned out on one output and composited on another: released once
/// both are done, in either order.
#[test]
fn a_buffer_on_two_outputs_is_released_after_both() {
    for flip_first in [true, false] {
        let mut s = Scanout::new();
        let (a_id, a) = s.shown();
        let mut other = ClientBuffersInFlight::new(&s.census);
        other.hold(GpuPoint::new(1), vec![a.clone()]);
        s.scan_out(1, &a);
        drop(a);
        s.commit_next();
        let gpu = ManualCompletion::new();

        if flip_first {
            s.composite(2);
            assert!(!s.released(a_id), "the other output's frame may read a");
            gpu.advance_to(GpuPoint::new(1));
            other.release_completed(gpu.completed());
        } else {
            gpu.advance_to(GpuPoint::new(1));
            other.release_completed(gpu.completed());
            assert!(!s.released(a_id), "a is on screen");
            s.composite(2);
        }
        assert!(s.released(a_id), "flip first: {flip_first}");
    }
}

/// (10) The surface destroyed and its client gone while its buffer is on screen: the hold
/// keeps its copy until the flip, then the census comes back.
#[test]
fn a_client_gone_while_scanned_out_is_let_go_of_on_the_flip() {
    let mut s = Scanout::new();
    let (_, a) = s.shown();
    s.scan_out(1, &a);
    drop(a);
    let Scanout {
        mut fixture,
        client,
        mut holds,
        census,
        ..
    } = s;
    fixture.disconnect(client).expect("disconnected");
    assert_eq!(census.snapshot().count(SCANOUT_HOLDS), 1, "held through it");

    holds.queued(f(2));
    holds.flipped(f(2));
    assert!(holds.is_empty());
    assert_eq!(census.snapshot().count(SCANOUT_HOLDS), 0);
}

/// (11) From an overlay to composition: the flip of the composited frame retires the overlay's
/// hold while the GPU still reads the buffer for that frame; released once it is done.
#[test]
fn an_overlay_composited_again_is_released_after_the_gpu() {
    let mut s = Scanout::new();
    let (a_id, a) = s.shown();
    s.holds.drawn(vec![(ScanoutPlane::Overlay, a.clone())]);
    s.holds.queued(f(1));
    s.holds.flipped(f(1));
    let mut in_flight = ClientBuffersInFlight::new(&s.census);
    in_flight.hold(GpuPoint::new(1), vec![a.clone()]);
    drop(a);
    s.commit_next();

    s.composite(2);
    assert!(!s.released(a_id), "the GPU still reads a");
    let gpu = ManualCompletion::new();
    gpu.advance_to(GpuPoint::new(1));
    in_flight.release_completed(gpu.completed());
    assert!(s.released(a_id));
}

/// (12) DPMS off: the turn-off retires every hold (census 0); the buffer is released.
#[test]
fn turning_the_crtc_off_retires_every_hold() {
    let mut s = Scanout::new();
    let (a_id, a) = s.shown();
    s.scan_out(1, &a);
    drop(a);
    s.commit_next();

    let settled = s.holds.disabled();
    assert_eq!(settled.evidence, Some(ScanoutRetirement::Disabled));
    assert!(s.released(a_id));
    assert_eq!(s.held(), 0);
}

/// (13) The output let go but its turn-off refused: the holds stay until the next
/// configuration's commit sets the CRTC anew.
#[test]
fn a_refused_turn_off_keeps_the_holds_until_the_next_configuration() {
    let mut s = Scanout::new();
    let (a_id, a) = s.shown();
    s.scan_out(1, &a);
    s.holds.drawn(vec![(ScanoutPlane::Primary, a.clone())]);
    s.holds.queued(f(2));
    drop(a);
    s.commit_next();

    s.holds.disable_unproven();
    assert_eq!(
        s.holds
            .holds()
            .map(|(_, state, _)| state)
            .collect::<Vec<_>>(),
        [HoldState::OnScreen(f(1)), HoldState::Unknown(f(2))]
    );
    assert!(!s.released(a_id), "KMS may still show a");

    s.holds.disabled();
    assert!(s.released(a_id));
    assert_eq!(s.held(), 0);
}

#[cfg(feature = "gpu-tests")]
mod release_points;
