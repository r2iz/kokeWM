// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m5a-plan X0): the table of m5a-tables 5.3 (1), row by row, and the order the deferred
//! operations come back in.

use super::*;

const A: u32 = 151;
const B: u32 = 269;
const C: u32 = 387;

fn present(crtc: u32) -> KmsOp {
    KmsOp::Present { crtc }
}

fn vrr(order: &KmsOrder, crtc: u32, on: bool) -> KmsOp {
    KmsOp::TryVrr {
        crtc,
        on,
        generation: order.generation(),
    }
}

fn color(crtc: u32) -> KmsOp {
    KmsOp::SwitchColor { crtc }
}

fn off(crtc: u32) -> KmsOp {
    KmsOp::TurnOff { crtc }
}

fn configure(order: &KmsOrder) -> KmsOp {
    KmsOp::Configure {
        generation: order.generation(),
    }
}

/// Every operation handed back now, in order.
fn drained(order: &mut KmsOrder) -> Vec<Ready> {
    std::iter::from_fn(|| order.next_ready())
        .take(100)
        .collect()
}

#[test]
fn operations_on_an_idle_device_run_at_once() {
    let mut order = KmsOrder::new();

    for op in [present(A), vrr(&order, A, true), color(B), off(C)] {
        assert_eq!(order.request(op), Admission::Run, "{op:?}");
    }
    assert_eq!(order.request(configure(&order)), Admission::Run);
    order.configured(false);
    assert!(drained(&mut order).is_empty());
}

/// A pending flip turns its CRTC's present away and defers its other operations, in the
/// order asked, to after the flip; other CRTCs go on.
#[test]
fn a_pending_flip_defers_its_crtcs_operations_to_after_it() {
    let mut order = KmsOrder::new();
    order.flip_queued(A);
    let try_on = vrr(&order, A, true);

    assert_eq!(order.request(present(A)), Admission::FlipPending);
    assert_eq!(order.request(color(A)), Admission::Deferred);
    assert_eq!(order.request(try_on), Admission::Deferred);
    assert_eq!(order.request(off(A)), Admission::Deferred);
    assert_eq!(order.request(color(B)), Admission::Run);
    assert_eq!(order.request(present(B)), Admission::Run);
    assert!(drained(&mut order).is_empty(), "the flip is pending");

    order.flip_done(A);

    assert_eq!(
        drained(&mut order),
        [Ready::Run(color(A)), Ready::Run(try_on), Ready::Run(off(A))]
    );
}

/// After the flip, a present waits behind the operations deferred before it on its CRTC.
#[test]
fn a_present_waits_behind_the_operations_deferred_before_it() {
    let mut order = KmsOrder::new();
    order.flip_queued(A);
    order.request(color(A));
    order.flip_done(A);

    assert_eq!(order.request(present(A)), Admission::Deferred);
    assert_eq!(
        drained(&mut order),
        [Ready::Run(color(A)), Ready::Run(present(A))]
    );
    assert_eq!(order.request(present(A)), Admission::Run);
}

/// A configuration waits until no CRTC has a flip pending, and holds the device from its
/// request to the end of its turn: the presents asked meanwhile come back after it, so the
/// flips drain and nothing runs between its TEST and its apply.
#[test]
fn a_configuration_waits_for_every_flip_and_holds_the_device() {
    let mut order = KmsOrder::new();
    order.flip_queued(A);
    order.flip_queued(B);
    let config = configure(&order);

    assert_eq!(order.request(config), Admission::Deferred);
    assert_eq!(order.request(present(C)), Admission::Deferred, "held");
    order.flip_done(A);
    assert!(drained(&mut order).is_empty(), "B's flip is pending");
    order.flip_done(B);
    assert_eq!(drained(&mut order), [Ready::Run(config)]);

    assert_eq!(order.request(present(A)), Admission::Deferred, "the turn");
    assert_eq!(order.request(vrr(&order, B, true)), Admission::Deferred);
    assert!(drained(&mut order).is_empty(), "the turn holds the device");
    order.configured(true);

    let ready = drained(&mut order);
    assert_eq!(
        &ready[..2],
        [Ready::Run(present(C)), Ready::Run(present(A))]
    );
    assert!(
        matches!(ready[2], Ready::Stale(KmsOp::TryVrr { crtc: B, .. })),
        "the apply made the try stale: {ready:?}"
    );
}

/// A configuration asked behind deferred operations comes after them (each handed back has
/// run by the time the next is asked for); a color switch done before it makes it stale.
#[test]
fn a_configuration_comes_after_the_operations_deferred_before_it() {
    let mut order = KmsOrder::new();
    order.flip_queued(A);
    order.request(off(A));
    let config = configure(&order);
    assert_eq!(order.request(config), Admission::Deferred);
    order.flip_done(A);
    assert_eq!(
        drained(&mut order),
        [Ready::Run(off(A)), Ready::Run(config)]
    );
    order.configured(false);

    order.flip_queued(A);
    order.request(color(A));
    let config = configure(&order);
    order.request(config);
    order.flip_done(A);
    assert_eq!(order.next_ready(), Some(Ready::Run(color(A))));
    order.color_changed();
    assert_eq!(drained(&mut order), [Ready::Stale(config)]);
}

