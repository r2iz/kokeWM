// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's zoom (m4-plan E18): Super and the wheel magnify the output under the pointer
//! about the pointer, `speed` (0.01) per logical pixel of scroll (up magnifies), easing there
//! over `smoothing_ms` (300 ms, Wayfire's circle), from 1 (as it is) to [`MAX_ZOOM`];
//! `[effects.zoom]`. A post-processing of the output's frames (`post`).

use koke_time::Clock as _;

use super::Effect;
use crate::app::State;
use crate::fx::OutputLevel;
use crate::input::AxisFrame;

/// The most the wheel magnifies (推論: Wayfire's zoom stops at 50; J-1179).
pub(super) const MAX_ZOOM: f64 = 50.0;

/// Where the wheel takes a zoom aiming at `target` after `scrolled` logical pixels (down
/// positive) at `speed` per pixel: within [1, [`MAX_ZOOM`]].
pub(super) fn zoomed(target: f64, scrolled: f64, speed: f64) -> f64 {
    let next = target - scrolled * speed;
    if next.is_nan() {
        return target;
    }
    next.clamp(1.0, MAX_ZOOM)
}

impl State {
    /// A scroll `frame`: with Super alone held over an output, it zooms that output and no
    /// client gets it (true); otherwise it is the clients' (false). The zoom starts only if
    /// its trial lets it (`Effects::admit`); a scroll it does not let start is swallowed.
    pub(crate) fn zoom_wheel(&mut self, frame: &AxisFrame) -> bool {
        let mods = self.seat.keyboard.modifier_state();
        if !mods.logo || mods.ctrl || mods.alt || mods.shift {
            return false;
        }
        if self.session_locked() || self.mode_owns_pointer() {
            return false;
        }
        let Some(output) = self.pointer_output() else {
            return false;
        };
        let delta = frame.value[1];
        if delta == 0.0 {
            return true;
        }
        let from = self.fx.level_target(output, OutputLevel::Zoom);
        let to = zoomed(from, delta, self.config().effects.zoom.speed);
        let now = self.clock.now();
        if from <= 1.0 && to > 1.0 && !self.admit_heavy(Effect::ScreenZoom, now) {
            return true;
        }
        if to != from {
            let smoothing = self.post_smoothing();
            self.fx
                .set_level(output, OutputLevel::Zoom, to, smoothing.as_ref(), now);
            self.redraw_moved();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_ZOOM, zoomed};

    /// Up (negative) magnifies by the speed per pixel, down takes it back, never below 1
    /// nor past the most.
    #[test]
    fn the_wheel_moves_the_zoom_by_its_speed_within_its_range() {
        assert!((zoomed(1.0, -30.0, 0.01) - 1.3).abs() < 1e-12);
        assert!((zoomed(1.3, 15.0, 0.01) - 1.15).abs() < 1e-12);
        assert_eq!(zoomed(1.15, 100.0, 0.01), 1.0);
        assert_eq!(zoomed(49.0, -1000.0, 0.01), MAX_ZOOM);
        assert_eq!(zoomed(2.0, f64::NAN, 0.01), 2.0, "no scroll");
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
    use crate::input::{AxisFrame, AxisSource, InputEvent};
    use crate::testkit::client::SeatEvent;
    use crate::testkit::fixture::Fixture;
    use crate::testkit::input_codes::KEY_LEFTMETA;

    /// One wheel click per `clicks` (negative: up), 15 logical pixels each.
    fn wheel(fixture: &mut Fixture, clicks: i32) {
        for _ in 0..clicks.abs() {
            fixture.inject(InputEvent::PointerAxis(AxisFrame {
                source: AxisSource::Wheel,
                relative_direction: [smithay::backend::input::AxisRelativeDirection::Identical; 2],
                value: [0.0, 15.0 * f64::from(clicks.signum())],
                v120: [0, 120 * clicks.signum()],
                stop: [false, false],
                time_us: 5_000,
            }));
        }
    }

    fn later(ms: u64) -> MonoTime {
        MonotonicClock
            .now()
            .checked_add(Duration::from_millis(ms))
            .expect("a time")
    }

    /// m4-plan E18: Super and the wheel up magnify the output under the pointer about the
    /// pointer, 0.15 a click, easing there over 300 ms (the frames in between ask for the
    /// next); its client gets none of the scroll. Down takes it back to 1, where the output
    /// is as it is again (its post-processing's marker stays a second, to repaint the warped
    /// buffers, then goes).
    #[test]
    fn super_and_the_wheel_zoom_the_output_about_the_pointer() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
        let mut client = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        let output = fixture.output_id();
        fixture.pointer_at(400.0, 300.0);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client.take_seat_events();

        fixture.key(KEY_LEFTMETA, true);
        wheel(&mut fixture, -2);
        let halfway = fixture.state_mut().scene_at(output, later(100));
        let Some(PostWarp::Zoom { factor, .. }) = halfway.post.and_then(|p| p.warp) else {
            panic!("zooming");
        };
        assert!(factor > 1.0 && factor < 1.3, "{factor}");
        let zoomed = fixture.state_mut().scene_at(output, later(400));
        let Some(PostWarp::Zoom {
            center,
            factor,
            nearest,
        }) = zoomed.post.and_then(|p| p.warp)
        else {
            panic!("zoomed");
        };
        assert_eq!((center, nearest), (Point::new(400.0, 300.0), true));
        assert!((factor - 1.3).abs() < 1e-9, "{factor}");

        wheel(&mut fixture, 5);
        fixture.key(KEY_LEFTMETA, false);
        let back = fixture.state_mut().scene_at(output, later(800));
        let post = back.post.expect("the marker stays a while");
        assert_eq!(post.warp, None);
        let gone = fixture.state_mut().scene_at(output, later(2000));
        assert!(
            gone.post.is_none(),
            "a second after the warp ended, the marker goes"
        );
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(
            !client
                .seat_events()
                .iter()
                .any(|e| matches!(e, SeatEvent::Axis { .. })),
            "{:?}",
            client.seat_events()
        );
    }

    /// m4-plan E18 (ADR-027 decisions 12 and 13; J-1210): with the session's trial markers,
    /// the zoom writes its marker as it starts; the submissions of its post-processed frames
    /// use it, and the first proves it once it settles, even after the zoom ended; the
    /// submissions whose post-processing overruns twice the Post budget (1 ms) send it back,
    /// and it does not start again.
    #[test]
    fn the_zooms_frames_prove_its_trial_and_its_budget_sends_it_back() {
        use koke_render::{FrameTimes, PassTimes};
        use koke_resource::retire::GpuPoint;

        use crate::app::effects::Effect;
        use crate::app::frame_times::SettledWork;
        use crate::app::trial::{BuildId, PROVEN_AFTER, TrialState};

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
        fixture.pointer_at(400.0, 300.0);
        fixture.key(KEY_LEFTMETA, true);
        wheel(&mut fixture, -2);
        fixture.key(KEY_LEFTMETA, false);
        let state_of = |fixture: &Fixture| {
            let status = fixture.state().effects().status();
            status
                .iter()
                .find(|s| s.effect == Effect::ScreenZoom)
                .map(|s| (s.trial, s.reverted.is_some()))
                .expect("the zoom's status")
        };
        assert_eq!(state_of(&fixture), (TrialState::Trying, false));
        // Its frames are submitted as they post-process.
        for n in 1..40 {
            let scene = fixture.state_mut().scene_at(output, later(400 + 16 * n));
            assert!(scene.post.and_then(|p| p.warp).is_some());
            fixture
                .state_mut()
                .effects_submitted(output, GpuPoint::new(n), &[]);
        }
        // The zoom ends before they settle.
        fixture.key(KEY_LEFTMETA, true);
        wheel(&mut fixture, 5);
        fixture.key(KEY_LEFTMETA, false);
        let back = fixture.state_mut().scene_at(output, later(1500));
        assert_eq!(back.post.and_then(|p| p.warp), None);

        let frame = |n: u64, post_ms: u64| SettledWork {
            point: GpuPoint::new(n),
            t_render: later(400 + 16 * n),
            times: FrameTimes::Measured(PassTimes {
                post: Some(Duration::from_millis(post_ms)),
                ..PassTimes::default()
            }),
        };
        fixture
            .state_mut()
            .effects_frames_settled(output, &[frame(1, 0)]);
        let proven_at = later(500)
            .checked_add(PROVEN_AFTER)
            .and_then(|t| t.checked_add(Duration::from_secs(1)))
            .expect("a time");
        fixture
            .state_mut()
            .effects_completed(GpuPoint::new(1), proven_at);
        assert_eq!(state_of(&fixture), (TrialState::Proven, false));

        let overruns: Vec<SettledWork> = (2..40).map(|n| frame(n, 5)).collect();
        fixture
            .state_mut()
            .effects_frames_settled(output, &overruns);
        assert_eq!(state_of(&fixture), (TrialState::Proven, true));
        fixture.key(KEY_LEFTMETA, true);
        wheel(&mut fixture, -2);
        fixture.key(KEY_LEFTMETA, false);
        let after = fixture.state_mut().scene_at(output, later(2500));
        assert_eq!(
            after.post.and_then(|p| p.warp),
            None,
            "it does not start again"
        );
    }

    /// CP-M4-R1 S2-3: the budget that sends the zoom back as the last frame of a still
    /// screen settles asks for a frame at once, which draws the output as it is: the warped
    /// picture does not stay until the next damage.
    #[test]
    fn the_zoom_sent_back_by_its_budget_asks_for_a_frame_without_it() {
        use koke_render::{FrameTimes, PassTimes};
        use koke_resource::retire::GpuPoint;

        use crate::app::frame_times::SettledWork;

        let mut fixture = Fixture::new().expect("a fixture");
        fixture.bypass_trial_markers();
        let output = fixture.output_id();
        fixture.pointer_at(400.0, 300.0);
        fixture.key(KEY_LEFTMETA, true);
        wheel(&mut fixture, -2);
        fixture.key(KEY_LEFTMETA, false);
        for n in 1..30 {
            let scene = fixture.state_mut().scene_at(output, later(400 + 16 * n));
            assert!(scene.post.and_then(|p| p.warp).is_some());
            fixture
                .state_mut()
                .effects_submitted(output, GpuPoint::new(n), &[]);
        }
        // The screen is still: nothing asks for a frame.
        fixture.state_mut().take_redraw();

        let overruns: Vec<SettledWork> = (1..30)
            .map(|n| SettledWork {
                point: GpuPoint::new(n),
                t_render: later(400 + 16 * n),
                times: FrameTimes::Measured(PassTimes {
                    post: Some(Duration::from_millis(5)),
                    ..PassTimes::default()
                }),
            })
            .collect();
        fixture
            .state_mut()
            .effects_frames_settled(output, &overruns);

        assert!(
            fixture
                .state()
                .effects()
                .is_withdrawn(crate::app::effects::Effect::ScreenZoom)
        );
        assert!(
            fixture
                .state_mut()
                .take_redraw()
                .iteration_damage()
                .is_some(),
            "a frame without the zoom is asked for"
        );
        let after = fixture.state_mut().scene_at(output, later(1500));
        assert_eq!(after.post.and_then(|p| p.warp), None);
    }

    /// ADR-027 decision 13 (CP-M4-4 R4-1): a device loss during the zoom's trial
    /// quarantines it, and the output is as it is again (its marker stays a while); the
    /// wheel does not bring the zoom back, and its client still gets none of the scroll.
    #[test]
    fn a_device_loss_quarantines_the_zoom_and_the_output_is_as_it_is_again() {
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
        let mut client = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        let output = fixture.output_id();
        fixture.pointer_at(400.0, 300.0);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client.take_seat_events();
        let trial_of = |fixture: &Fixture| {
            fixture
                .state()
                .effects()
                .status()
                .iter()
                .find(|s| s.effect == Effect::ScreenZoom)
                .map(|s| s.trial)
                .expect("the zoom's status")
        };

        fixture.key(KEY_LEFTMETA, true);
        wheel(&mut fixture, -2);
        assert_eq!(trial_of(&fixture), TrialState::Trying);
        let zoomed = fixture.state_mut().scene_at(output, later(400));
        assert!(
            matches!(
                zoomed.post.and_then(|p| p.warp),
                Some(PostWarp::Zoom { .. })
            ),
            "zoomed"
        );

        fixture.state_mut().effects_device_lost();
        assert_eq!(trial_of(&fixture), TrialState::Quarantined);
        let lost = fixture.state_mut().scene_at(output, later(500));
        assert_eq!(
            lost.post.expect("the marker stays a while").warp,
            None,
            "back to as it is"
        );

        wheel(&mut fixture, -2);
        fixture.key(KEY_LEFTMETA, false);
        let again = fixture.state_mut().scene_at(output, later(900));
        assert_eq!(
            again.post.expect("the marker stays a while").warp,
            None,
            "the wheel does not bring it back"
        );
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(
            !client
                .seat_events()
                .iter()
                .any(|e| matches!(e, SeatEvent::Axis { .. })),
            "{:?}",
            client.seat_events()
        );
    }

    /// m4-plan E18 (ADR-027 decision 13): without its trial marker (a session without a
    /// state directory) the zoom does not start; the scroll is swallowed all the same.
    #[test]
    fn the_zoom_does_not_start_without_its_trial() {
        let mut fixture = Fixture::new().expect("a fixture");
        let output = fixture.output_id();
        fixture.pointer_at(400.0, 300.0);
        fixture.key(KEY_LEFTMETA, true);
        wheel(&mut fixture, -2);
        fixture.key(KEY_LEFTMETA, false);
        assert!(
            fixture
                .state_mut()
                .scene_at(output, later(400))
                .post
                .is_none()
        );
    }

    /// CP-M4-4 R4-4: the zoom centers where the pointer last was on its output, in the
    /// output's own coordinates: the output moved while the pointer is on another keeps the
    /// center at the same place of the output, and one that shrank past it keeps it on the
    /// output.
    #[test]
    fn the_zooms_center_stays_where_it_was_on_its_output() {
        use koke_geom::{OutputFrame, Point as Global, Size};
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
        let [left, right] = fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        fixture.pointer_at(1200.0, 700.0);
        fixture.key(KEY_LEFTMETA, true);
        wheel(&mut fixture, -2);
        fixture.key(KEY_LEFTMETA, false);
        let center = |fixture: &mut Fixture, ms| {
            let scene = fixture.state_mut().scene_at(left, later(ms));
            match scene.post.and_then(|p| p.warp) {
                Some(PostWarp::Zoom { center, .. }) => center,
                warp => panic!("zoomed: {warp:?}"),
            }
        };
        assert_eq!(center(&mut fixture, 400), Global::new(1200.0, 700.0));
        fixture.pointer_at(1500.0, 300.0);
        assert_eq!(fixture.state().pointer_output(), Some(right));
        let frame = fixture.state().output_frame(left).expect("a frame");
        let moved = OutputFrame::new(
            koke_geom::Point::new(0, 100),
            frame.mode_size(),
            frame.scale(),
            frame.transform(),
        )
        .expect("moved");
        fixture.change_output_of(left, moved);
        assert_eq!(
            center(&mut fixture, 450),
            Global::new(1200.0, 800.0),
            "at the same place of the output"
        );
        let smaller = OutputFrame::new(
            moved.origin(),
            Size::new(600, 450).expect("a size"),
            frame.scale(),
            frame.transform(),
        )
        .expect("smaller");
        fixture.change_output_of(left, smaller);
        assert_eq!(
            center(&mut fixture, 500),
            Global::new(400.0, 400.0),
            "kept on the output"
        );
    }
}
