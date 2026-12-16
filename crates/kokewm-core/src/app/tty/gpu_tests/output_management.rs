// SPDX-License-Identifier: GPL-3.0-or-later
//! m6-plan W7 L2 on the TTY (4.4, 4.13, 3 の 18–21; ADR-030 decisions 16–19; 付録 C の C-08–C-10;
//! the user's answers J-3814 (a) and J-3815 (b)): wlr-output-management's wire through the
//! session on this machine's heads on the fake KMS device. A client is told the heads as
//! applied; an `apply` is answered before the heads it changed and their `done`; `outputs.toml`
//! is not written and the colors wanted stay; a `test` changes nothing; a configuration of
//! another serial is cancelled (a second one of the same serial too, once the first changed
//! the heads); positions with a gap are packed as `outputs.toml`'s are and the applied ones
//! told; a head KMS refused is tried again when a client enables it, and the change fails
//! when KMS refuses it again. The 4.13 cases the core's tests left (J-3822): a change that
//! failed comes back with no hotplug, a scene that cannot be made rolls the change back, and
//! a put-back KMS refuses too leaves its head off.

use std::fs;

use koke_gpu::testing::GpuSlot;

use super::output_change::{DESK, DP2, DP4, HDMI, HDR_DESK, heads, mode, on};
use super::{LIMITS, Session, config, parts_on};
use crate::app::output_change::{
    HeadMode, HeadSettings, HeadWanted, HeadsBackend as _, HeadsChangeOutcome,
};
use crate::app::tty::outputs::ScanoutModifiers;
use crate::output::configure::DesiredColor;
use crate::testkit::client::{
    ClientConfiguration, ClientConfigurationHead, ClientOutputManager, OutputManagementEvent as E,
    TestClient, ToldHead,
};
use crate::testkit::fake_tty::{ConfigRefusal, mode_facts};
use crate::testkit::tty_journal::{DeviceState, TtyJournal};

/// What a configuration sets of a head it enables (the client, its configuration head, the
/// head as told).
type SetHead = dyn Fn(&mut TestClient, ClientConfigurationHead, &ToldHead);

/// What a configuration asks of one head.
enum Ask {
    /// Enabled or disabled as it is told, nothing set.
    AsTold,
    /// Enabled, with what `set` sets.
    On(Box<SetHead>),
}

impl Session {
    /// A client that bound the output manager at v4 and was told the heads.
    fn output_client(&mut self) -> (TestClient, ClientOutputManager) {
        let mut client = self.connect();
        let manager = client.bind_output_manager(4).expect("the manager");
        self.until(&mut client, "the heads are told", |_, c| {
            c.output_serial(manager).is_some()
        });
        (client, manager)
    }

    /// A configuration of `client` at its manager's serial: each told head as `asks` names
    /// it by connector (the others as told).
    fn configure_heads(
        &mut self,
        client: &mut TestClient,
        manager: ClientOutputManager,
        asks: &[(&str, Ask)],
    ) -> ClientConfiguration {
        let serial = client.output_serial(manager).expect("a serial");
        let configuration = client.create_output_configuration(manager, serial);
        for told in client
            .told_heads(manager)
            .into_iter()
            .filter(|h| !h.finished)
        {
            let head = told.head.expect("a head object");
            let ask = asks
                .iter()
                .find(|(name, _)| *name == told.name)
                .map(|(_, a)| a);
            match ask.unwrap_or(&Ask::AsTold) {
                Ask::AsTold if told.enabled => {
                    client.enable_output_head(configuration, head);
                }
                Ask::AsTold => client.disable_output_head(configuration, head),
                Ask::On(set) => {
                    let enabled = client.enable_output_head(configuration, head);
                    set(client, enabled, &told);
                }
            }
        }
        configuration
    }

    /// Iterates until `configuration` is answered, and returns the answer.
    fn answered(&mut self, client: &mut TestClient, configuration: ClientConfiguration) -> E {
        self.until(client, "the configuration is answered", |_, c| {
            !c.configuration_answers(configuration).is_empty()
        });
        client.configuration_answers(configuration)[0].clone()
    }
}

