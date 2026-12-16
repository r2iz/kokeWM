// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 O2b: the TTY mode changes its outputs while it runs (this machine's heads on the fake
//! KMS device, small modes): a change of a monitor's scale lays the heads out again without
//! touching KMS, the windows follow their outputs, 100 changes leave the census as it was,
//! `--save` writes the change into `outputs.toml` with the file's other profiles, and a reload
//! of the configuration takes the file's new profiles but keeps the runtime changes. M2 O3:
//! kokectl's requests that act, through the IPC's answer.

use std::fs;
use std::path::Path;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Scale120};
use koke_gpu::testing::GpuSlot;
use koke_ipc::reply::{self, Outputs};
use koke_ipc::{ErrorCode, OutputSelector, Request, Response, Value};
use koke_resource::census::CensusSnapshot;
use koke_time::Clock as _;

use super::heads::on_desk;
use super::{Session, since};
use crate::app::cli::ValidationMode;
use crate::app::clock::MonotonicClock;
use crate::app::ipc::answer;
use crate::app::output_change::{OutputChange, OutputChangeError};
use crate::app::policy::bridge::Effect;
use crate::app::profiles::OutputSettings;
use crate::app::profiles::file::load;
use crate::app::selfcheck::ExitStatus;
use crate::app::stop::Stop;
use crate::assert_census_eq;
use crate::input::OutputId;
use crate::output::configure::{HeadId, Power};
use crate::testkit::client::{ShmContents, TestClient};
use crate::testkit::tty_journal::TtyEntry;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

const DP2: HeadId = HeadId(521);
const DP4: HeadId = HeadId(535);
/// Longer than the interval of the runtime's maintenance (1 s), which sweeps the caches.
const SWEPT: Duration = Duration::from_millis(1_100);

/// `outputs.toml`: HDMI-A-2 off; DP-2 (600x360, by its EDID's make and model) at the origin
/// at 1.5 (400x240 logical) with an SDR white; DP-4 (320x240) to its right.
const OUTPUTS_TOML: &str = r#"# the session's outputs
[[output]]
match = { connector = "HDMI-A-2" }
enabled = false

[[output]]
match = { make = "IOC", model = "27M2V" }
scale = 1.5
position = [0, 0]
sdr_white = 250

[[output]]
match = { connector = "DP-4" }
position = [400, 0]
"#;

/// A configuration directory with [`OUTPUTS_TOML`].
fn configured() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join("outputs.toml"), OUTPUTS_TOML).expect("written");
    dir
}

/// A change of `output`'s scale to `value`.
fn scale_of(output: &str, value: f64, save: bool) -> OutputChange {
    OutputChange {
        output: output.into(),
        settings: OutputSettings {
            scale: Some(Scale120::from_f64_rounded(value).expect("a scale")),
            ..OutputSettings::default()
        },
        save,
    }
}