/// The generation goes on with each hotplug, pause, activation, color switch done and
/// configuration applied, and not with a configuration only tested.
#[test]
fn the_generation_goes_on_with_what_changes_the_device() {
    let mut order = KmsOrder::new();
    let mut seen = vec![order.generation()];
    let steps: [fn(&mut KmsOrder); 5] = [
        KmsOrder::hotplugged,
        KmsOrder::paused,
        KmsOrder::activated,
        KmsOrder::color_changed,
        |order| {
            order.request(KmsOp::Configure {
                generation: order.generation(),
            });
            order.configured(true);
        },
    ];
    for step in steps {
        step(&mut order);
        assert!(!seen.contains(&order.generation()), "{seen:?}");
        seen.push(order.generation());
    }
    let before = order.generation();
    order.request(configure(&order));
    order.configured(false);
    assert_eq!(order.generation(), before, "only tested");
}

/// A VRR try or a configuration prepared before a hotplug is stale, at its request and when
/// it comes back.
#[test]
fn an_operation_prepared_in_an_older_generation_is_stale() {
    let mut order = KmsOrder::new();
    let old_try = vrr(&order, A, true);
    let old_config = configure(&order);
    order.hotplugged();
    assert_eq!(order.request(old_try), Admission::Stale);
    assert_eq!(order.request(old_config), Admission::Stale);

    order.flip_queued(A);
    let waiting = vrr(&order, A, true);
    assert_eq!(order.request(waiting), Admission::Deferred);
    order.hotplugged();
    assert_eq!(
        drained(&mut order),
        [Ready::Stale(waiting)],
        "before the flip"
    );
}

/// While the device is inactive only VRR tries are kept; they come back stale after the
/// activation (it moved the generation on) and run when asked again.
#[test]
fn an_inactive_device_keeps_only_vrr_tries() {
    let mut order = KmsOrder::new();
    order.paused();

    for op in [present(A), color(A), off(A), configure(&order)] {
        assert_eq!(order.request(op), Admission::Inactive, "{op:?}");
    }
    let during_pause = vrr(&order, A, true);
    assert_eq!(order.request(during_pause), Admission::Deferred);
    assert!(drained(&mut order).is_empty(), "paused");
    order.activated();

    assert_eq!(drained(&mut order), [Ready::Stale(during_pause)]);
    assert_eq!(order.request(vrr(&order, A, true)), Admission::Run);
}

/// Asking for the same operation twice keeps one; a newer VRR try on a CRTC replaces the
/// one waiting there.
#[test]
fn a_repeated_request_is_kept_once() {
    let mut order = KmsOrder::new();
    order.flip_queued(A);
    order.request(configure(&order));
    order.request(present(B));
    order.request(present(B));
    order.request(vrr(&order, B, true));
    let latest = vrr(&order, B, false);
    order.request(latest);
    order.flip_done(A);

    let ready = drained(&mut order);
    assert!(
        matches!(ready[..], [Ready::Run(KmsOp::Configure { .. })]),
        "{ready:?}"
    );
    order.configured(false);
    assert_eq!(
        drained(&mut order),
        [Ready::Run(present(B)), Ready::Run(latest)]
    );
}

/// Two configurations asked in one generation (say `kokectl output test` and the
/// configurator's apply) are two turns, each handed back once: a turn is no CRTC operation
/// that a repeat may stand for.
#[test]
fn each_configuration_asked_gets_its_own_turn() {
    let mut order = KmsOrder::new();
    order.flip_queued(A);
    let config = configure(&order);
    assert_eq!(order.request(config), Admission::Deferred);
    assert_eq!(order.request(config), Admission::Deferred);
    order.flip_done(A);

    assert_eq!(drained(&mut order), [Ready::Run(config)]);
    order.configured(false);
    assert_eq!(drained(&mut order), [Ready::Run(config)], "the second turn");
    order.configured(true);
    assert!(drained(&mut order).is_empty());

    order.flip_queued(A);
    let config = configure(&order);
    order.request(config);
    order.request(config);
    order.flip_done(A);
    assert_eq!(drained(&mut order), [Ready::Run(config)]);
    order.configured(true);
    assert_eq!(
        drained(&mut order),
        [Ready::Stale(config)],
        "the first one applied: the second is prepared again"
    );
}

/// A flip given up (`abandon_flip`) counts as done.
#[test]
fn a_flip_given_up_releases_its_crtc() {
    let mut order = KmsOrder::new();
    order.flip_queued(A);
    order.request(off(A));
    order.paused();
    order.activated();
    assert!(drained(&mut order).is_empty(), "the flip is still pending");

    order.flip_done(A);

    assert_eq!(drained(&mut order), [Ready::Run(off(A))]);
}