/// The head named `name` as `manager` told it.
fn told(client: &TestClient, manager: ClientOutputManager, name: &str) -> ToldHead {
    client
        .told_heads(manager)
        .into_iter()
        .rfind(|h| h.name == name && !h.finished)
        .expect("the head is told")
}

/// The told mode of `head` that is `w`x`h` at `refresh_mhz`.
fn told_mode(
    client: &TestClient,
    head: &ToldHead,
    w: i32,
    h: i32,
    refresh_mhz: i32,
) -> crate::testkit::client::ClientMode {
    *head
        .modes
        .iter()
        .find(|&&m| {
            let mode = client.told_mode(m);
            (mode.width, mode.height, mode.refresh_mhz) == (w, h, Some(refresh_mhz))
        })
        .expect("the mode is told")
}

/// 3 の 20, 3 の 23: each head as applied (enabled while shown, its mode, position, scale and
/// transform), its facts (name, description, size), adaptive sync as its last flip applied
/// it; a disabled head is told disabled.
#[test]
fn a_client_is_told_the_heads_as_applied() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let (client, manager) = s.output_client();

    let dp2 = told(&client, manager, "DP-2");
    assert!(dp2.enabled);
    assert_eq!(dp2.position, Some((0, 0)));
    assert_eq!(dp2.scale, Some(1.0));
    let current = client.told_mode(dp2.current_mode.expect("a current mode"));
    assert_eq!(
        (current.width, current.height, current.refresh_mhz),
        (600, 360, Some(60_000))
    );
    assert!(current.preferred);
    assert_eq!(dp2.adaptive_sync, Some(false));
    assert_eq!(dp2.make.as_deref(), Some("IOC"));
    assert!(dp2.description.ends_with(" - DP-2"), "{}", dp2.description);
    let dp4 = told(&client, manager, "DP-4");
    assert_eq!(dp4.position, Some((600, 0)));
    assert_eq!(dp4.modes.len(), 2);
    let hdmi = told(&client, manager, "HDMI-A-2");
    assert!(!hdmi.enabled);
    assert_eq!(hdmi.current_mode, None);
    s.end();
}

