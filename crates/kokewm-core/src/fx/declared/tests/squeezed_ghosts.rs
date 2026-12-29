// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: what a policy's own close squeezes its ghost into, once the window closes as it is
//! minimized.

use super::*;
use crate::fx::EffectParams;

/// One that goes on with the squeeze the window was in goes on into what that went into; one that
/// squeezes the ghost by a value of its own, from the start, squeezes it into its own target.
#[test]
fn a_policys_own_close_goes_on_into_the_windows_target_only_with_its_squeeze() {
    let taskbar = Rect::from_edges(300.0, 1040.0, 360.0, 1080.0).expect("a target");
    let minimize = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Squeezimize,
        duration: Duration::from_millis(400),
        curve: Curve::Linear,
        params: Some(EffectParams::Squeezimize {
            target: Some(taskbar),
        }),
    });
    let own = context(Kind::Close, false).target();
    assert_ne!(own, taskbar, "the premise");
    for (channel, into, t) in [
        (Channel::Look(LookChannel::Squeeze), taskbar, 0.6),
        (Channel::User(1), own, 0.2),
    ] {
        let mut fx = quiet();
        let motion = Motion::Animation(timed(200, Curve::Linear));
        fx.declare_effect(effect(
            1,
            &[Kind::Close],
            &[(0.0, 1.0)],
            vec![(channel, LookChannel::Squeeze.precision(), motion)],
            vec![Output::Squeeze],
        ));
        let now = at_ms(10_000);
        fx.hide(window(1), &minimize, now);
        let closes = at_ms(10_200);
        let before = sample(&mut fx, window(1), closes).squeeze;
        let before = before.expect("the premise: it is minimized");
        assert_eq!(before.into, taskbar, "the premise");
        assert!((before.t - 0.5).abs() < 1e-3, "the premise: {before:?}");
        ghost(&mut fx, &choice(1, Kind::Close, false), closes).expect("a ghost");
        fx.forget(window(1));

        let look = ghost_looks(&mut fx, at_ms(10_240)).pop().expect("a ghost");
        let squeeze = look.and_then(|look| look.visual.squeeze);
        let squeeze = squeeze.expect("squeezed");
        assert_eq!(squeeze.into, into, "by {channel:?}");
        assert!((squeeze.t - t).abs() < 0.02, "by {channel:?}: {squeeze:?}");
    }
}