/// C4-1 of cp-m5a-1-review: the TEST and the apply are one turn, but what changes the device
/// between them (a hotplug the loop delivered while the turn was held) makes the apply stale.
#[test]
fn an_apply_after_the_generation_went_on_is_stale() {
    let mut order = KmsOrder::new();
    let tested = order.generation();
    assert_eq!(order.request(configure(&order)), Admission::Run);
    assert_eq!(
        order.before_apply(tested),
        Admission::Run,
        "nothing changed"
    );

    order.hotplugged();

    assert_eq!(order.before_apply(tested), Admission::Stale);
    order.configured(false);
    assert_eq!(order.before_apply(order.generation()), Admission::Run);
    order.paused();
    assert_eq!(order.before_apply(order.generation()), Admission::Inactive);
}

/// The synchronous configuration of the outputs takes its turn at once, with flips pending;
/// what was deferred before waits for the turn's end.
#[test]
fn a_configuration_that_cannot_wait_takes_its_turn_at_once() {
    let mut order = KmsOrder::new();
    order.flip_queued(A);
    assert_eq!(order.request(vrr(&order, A, true)), Admission::Deferred);
    let generation = order.generation();

    assert_eq!(order.configure_now(generation), Admission::Run);

    assert_eq!(
        order.request(present(B)),
        Admission::Deferred,
        "the turn holds the device"
    );
    order.flip_done(A);
    assert!(
        drained(&mut order).is_empty(),
        "nothing runs during the turn"
    );
    order.configured(true);
    let after = drained(&mut order);
    assert!(
        matches!(
            after.as_slice(),
            [
                Ready::Stale(KmsOp::TryVrr { .. }),
                Ready::Run(KmsOp::Present { crtc: B })
            ]
        ),
        "{after:?}"
    );

    let older = order.generation();
    order.hotplugged();
    assert_eq!(order.configure_now(older), Admission::Stale);
    order.paused();
    assert_eq!(order.configure_now(order.generation()), Admission::Inactive);
}

/// A connector's color that records what it wrote.
#[derive(Debug)]
struct Written(Vec<ConnectorColorState>, ConnectorColorState);

impl Default for Written {
    fn default() -> Self {
        Self(Vec::new(), ConnectorColorState::SDR)
    }
}

impl ConnectorColor for Written {
    fn apply(&mut self, state: &ConnectorColorState) -> Result<ReadBack, ColorApplyError> {
        self.0.push(*state);
        self.1 = *state;
        Ok(ReadBack {
            state: *state,
            vrr_enabled: None,
            link_good: None,
        })
    }

    fn written(&self) -> &ConnectorColorState {
        &self.1
    }
}

/// m5a-plan 4.11 (X2, J-1985): a color switch's commit asks the device's order. Behind an
/// operation that waits on its CRTC it waits (and is handed back after it); on a CRTC
/// nothing waits on, or while the device is inactive (the commit answers that itself), it
/// goes at once. What it writes goes to the connector's color as asked.
#[test]
fn a_color_commit_goes_in_the_devices_order() {
    let mut order = KmsOrder::new();
    order.flip_queued(A);
    assert_eq!(order.request(off(A)), Admission::Deferred);
    order.flip_done(A);
    let mut written = Written::default();

    let behind = OrderedColor::new(&mut written, &mut order, A).may_commit();
    let elsewhere = OrderedColor::new(&mut written, &mut order, B).may_commit();
    let handed_back = drained(&mut order);
    order.paused();
    let paused = OrderedColor::new(&mut written, &mut order, A).may_commit();
    OrderedColor::new(&mut written, &mut order, B)
        .apply(&ConnectorColorState::SDR)
        .expect("written");

    assert!(!behind, "a turn-off waits on A");
    assert!(elsewhere);
    assert_eq!(
        handed_back,
        [Ready::Run(off(A)), Ready::Run(color(A))],
        "after the turn-off"
    );
    assert!(paused, "the commit says the device is inactive itself");
    assert_eq!(written.0, [ConnectorColorState::SDR]);
}

#[test]
fn vrr_repeat_on_an_idle_head_yields_to_a_device_configuration_waiting_for_another() {
    let mut order = KmsOrder::new();
    order.flip_queued(A);
    assert_eq!(order.request(configure(&order)), Admission::Deferred);
    assert!(!order.repeat_allowed(B));
    order.flip_done(A);
    assert!(!order.repeat_allowed(B));
    assert!(matches!(
        order.next_ready(),
        Some(Ready::Run(KmsOp::Configure { .. }))
    ));
    order.configured(false);
    assert!(order.repeat_allowed(B));
}

#[test]
fn vrr_repeat_yields_without_deferring_an_extra_present() {
    let mut order = KmsOrder::new();
    assert!(order.repeat_allowed(A));
    order.flip_queued(A);
    assert!(!order.repeat_allowed(A));
    assert!(order.repeat_allowed(B));
    assert_eq!(order.request(color(A)), Admission::Deferred);
    order.flip_done(A);
    assert!(!order.repeat_allowed(A));
    assert_eq!(drained(&mut order), [Ready::Run(color(A))]);
    assert_eq!(order.request(configure(&order)), Admission::Run);
    assert!(!order.repeat_allowed(B));
    order.configured(false);
    assert!(order.repeat_allowed(B));
    order.paused();
    assert!(!order.repeat_allowed(A));
}
