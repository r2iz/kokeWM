// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's fisheye (m4-plan E17): Ctrl+Super+F puts a lens on the output under the pointer
//! (else the focused window's), `radius` logical pixels (450) about the pointer, magnifying by
//! `zoom` (7) at its middle, or takes it off; the lens eases on and off over the zoom's
//! smoothing (推論: Wayfire's lens eases too; J-1181). `[effects.fisheye]`. A
//! post-processing of the output's frames (`post`).

use koke_time::Clock as _;

use super::Effect;
use crate::app::State;
use crate::fx::OutputLevel;

impl State {
    /// The fisheye's binding: the lens goes on the output under the pointer if its trial
    /// lets it (`Effects::admit`), or comes off.
    pub(crate) fn toggle_fisheye(&mut self) {
        let Some(output) = self.pointer_output().or_else(|| {
            self.windows
                .focus()
                .and_then(|id| self.windows.output_of(id))
        }) else {
            return;
        };
        let now = self.clock.now();
        let on = self.fx.level_target(output, OutputLevel::Lens) > 0.0;
        if !on && !self.admit_heavy(Effect::Fisheye, now) {
            return;
        }
        let smoothing = self.post_smoothing();
        let to = if on { 0.0 } else { 1.0 };
        self.fx
            .set_level(output, OutputLevel::Lens, to, smoothing.as_ref(), now);
        self.redraw_moved();
    }
}

#[cfg(all(test, feature = "testkit"))]
mod l2_tests {
    use std::time::Duration;

    use koke_geom::Point;
    use koke_time::{Clock as _, MonoTime};

    use crate::app::clock::MonotonicClock;
    use crate::app::trial::{TrialPlace, Trials};
    use crate::elements::scene::PostWarp;
    use crate::testkit::fixture::Fixture;
    use crate::testkit::input_codes::{KEY_F, KEY_LEFTCTRL, KEY_LEFTMETA};

    fn later(ms: u64) -> MonoTime {
        MonotonicClock
            .now()
            .checked_add(Duration::from_millis(ms))
            .expect("a time")
    }

    fn ctrl_super_f(fixture: &mut Fixture) {
        fixture.key(KEY_LEFTCTRL, true);
        fixture.key(KEY_LEFTMETA, true);
        fixture.key(KEY_F, true);
        fixture.key(KEY_F, false);
        fixture.key(KEY_LEFTMETA, false);
        fixture.key(KEY_LEFTCTRL, false);
    }

    /// m4-plan E17: Ctrl+Super+F puts Wayfire's lens (radius 450, zoom 7) on the output
    /// about the pointer, easing on, and follows the pointer; again, it comes off. Without
    /// its trial it does not go on.
    #[test]
    fn ctrl_super_f_puts_a_fisheye_lens_on_about_the_pointer() {
        let mut fixture = Fixture::new().expect("a fixture");
        let output = fixture.output_id();
        fixture.pointer_at(300.0, 200.0);
        ctrl_super_f(&mut fixture);
        assert!(
            fixture
                .state_mut()
                .scene_at(output, later(400))
                .post
                .is_none(),
            "no trial, no lens"
        );

        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
        ctrl_super_f(&mut fixture);
        // The simulation went to the first look's target: the lens starts from there.
        let on = fixture.state_mut().scene_at(output, later(1000));
        assert_eq!(
            on.post.and_then(|p| p.warp),
            Some(PostWarp::Fisheye {
                center: Point::new(300.0, 200.0),
                radius: 450.0,
                zoom: 7.0,
            })
        );
        fixture.pointer_at(500.0, 250.0);
        let moved = fixture.state_mut().scene_at(output, later(1100));
        let Some(PostWarp::Fisheye { center, .. }) = moved.post.and_then(|p| p.warp) else {
            panic!("a lens");
        };
        assert_eq!(center, Point::new(500.0, 250.0), "it follows the pointer");

        ctrl_super_f(&mut fixture);
        let off = fixture.state_mut().scene_at(output, later(2000));
        assert_eq!(off.post.expect("the marker stays a while").warp, None);
    }

    /// ADR-027 decision 13 (CP-M4-4 R4-1): a device loss during the lens's trial
    /// quarantines it, and the output is as it is again (its marker stays a while);
    /// Ctrl+Super+F does not put the lens back on.
    #[test]
    fn a_device_loss_quarantines_the_fisheye_and_the_output_is_as_it_is_again() {
        use crate::app::effects::Effect;
        use crate::app::trial::{BuildId, TrialState};

        let dir = tempfile::tempdir().expect("a directory");
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: Some(dir.path()),
            bypass: false,
            build: BuildId::of("a1b2c3d4e5f6-000000000000-111111111111", || {
                Err(std::io::ErrorKind::NotFound.into())
            }),
        }));
        let output = fixture.output_id();
        fixture.pointer_at(300.0, 200.0);
        let trial_of = |fixture: &Fixture| {
            fixture
                .state()
                .effects()
                .status()
                .iter()
                .find(|s| s.effect == Effect::Fisheye)
                .map(|s| s.trial)
                .expect("the lens's status")
        };

        ctrl_super_f(&mut fixture);
        assert_eq!(trial_of(&fixture), TrialState::Trying);
        let on = fixture.state_mut().scene_at(output, later(1000));
        assert!(
            matches!(on.post.and_then(|p| p.warp), Some(PostWarp::Fisheye { .. })),
            "a lens"
        );

        fixture.state_mut().effects_device_lost();
        assert_eq!(trial_of(&fixture), TrialState::Quarantined);
        let lost = fixture.state_mut().scene_at(output, later(1100));
        assert_eq!(
            lost.post.expect("the marker stays a while").warp,
            None,
            "back to as it is"
        );

        ctrl_super_f(&mut fixture);
        let again = fixture.state_mut().scene_at(output, later(1500));
        assert_eq!(
            again.post.expect("the marker stays a while").warp,
            None,
            "Ctrl+Super+F does not put it back on"
        );
    }

    /// A warped frame's encodes rewrite every pixel of the output, so each frame drawn
    /// through the lens must damage all of it, not only what its elements changed (the host
    /// of a nested session, and a panel's damage clips, show only what is damaged): the
    /// marker's commit changes with every scene built through the lens, though the lens
    /// stays as it was. Once the lens is off, the scenes keep the marker's commit.
    #[test]
    fn every_frame_through_the_lens_damages_the_output() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
        let output = fixture.output_id();
        fixture.pointer_at(300.0, 200.0);
        ctrl_super_f(&mut fixture);
        let commit = |fixture: &mut Fixture, ms: u64| {
            let post = fixture
                .state_mut()
                .scene_at(output, later(ms))
                .post
                .expect("a post-processing");
            (post.warp.is_some(), post.commit)
        };
        let (warped, first) = commit(&mut fixture, 1000);
        let (still, second) = commit(&mut fixture, 1000);
        assert!(warped && still);
        assert_ne!(
            first, second,
            "each frame through the lens damages the output"
        );

        ctrl_super_f(&mut fixture);
        let (warped, first) = commit(&mut fixture, 1500);
        let (_, second) = commit(&mut fixture, 1500);
        assert!(!warped);
        assert_eq!(first, second, "without the lens, nothing more to damage");
    }
}