/// 付録 C の C-10 `the_answer_comes_before_the_heads` (4.13 の答えの順, P-18): an apply of DP-4 in
/// its other mode is answered `succeeded` first, then DP-4's current mode and one `done` of
/// the next serial; `outputs.toml` is the same file.
#[test]
fn the_answer_comes_before_the_heads_and_outputs_toml_stays() {
    let _slot = GpuSlot::acquire();
    let (mut s, dir) = on(DESK);
    let (mut client, manager) = s.output_client();
    let serial = client.output_serial(manager).expect("a serial");
    let before = client.output_management_events().len();

    let configuration = s.configure_heads(
        &mut client,
        manager,
        &[(
            "DP-4",
            Ask::On(Box::new(|c, h, told| {
                let m = told_mode(c, told, 640, 480, 60_000);
                c.set_output_head_mode(h, m);
            })),
        )],
    );
    client.apply_output_configuration(configuration);
    let answer = s.answered(&mut client, configuration);
    s.until(&mut client, "the heads are told again", |_, c| {
        c.output_serial(manager) != Some(serial)
    });

    assert_eq!(answer, E::Succeeded(configuration));
    let events = &client.output_management_events()[before..];
    let answered = events
        .iter()
        .position(|e| *e == E::Succeeded(configuration))
        .expect("the answer");
    let first_head_event = events
        .iter()
        .position(|e| matches!(e, E::CurrentMode(..)))
        .expect("DP-4's mode");
    assert!(answered < first_head_event, "{events:?}");
    assert_eq!(
        events.iter().filter(|e| matches!(e, E::Done(..))).count(),
        1,
        "one done: {events:?}"
    );
    let dp4 = told(&client, manager, "DP-4");
    let now = client.told_mode(dp4.current_mode.expect("a mode"));
    assert_eq!((now.width, now.height), (640, 480));
    assert_eq!(
        s.app.shown.get(DP4).map(|o| o.mode),
        Some(mode(640, 480, 60_000))
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("outputs.toml")).expect("the file"),
        DESK,
        "nothing is saved"
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// 付録 C の C-10 `apply_keeps_the_color_wishes` (2.1 の 4; m5b の 3 の 30): DP-2 in HDR keeps it
/// across an apply that moves DP-4; the color wishes and what the app wants of DP-2's color
/// are the same.
#[test]
fn an_apply_keeps_the_color_wishes() {
    let _slot = GpuSlot::acquire();
    let (mut s, dir) = on(HDR_DESK);
    s.until_no_flip_pending("the HDR frames are flipped");
    let color = |s: &Session| s.app.desired.get(DP2).map(|o| o.color);
    let before = color(&s);
    assert!(matches!(before, Some(DesiredColor::Hdr(_))), "{before:?}");
    let (mut client, manager) = s.output_client();

    let configuration = s.configure_heads(
        &mut client,
        manager,
        &[(
            "DP-4",
            Ask::On(Box::new(|c, h, _| c.set_output_head_position(h, 600, 40))),
        )],
    );
    client.apply_output_configuration(configuration);

    assert_eq!(
        s.answered(&mut client, configuration),
        E::Succeeded(configuration)
    );
    assert_eq!(color(&s), before);
    assert!(
        matches!(
            s.app.shown.get(DP2).map(|o| o.color),
            Some(DesiredColor::Hdr(_))
        ),
        "DP-2 shows HDR"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("outputs.toml")).expect("the file"),
        HDR_DESK
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// 4.4 `test` (付録 C の C-10): answered, and nothing changes: no head is told anything, the
/// app wants, shows and wishes what it did.
#[test]
fn a_test_is_answered_and_changes_nothing() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let (mut client, manager) = s.output_client();
    let state = s.outputs_state();
    let before = client.output_management_events().len();

    let configuration = s.configure_heads(
        &mut client,
        manager,
        &[(
            "DP-4",
            Ask::On(Box::new(|c, h, _| c.set_output_head_scale(h, 2.0))),
        )],
    );
    client.test_output_configuration(configuration);

    assert_eq!(
        s.answered(&mut client, configuration),
        E::Succeeded(configuration)
    );
    assert_eq!(
        &client.output_management_events()[before..],
        [E::Succeeded(configuration)]
    );
    assert_eq!(s.outputs_state(), state);
    s.end();
}

/// 付録 C の C-09 (3 の 21 (a); ADR-030 decision 19): two configurations of one serial applied
/// in one dispatch: the first changes the heads, so the second, whose client saw heads that
/// changed since, is cancelled (not read against the heads now); a configuration of an
/// older serial is cancelled too.
#[test]
fn a_configuration_of_a_serial_gone_by_is_cancelled() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let (mut client, manager) = s.output_client();

    let first = s.configure_heads(
        &mut client,
        manager,
        &[(
            "DP-4",
            Ask::On(Box::new(|c, h, _| c.set_output_head_position(h, 600, 30))),
        )],
    );
    let second = s.configure_heads(
        &mut client,
        manager,
        &[(
            "DP-4",
            Ask::On(Box::new(|c, h, _| c.set_output_head_position(h, 600, 60))),
        )],
    );
    client.apply_output_configuration(first);
    client.apply_output_configuration(second);

    assert_eq!(s.answered(&mut client, first), E::Succeeded(first));
    assert_eq!(s.answered(&mut client, second), E::Cancelled(second));
    assert_eq!(s.app.shown.get(DP4).map(|o| o.position.y()), Some(30));

    let stale = client.create_output_configuration(manager, 0);
    client.apply_output_configuration(stale);
    assert_eq!(s.answered(&mut client, stale), E::Cancelled(stale));
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// The user's answer J-3814 (a): a position that leaves a gap (DP-4 300 to the right of
/// DP-2, and 50 down) is packed by kokeWM's rule (`outputs.toml`'s and kokectl's), the
/// apply succeeds, and the heads told after `done` are where they were put.
#[test]
fn positions_with_a_gap_are_packed_and_told() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let (mut client, manager) = s.output_client();
    let serial = client.output_serial(manager);

    let configuration = s.configure_heads(
        &mut client,
        manager,
        &[(
            "DP-4",
            Ask::On(Box::new(|c, h, _| c.set_output_head_position(h, 900, 50))),
        )],
    );
    client.apply_output_configuration(configuration);

    assert_eq!(
        s.answered(&mut client, configuration),
        E::Succeeded(configuration)
    );
    s.until(&mut client, "the heads are told again", |_, c| {
        c.output_serial(manager) != serial
    });
    let shown = s.app.shown.get(DP4).expect("shown").position;
    assert_ne!((shown.x(), shown.y()), (900, 50), "packed");
    assert_ne!((shown.x(), shown.y()), (600, 0), "moved");
    assert_eq!(
        told(&client, manager, "DP-4").position,
        Some((shown.x(), shown.y()))
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// A session whose KMS refuses DP-4 lit in 320x240 (its preferred mode, which `outputs.toml`
/// leaves it in) and DP-4's chains from the start (the start's TEST is refused, and DP-4 one
/// head at a time): the app wants DP-4 and keeps it off (`refused_kept_off`).
fn with_dp4_refused() -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join("outputs.toml"), DESK).expect("written");
    let path = dir.path().to_str().expect("a UTF-8 path").to_owned();
    let cfg = config(&["--config-dir", &path]);
    let journal = TtyJournal::new();
    let (mut parts, validation) = parts_on(&cfg, LIMITS, &journal, DeviceState::new(), heads());
    parts.kms.refuse_configurations(ConfigRefusal::Mode {
        connector: DP4.0,
        mode: mode_facts(320, 240, 60_000, true),
    });
    for modifiers in [ScanoutModifiers::Explicit, ScanoutModifiers::Implicit] {
        parts.kms.refuse_chains(DP4.0, modifiers);
    }
    let mut s = Session::from_parts(&cfg, parts, journal, validation);
    s.until_no_flip_pending("the first frames are flipped");
    (s, dir)
}