impl Session {
    /// A window of `client`, mapped and placed with its corner at `at`.
    fn window_at(&mut self, client: &mut TestClient, at: (f64, f64)) -> WindowId {
        let toplevel = client.create_toplevel().expect("a toplevel");
        self.until(client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
            .expect("the buffer commit");
        let mapped = self.app.runtime.state().windows().world().windows.len() + 1;
        self.until(client, "the window is mapped", |s, _| {
            s.app.runtime.state().windows().world().windows.len() == mapped
        });
        let state = self.app.runtime.state_mut();
        let window = state.windows().world().windows[mapped - 1].clone();
        let place = Rect::new(Point::new(at.0, at.1), window.rect.size()).expect("a frame");
        state.apply_effect(Effect::Wm(WmOp::Place(window.id, place)));
        state
            .windows()
            .iter()
            .map(|(id, _)| id)
            .last()
            .expect("the window")
    }

    /// Where window `id` is.
    fn window_rect(&self, id: WindowId) -> Rect<f64, GlobalLogical> {
        self.app.runtime.state().windows().rect(id).expect("placed")
    }

    /// The driven heads' outputs, DP-2's then DP-4's.
    fn dp2_and_dp4(&self) -> [OutputId; 2] {
        let driven = self.driven();
        [driven[&DP2].0, driven[&DP4].0]
    }
}

/// Whether the journal holds anything KMS did beyond page flips: a head made or turned off,
/// or a modeset.
fn touched_kms(entries: &[TtyEntry]) -> bool {
    entries.iter().any(|e| {
        matches!(
            e,
            TtyEntry::CreateChain { .. } | TtyEntry::CrtcOff(_) | TtyEntry::Queue { modeset: true }
        )
    })
}

/// m2-plan O2b (L3): a change of DP-2's scale lays the heads out again (DP-4 packed against
/// the smaller DP-2, its window with it) without touching KMS; each changed output is
/// invalidated and drawn again. 100 such changes of either head, back to where they
/// started, leave the census as it was, every window on an output.
#[test]
fn a_hundred_scale_changes_never_touch_kms_and_leave_the_census_as_it_was() {
    let _slot = GpuSlot::acquire();
    let dir = configured();
    let mut s = on_desk(dir.path(), &[]);
    // The census compares the scanout buffers the heads' swapchains hold, as many as the
    // frames drawn since the last invalidation (up to two): with the predictive start the
    // changes that come together while a frame waits for its start share it (m5a-plan T2),
    // so the test draws each change at once, as before it.
    s.app.runtime.state_mut().set_predictive(false);
    s.until_no_flip_pending("the first frames are flipped");
    let mut client = s.connect();
    let on_dp2 = s.window_at(&mut client, (300.0, 150.0));
    let on_dp4 = s.window_at(&mut client, (420.0, 20.0));
    s.drawn(&mut client, "the windows are drawn");
    let [dp2, dp4] = s.dp2_and_dp4();
    let epochs = |s: &mut Session| {
        [DP2, DP4].map(|head| s.app.heads.get(head).expect("the head").output.epoch())
    };
    let before = epochs(&mut s);
    let base = s.swept_census(&mut client);
    s.journal.take();

    s.app
        .change_output(&scale_of("DP-2", 2.0, false))
        .expect("DP-2 at 2");

    assert_eq!(s.layout(dp2), (0, 0, 2.0, 300, 180));
    assert_eq!(
        s.layout(dp4),
        (300, 0, 1.0, 320, 240),
        "packed against DP-2"
    );
    assert_eq!(
        s.window_rect(on_dp4).origin(),
        Point::new(320.0, 20.0),
        "with DP-4"
    );
    let dp2_window = s.window_rect(on_dp2);
    assert_eq!(
        (dp2_window.right(), dp2_window.bottom()),
        (300.0, 180.0),
        "kept inside DP-2: {dp2_window:?}"
    );
    let after = epochs(&mut s);
    assert!(
        after[0] != before[0] && after[1] != before[1],
        "both outputs are invalidated"
    );
    s.drawn(&mut client, "the change is drawn");
    let entries = s.journal.take();
    assert!(!touched_kms(&entries), "{entries:?}");
    assert!(
        entries.iter().any(|e| matches!(e, TtyEntry::Queue { .. })),
        "the outputs are drawn again: {entries:?}"
    );

    let scales = [1.0, 1.25, 1.75, 2.0, 1.5];
    for n in 0..100 {
        let output = if n % 3 == 2 { "DP-4" } else { "DP-2" };
        s.app
            .change_output(&scale_of(output, scales[n % scales.len()], false))
            .expect("a scale change");
        s.drawn(&mut client, "the change is drawn");
        let outputs: Vec<Rect<i32, GlobalLogical>> = s
            .dp2_and_dp4()
            .into_iter()
            .map(|id| {
                s.app
                    .runtime
                    .state()
                    .output_frame(id)
                    .expect("a frame")
                    .logical_rect()
            })
            .collect();
        koke_geom::validate_layout(&outputs).expect("no gap and no overlap");
        for id in [on_dp2, on_dp4] {
            let rect = s.window_rect(id);
            assert!(
                outputs
                    .iter()
                    .any(|o| o.to_f64().intersection(&rect).is_some()),
                "change {n}: {rect:?} is on none of {outputs:?}"
            );
        }
    }
    for output in ["DP-2", "DP-4"] {
        let back = if output == "DP-2" { 1.5 } else { 1.0 };
        s.app
            .change_output(&scale_of(output, back, false))
            .expect("back");
    }
    s.drawn(&mut client, "the last change is drawn");
    let after = s.swept_census(&mut client);

    assert!(!touched_kms(&s.journal.take()));
    assert_eq!(s.layout(dp2), (0, 0, 1.5, 400, 240));
    assert_eq!(s.layout(dp4), (400, 0, 1.0, 320, 240));
    assert_census_eq!(base, after);
    s.end();
}

/// m2-plan O2b (`--save`): a saved change is written into the monitor's profile of
/// `outputs.toml` (the profile's SDR white and the other profiles kept); a reload of the
/// configuration then takes what the file asks now but keeps the runtime change.
#[test]
fn a_saved_change_is_in_outputs_toml_and_a_reload_keeps_the_runtime_changes() {
    let _slot = GpuSlot::acquire();
    let dir = configured();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let [dp2, dp4] = s.dp2_and_dp4();

    s.app
        .change_output(&scale_of("DP-2", 2.0, true))
        .expect("saved");
    s.iterate(None);

    let saved = load(dir.path()).expect("readable").expect("a file");
    assert_eq!(saved.outputs.len(), 3, "{saved:?}");
    let dp2_profile = &saved.outputs[1].settings;
    assert_eq!(dp2_profile.scale, Scale120::from_f64_rounded(2.0).ok());
    assert_eq!(dp2_profile.position, Some(Point::new(0, 0)));
    assert_eq!(
        dp2_profile.sdr_white.map(|white| white.get()),
        Some(250.0),
        "the SDR white is kept"
    );
    assert_eq!(saved.outputs[0].settings.enabled, Some(false));
    assert_eq!(saved.outputs[2].settings.position, Some(Point::new(400, 0)));
    s.until_no_flip_pending("the change is drawn");
    s.journal.take();

    edit(
        dir.path(),
        "[[output]]\nmatch = { connector = \"HDMI-A-2\" }\nenabled = false\n\n\
         [[output]]\nmatch = { connector = \"DP-2\" }\nscale = 1.25\n\n\
         [[output]]\nmatch = { connector = \"DP-4\" }\nscale = 2.0\n",
    );
    let _ = s.app.runtime.state_mut().reload_config();
    s.iterate(None);
    s.until_no_flip_pending("the reload is drawn");

    assert_eq!(
        s.layout(dp2),
        (0, 0, 2.0, 300, 180),
        "the runtime change stays"
    );
    assert_eq!(
        s.layout(dp4),
        (300, 0, 2.0, 160, 120),
        "the file's new scale"
    );
    assert!(!touched_kms(&s.journal.take()));
    s.end();
}

/// A change is refused for an output that is not connected, and while the session is paused
/// (another VT is shown); nothing changes.
#[test]
fn a_change_is_refused_for_an_unknown_output_and_while_paused() {
    let _slot = GpuSlot::acquire();
    let dir = configured();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let [dp2, _] = s.dp2_and_dp4();

    let unknown = s.app.change_output(&scale_of("DP-9", 2.0, false));
    s.pause();
    let paused = s.app.change_output(&scale_of("DP-2", 2.0, true));

    assert!(
        matches!(&unknown, Err(OutputChangeError::UnknownOutput(name)) if name == "DP-9"),
        "{unknown:?}"
    );
    assert!(
        matches!(paused, Err(OutputChangeError::Paused)),
        "{paused:?}"
    );
    assert_eq!(s.layout(dp2), (0, 0, 1.5, 400, 240));
    assert_eq!(
        fs::read_to_string(dir.path().join("outputs.toml")).expect("the file"),
        OUTPUTS_TOML,
        "nothing is saved"
    );
    s.activate();
    s.until_no_flip_pending("the resume's frames are flipped");
    s.end();
}

/// The code and the message of a failure.
fn refusal(response: Response) -> (ErrorCode, String) {
    match response {
        Response::Error { code, message } => (code, message),
        ok => panic!("{ok:?}"),
    }
}

fn scale_request(output: &str, scale: f64, save: bool) -> Request {
    Request::OutputScale {
        output: output.into(),
        scale,
        save,
    }
}

fn power_request(output: OutputSelector, on: bool) -> Request {
    Request::OutputPower { output, on }
}

/// m2-plan O3: kokectl's `output DP-2 scale 2 --save` through the IPC's answer lays the
/// heads out again and saves the change, and `outputs` then shows it; an output that is not
/// connected is `not_found`, and a change while the session is paused is `refused`, with
/// nothing changed or saved.
#[test]
fn kokectl_changes_an_outputs_scale_or_says_why_not() {
    let _slot = GpuSlot::acquire();
    let dir = configured();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let [dp2, dp4] = s.dp2_and_dp4();

    let done = answer(&mut s.app, scale_request("DP-2", 2.0, true));
    let (code, message) = refusal(answer(&mut s.app, scale_request("DP-9", 2.0, false)));
    s.iterate(None);

    assert_eq!(done, Response::Ok(Value::Null));
    assert_eq!(s.layout(dp2), (0, 0, 2.0, 300, 180));
    assert_eq!(s.layout(dp4), (300, 0, 1.0, 320, 240));
    let saved = load(dir.path()).expect("readable").expect("a file");
    assert_eq!(
        saved.outputs[1].settings.scale,
        Scale120::from_f64_rounded(2.0).ok()
    );
    let Response::Ok(shown) = answer(&mut s.app, Request::Outputs) else {
        panic!("the outputs");
    };
    let shown: Outputs = reply::decode(shown).expect("the outputs");
    let dp2_shown = shown
        .outputs
        .iter()
        .find(|o| o.name == "DP-2")
        .expect("DP-2");
    assert_eq!((dp2_shown.scale, dp2_shown.width), (2.0, 300));
    assert_eq!(code, ErrorCode::NotFound, "{message}");
    assert!(message.contains("DP-9"), "{message}");
    s.until_no_flip_pending("the change is drawn");

    s.pause();
    let (code, message) = refusal(answer(&mut s.app, scale_request("DP-2", 1.0, true)));

    assert_eq!(code, ErrorCode::Refused, "{message}");
    assert!(message.contains("paused"), "{message}");
    assert_eq!(s.layout(dp2), (0, 0, 2.0, 300, 180));
    let saved = load(dir.path()).expect("readable").expect("a file");
    assert_eq!(
        saved.outputs[1].settings.scale,
        Scale120::from_f64_rounded(2.0).ok(),
        "nothing is saved"
    );
    s.activate();
    s.until_no_flip_pending("the resume's frames are flipped");
    s.end();
}

/// m2-plan O3, O5 and 3.26: kokectl's `output NAME|* power` reaches the backend as power
/// steps through the one path of the outputs (`TtyApp::set_power`): the heads are powered
/// off, and what the app wants of them is off (so a later change and an activation keep
/// them off); `*` covers the heads that show an output (not the disabled HDMI-A-2), and an
/// output that is not connected is `not_found`. Powered on, they are wanted on again, and a
/// later change goes through.
#[test]
fn kokectl_powers_outputs_through_the_backend() {
    let _slot = GpuSlot::acquire();
    let dir = configured();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let hdmi = HeadId(548);
    let power_of = |s: &Session, head| s.app.desired.get(head).expect("wanted").power;

    let one = answer(
        &mut s.app,
        power_request(OutputSelector::Named("DP-2".into()), false),
    );

    assert_eq!(one, Response::Ok(Value::Null));
    assert_eq!(
        (power_of(&s, DP2), power_of(&s, DP4)),
        (Power::Off, Power::On)
    );
    assert!(!s.app.head_on(DP2) && s.app.head_on(DP4));

    let all = answer(&mut s.app, power_request(OutputSelector::All, false));
    let (unknown_code, unknown) = refusal(answer(
        &mut s.app,
        power_request(OutputSelector::Named("DP-9".into()), false),
    ));

    assert_eq!(all, Response::Ok(Value::Null));
    assert_eq!(
        (power_of(&s, DP2), power_of(&s, DP4), power_of(&s, hdmi)),
        (Power::Off, Power::Off, Power::On),
        "a disabled head has no power"
    );
    assert!(!s.app.head_on(DP2) && !s.app.head_on(DP4));
    assert_eq!(unknown_code, ErrorCode::NotFound, "{unknown}");

    let on = answer(&mut s.app, power_request(OutputSelector::All, true));

    assert_eq!(on, Response::Ok(Value::Null));
    assert_eq!(
        (power_of(&s, DP2), power_of(&s, DP4)),
        (Power::On, Power::On)
    );
    assert!(s.app.head_on(DP2) && s.app.head_on(DP4));
    s.until_no_flip_pending("the heads are on");
    let scaled = answer(&mut s.app, scale_request("DP-4", 2.0, false));
    assert_eq!(scaled, Response::Ok(Value::Null));
    s.until_no_flip_pending("the change is drawn");
    s.end();
}

/// kokectl's request may come while frames are in flight (here the start's first frames,
/// not flipped yet): the change applies, those frames are flipped, and the session ends
/// cleanly with the census check.
#[test]
fn a_scale_change_while_frames_are_in_flight_ends_cleanly() {
    let _slot = GpuSlot::acquire();
    let dir = configured();
    let mut s = on_desk(dir.path(), &["--census-check"]);
    let [dp2, dp4] = s.dp2_and_dp4();
    let pending = s.app.heads.ids().into_iter().any(|head| {
        let h = s.app.heads.get_mut(head).expect("a head");
        h.output.presenter_mut().flip_pending()
    });
    assert!(pending, "the premise: the first frames are not flipped yet");

    let done = answer(&mut s.app, scale_request("DP-2", 2.0, false));
    s.until_no_flip_pending("the frames are flipped");

    assert_eq!(done, Response::Ok(Value::Null));
    assert_eq!(s.layout(dp2), (0, 0, 2.0, 300, 180));
    assert_eq!(s.layout(dp4), (300, 0, 1.0, 320, 240));
    s.app.stop.stop(Stop::Requested);
    let status = s.exit(true, ValidationMode::Fatal);
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
}

/// Without the supervised services (the test's session does not start them), kokectl's
/// `policy restart` and `ime restart` say that kokeWM runs none.
#[test]
fn kokectl_restarts_say_when_no_service_runs() {
    let _slot = GpuSlot::acquire();
    let dir = configured();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");

    let (policy, policy_says) = refusal(answer(&mut s.app, Request::PolicyRestart));
    let (ime, ime_says) = refusal(answer(&mut s.app, Request::ImeRestart));

    assert_eq!(policy, ErrorCode::NotFound, "{policy_says}");
    assert!(policy_says.contains("policy"), "{policy_says}");
    assert_eq!(ime, ErrorCode::NotFound, "{ime_says}");
    assert!(ime_says.contains("input method"), "{ime_says}");
    s.end();
}

/// Writes `text` as `dir`'s `outputs.toml`.
fn edit(dir: &Path, text: &str) {
    fs::write(dir.join("outputs.toml"), text).expect("edited");
}

impl Session {
    /// One iteration with `client` (which draws what a change asked for), then iterations
    /// until no head has a flip pending.
    fn drawn(&mut self, client: &mut TestClient, what: &str) {
        self.iterate(Some(client));
        self.until(client, what, |s, _| {
            s.app.heads.ids().into_iter().all(|head| {
                let h = s.app.heads.get_mut(head).expect("a head");
                !h.output.presenter_mut().flip_pending()
            })
        });
    }

    /// The census once the heads are idle and the maintenance has run: a new frame and the
    /// maintenance drop what the caches keep of the scanout buffers an invalidation let go
    /// (Smithay's swapchain gives up the buffer on screen when its ages are reset).
    fn swept_census(&mut self, client: &mut TestClient) -> CensusSnapshot {
        let start = MonotonicClock.now();
        self.until(client, "the heads are idle and swept", |s, _| {
            let idle = s.app.heads.ids().into_iter().all(|head| {
                let h = s.app.heads.get_mut(head).expect("a head");
                !h.output.presenter_mut().flip_pending() && !h.clock.has_work()
            });
            idle && since(start) >= SWEPT
        });
        self.census()
    }
}