/// The user's answer J-3815 (b): DP-4, which KMS refused at the start and the app keeps off,
/// is told disabled; a client enabling it has it tried again: KMS refusing it again (in
/// the mode the app wants of it) fails the change and nothing changes; once KMS takes its
/// chains, enabled in its other mode, it is lit and told enabled.
#[test]
fn a_head_kms_refused_is_tried_again_when_a_client_enables_it() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = with_dp4_refused();
    assert!(
        s.app.shown.get(DP4).is_none_or(|o| !o.enabled),
        "DP-4 is kept off"
    );
    assert!(
        s.app.desired.get(DP4).is_some_and(|o| o.enabled),
        "the app wants DP-4"
    );
    let (mut client, manager) = s.output_client();
    assert!(!told(&client, manager, "DP-4").enabled);
    let state = s.outputs_state();
    let refused = s.configure_heads(
        &mut client,
        manager,
        &[(
            "DP-4",
            Ask::On(Box::new(|c, h, _| c.set_output_head_position(h, 600, 0))),
        )],
    );
    client.apply_output_configuration(refused);

    assert_eq!(s.answered(&mut client, refused), E::Failed(refused));
    assert_eq!(s.outputs_state(), state, "nothing changed");
    assert!(!told(&client, manager, "DP-4").enabled);

    s.app.kms.accept_chains(DP4.0);
    let taken = s.configure_heads(
        &mut client,
        manager,
        &[(
            "DP-4",
            Ask::On(Box::new(|c, h, told| {
                let m = told_mode(c, told, 640, 480, 60_000);
                c.set_output_head_mode(h, m);
            })),
        )],
    );
    client.apply_output_configuration(taken);

    assert_eq!(s.answered(&mut client, taken), E::Succeeded(taken));
    s.until(&mut client, "DP-4 is told enabled", |_, c| {
        told(c, manager, "DP-4").enabled
    });
    assert!(s.app.shown.get(DP4).is_some_and(|o| o.enabled));
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// A change that leaves the head KMS refused off (disabled) does not try it, and applies.
#[test]
fn a_head_kms_refused_is_not_tried_when_a_client_leaves_it_off() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = with_dp4_refused();
    let (mut client, manager) = s.output_client();

    let configuration = s.configure_heads(
        &mut client,
        manager,
        &[(
            "DP-2",
            Ask::On(Box::new(|c, h, _| c.set_output_head_scale(h, 1.5))),
        )],
    );
    client.apply_output_configuration(configuration);

    assert_eq!(
        s.answered(&mut client, configuration),
        E::Succeeded(configuration)
    );
    assert!(s.app.shown.get(DP4).is_none_or(|o| !o.enabled));
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// 付録 C の C-08 `scene_fails_*` (J-3822): DP-4's chain made of its prepared buffer is not
/// taken (its scene cannot be made in the new mode): the change is rolled back, and DP-4 is
/// shown as before.
#[test]
fn scene_fails_rolls_the_change_back() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let before = s.app.shown.clone();
    s.app.kms.refuse_prepared_chains(DP4.0);
    let change = s.heads_change(&[(
        DP4,
        HeadWanted::Enabled(HeadSettings {
            mode: Some(HeadMode::Listed(mode(640, 480, 60_000))),
            ..HeadSettings::default()
        }),
    )]);

    let outcome = s.app.change_heads(&change);

    assert!(
        matches!(outcome, HeadsChangeOutcome::RolledBack(_)),
        "{outcome:?}"
    );
    assert_eq!(s.app.shown.get(DP4), before.get(DP4));
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// 付録 C の C-08 `rollback_fails_*` (J-3822): KMS refuses DP-4 in its new mode and in its mode
/// before: the configuration's own put-back fails, the change is `RollbackFailed` naming
/// DP-4 left off, and DP-4 is shown off (the wishes are as before: a later activation asks
/// for it again).
#[test]
fn rollback_fails_names_the_head_left_off() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let wishes = format!("{:?}", s.app.wishes);
    s.app.kms.refuse_prepared_chains(DP4.0);
    for modifiers in [ScanoutModifiers::Explicit, ScanoutModifiers::Implicit] {
        s.app.kms.refuse_chains(DP4.0, modifiers);
    }
    let change = s.heads_change(&[(
        DP4,
        HeadWanted::Enabled(HeadSettings {
            mode: Some(HeadMode::Listed(mode(640, 480, 60_000))),
            ..HeadSettings::default()
        }),
    )]);

    let outcome = s.app.change_heads(&change);

    match &outcome {
        HeadsChangeOutcome::RollbackFailed { off, .. } => assert_eq!(off, &[DP4]),
        other => panic!("{other:?}"),
    }
    assert!(
        s.app.shown.get(DP4).is_some_and(|o| !o.enabled),
        "DP-4 is shown off"
    );
    assert_eq!(format!("{:?}", s.app.wishes), wishes);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// 4.13 "後の hotplug と読み直し" (J-3822): after a change was rolled back, HDMI-A-2 is
/// unplugged and plugged again (the wishes are followed again): DP-4 is shown as before the
/// change, not as the change asked.
#[test]
fn a_hotplug_after_a_rolled_back_change_does_not_bring_it_back() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let dp4 = s.app.shown.get(DP4).copied();
    s.app.kms.refuse_prepared_chains(DP4.0);
    let change = s.heads_change(&[(
        DP4,
        HeadWanted::Enabled(HeadSettings {
            mode: Some(HeadMode::Listed(mode(640, 480, 60_000))),
            ..HeadSettings::default()
        }),
    )]);
    let outcome = s.app.change_heads(&change);
    assert!(
        matches!(outcome, HeadsChangeOutcome::RolledBack(_)),
        "{outcome:?}"
    );
    s.app.kms.accept_chains(DP4.0);

    let mut client = s.connect();
    for connected in [false, true] {
        s.app.kms.set_connected(HDMI.0, connected);
        s.udev.connectors_changed();
        s.until(&mut client, "the heads follow the connectors", |s, _| {
            s.app.configured.heads().iter().any(|h| h.id == HDMI) == connected
        });
    }
    s.until_no_flip_pending("the frames are flipped");

    assert_eq!(s.app.shown.get(DP4).copied(), dp4);
    s.end();
}
