// SPDX-License-Identifier: GPL-3.0-or-later
//! The applications' global shortcuts through the compositor's one input path (ADR-037): what
//! sets one off and what does not, that its release always follows, and once the whole way
//! from a key to an application through the real xdg-desktop-portal.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use calloop::EventLoop;
use calloop::channel::Event;
use koke_dbus::shortcuts::{
    AskedShortcut, BindRequest, GlobalShortcuts, SessionId, ShortcutsRecorder, ToldShortcuts,
};
use koke_dbus::{DbusConfig, DbusEvent, DbusService, Face, Faces, Reply};
use koke_policy::contract::{
    BindingAction, BindingDecl, BindingFlags, CallbackId, Command, GridCell, GroupDecl, GroupId,
    PolicyOutputId,
};

use super::ShortcutsQuery;
use super::portal_app::{PortalApp, PortalBus, Told};
use crate::app::overview::Mode;
use crate::app::portal::{PortalBackend, PortalMessage};
use crate::config::parse;
use crate::input::InputEvent;
use crate::output::FrameId;
use crate::testkit::client::{ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{KEY_F1, KEY_F2, KEY_LEFTMETA, KEY_LEFTSHIFT};

const TIMEOUT: Duration = Duration::from_secs(10);
const TALK: &str = "org.example.Talk";
const OTHER: &str = "org.example.Other";

/// The compositor with a window that has the focus, and what it tells the portal.
struct Desk {
    f: Fixture,
    app: TestClient,
    window: ClientToplevel,
    portal: ShortcutsRecorder,
}

impl Desk {
    fn new(config: &str) -> Self {
        let mut f = Fixture::new().expect("a fixture");
        let mut app = f.connect().expect("a client");
        let window = f.map_toplevel(&mut app).expect("a mapped toplevel");
        f.roundtrip(&mut app).expect("a roundtrip");
        let (handle, portal) = ShortcutsRecorder::new();
        f.state_mut().link_shortcuts(handle);
        let mut desk = Self {
            f,
            app,
            window,
            portal,
        };
        desk.configure(config);
        desk
    }

    fn configure(&mut self, config: &str) {
        let config = parse(config).expect("a configuration");
        self.f.state_mut().use_config(config);
    }

    /// Binds the shortcuts `ids` of `app_id` to `session`: the keys each has.
    fn bind(&mut self, session: u64, app_id: &str, ids: &[&str]) -> Vec<String> {
        let shortcuts = ids
            .iter()
            .map(|id| AskedShortcut {
                id: (*id).into(),
                description: String::new(),
                preferred_trigger: Some("LOGO+F2".into()),
            })
            .collect();
        let (answer, reply) = Reply::channel();
        let request = BindRequest {
            session: SessionId::from_raw(session),
            app_id: app_id.into(),
            shortcuts,
        };
        self.ask(ShortcutsQuery::Bind(request, answer));
        let bound = reply.wait_blocking(TIMEOUT).expect("an answer");
        bound.into_iter().map(|s| s.trigger).collect()
    }

    /// Opens the expo of two workspaces, as the policy's binding does.
    fn open_expo(&mut self) {
        self.f.bypass_trial_markers();
        let output = self.f.output_id();
        let groups = (1..=2)
            .map(|n| GroupDecl {
                id: GroupId(n),
                name: n.to_string(),
                output: None,
                cell: Some(GridCell {
                    column: n - 1,
                    row: 0,
                }),
            })
            .collect();
        let shown = Command::ActivateGroup {
            output: PolicyOutputId(output.0),
            group: GroupId(1),
            transition: None,
        };
        let state = self.f.state_mut();
        state.apply_commands(vec![Command::DeclareGroups(groups), shown], 2);
        self.f.pointer_at(300.0, 300.0);
        self.f.state_mut().open_expo();
        let shown = self.f.state().overview_shown();
        assert_eq!(shown, Some((Mode::Expo, output)), "the expo opens");
    }

    fn close(&mut self, session: u64) {
        self.ask(ShortcutsQuery::Closed(SessionId::from_raw(session)));
    }

    fn ask(&mut self, query: ShortcutsQuery) {
        self.f.state_mut().answer_shortcuts(query);
    }

    /// What the portal was told since the last call: `+ID` down, `-ID` up, `ID=KEYS` for
    /// each shortcut of a session whose keys changed; each after its session's number.
    fn told(&self) -> Vec<String> {
        self.portal
            .take()
            .into_iter()
            .map(|told| {
                let number = |id: SessionId| {
                    (0..9)
                        .find(|&n| SessionId::from_raw(n) == id)
                        .expect("a test's session")
                };
                match told {
                    ToldShortcuts::Activated(s, id, _) => format!("{}+{id}", number(s)),
                    ToldShortcuts::Deactivated(s, id, _) => format!("{}-{id}", number(s)),
                    ToldShortcuts::Changed(s, now) => {
                        let now: Vec<_> = now
                            .into_iter()
                            .map(|s| format!("{}={}", s.id, s.trigger))
                            .collect();
                        format!("{} {}", number(s), now.join(" "))
                    }
                }
            })
            .collect()
    }

    /// The keys the window got since the last call.
    fn typed(&mut self) -> Vec<(u32, bool)> {
        self.f.roundtrip(&mut self.app).expect("a roundtrip");
        let keys = self.app.keys();
        self.app.take_seat_events();
        keys
    }
}

/// Talk's shortcut takes F1, its mute only watches F2.
const CONFIG: &str = r#"
[global_shortcuts."org.example.Talk"]
talk = "F1"
mute = { key = "F2", consume = false }
"#;

/// A desk with Talk's shortcuts of [`CONFIG`] bound, and nothing told yet.
fn talking() -> Desk {
    let mut desk = Desk::new(CONFIG);
    assert_eq!(desk.bind(1, TALK, &["talk", "mute"]), ["F1", "F2"]);
    assert_eq!(desk.told(), [""; 0], "the answer told the keys");
    desk.typed();
    desk
}

#[test]
fn a_press_and_its_release_are_told_and_the_key_is_taken_or_goes_on() {
    let mut desk = talking();
    desk.f.key(KEY_F1, true);
    assert_eq!(desk.told(), ["1+talk"]);
    desk.f.key(KEY_F1, false);
    assert_eq!(desk.told(), ["1-talk"]);
    assert_eq!(desk.typed(), []);

    desk.f.key(KEY_LEFTSHIFT, true);
    desk.f.key(KEY_F2, true);
    assert_eq!(desk.told(), ["1+mute"], "Shift held to run");
    desk.f.key(KEY_F2, false);
    desk.f.key(KEY_LEFTSHIFT, false);
    assert_eq!(desk.told(), ["1-mute"]);
    let typed = desk.typed();
    assert!(typed.contains(&(KEY_F2, true)) && typed.contains(&(KEY_F2, false)));
}

/// An application learns of its own ids' keys alone, though another's shortcut has the same
/// id, and one key may be both's.
#[test]
fn an_application_is_told_of_its_own_shortcuts_alone() {
    let mut desk = talking();
    assert_eq!(desk.bind(2, OTHER, &["talk"]), [""]);
    desk.f.key_combo(&[KEY_F1]);
    assert_eq!(desk.told(), ["1+talk", "1-talk"]);

    desk.configure(&format!(
        "{CONFIG}[global_shortcuts.\"{OTHER}\"]\ntalk = \"F1\""
    ));
    assert_eq!(desk.told(), ["2 talk=F1"]);
    desk.f.key_combo(&[KEY_F1]);
    assert_eq!(desk.told(), ["1+talk", "2+talk", "1-talk", "2-talk"]);
}

/// The lock takes the keyboard: what is held is let go, and nothing is set off under it.
#[test]
fn the_lock_lets_a_shortcut_go_and_none_is_set_off_under_it() {
    let mut desk = talking();
    desk.f.key(KEY_F1, true);
    desk.f.key(KEY_F2, true);
    assert_eq!(desk.told(), ["1+talk", "1+mute"]);
    let mut locker = desk.f.connect().expect("a client");
    locker.lock_session().expect("a lock");
    desk.f.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(desk.told(), ["1-talk", "1-mute"]);
    desk.f.key(KEY_F1, false);
    desk.f.key(KEY_F2, false);
    desk.f.key_combo(&[KEY_F1]);
    desk.f.key_combo(&[KEY_F2]);
    assert_eq!(desk.told(), [""; 0]);
}

/// The VT leaves with the key down (its release goes to another session): it is let go, and
/// the next press after the return is one.
#[test]
fn leaving_the_vt_lets_a_shortcut_go() {
    let mut desk = talking();
    desk.f.key(KEY_F1, true);
    desk.f.state_mut().session_pausing();
    assert_eq!(desk.told(), ["1+talk", "1-talk"]);
    desk.f
        .inject(InputEvent::KeyboardReset { held: Vec::new() });
    assert_eq!(desk.told(), [""; 0]);
    desk.f.key_combo(&[KEY_F1]);
    assert_eq!(desk.told(), ["1+talk", "1-talk"]);
}

/// A nested host's keyboard leaves: the reset alone lets go.
#[test]
fn a_reset_of_the_keyboard_lets_a_shortcut_go() {
    let mut desk = talking();
    desk.f.key(KEY_F2, true);
    desk.f
        .inject(InputEvent::KeyboardReset { held: Vec::new() });
    assert_eq!(desk.told(), ["1+mute", "1-mute"]);
}

/// The focus changes and an overview opens while the key is held: its release is still told.
#[test]
fn a_shortcut_is_held_over_a_change_of_focus_and_into_an_overview() {
    let mut desk = talking();
    desk.f.key(KEY_F2, true);
    desk.f.map_toplevel(&mut desk.app).expect("another window");
    assert_eq!(desk.told(), ["1+mute"]);
    desk.open_expo();
    assert_eq!(desk.told(), [""; 0]);
    desk.f.key(KEY_F2, false);
    assert_eq!(desk.told(), ["1-mute"]);
    desk.f.key_combo(&[KEY_F2]);
    assert_eq!(desk.told(), [""; 0], "the overview has the keys");
}

/// The session closes, or binds other shortcuts, or the user takes the keys away, with the
/// key down: the shortcut is told released, once, before its new keys.
#[test]
fn unbinding_or_rebinding_under_a_held_key_is_safe() {
    let mut desk = talking();
    desk.f.key(KEY_F1, true);
    desk.told();
    desk.configure("[global_shortcuts.\"org.example.Talk\"]\ntalk = \"F2\"");
    assert_eq!(desk.told(), ["1-talk", "1 talk=F2 mute="]);
    desk.f.key(KEY_F1, false);
    assert_eq!(desk.told(), [""; 0]);
    assert_eq!(desk.typed(), [], "the release goes where the press went");
    desk.f.key_combo(&[KEY_F1]);
    assert_eq!(desk.typed(), [(KEY_F1, true), (KEY_F1, false)]);

    desk.f.key(KEY_F2, true);
    desk.told();
    assert_eq!(desk.bind(1, TALK, &["mute"]), [""]);
    assert_eq!(desk.told(), ["1-talk"], "talk is bound no longer");
    desk.f.key(KEY_F2, false);

    assert_eq!(desk.bind(1, TALK, &["talk"]), ["F2"]);
    desk.f.key(KEY_F2, true);
    desk.close(1);
    desk.f.key(KEY_F2, false);
    // The portal, which closed the session, tells nobody (`face_tests`).
    assert_eq!(desk.told(), ["1+talk", "1-talk"]);
    desk.f.key_combo(&[KEY_F2]);
    assert_eq!(desk.typed(), [(KEY_F2, true), (KEY_F2, false)]);
}

/// A reload that leaves a shortcut its keys does not interrupt it.
#[test]
fn a_reload_that_keeps_the_keys_keeps_the_shortcut_held() {
    let mut desk = talking();
    desk.f.key(KEY_F1, true);
    desk.configure(&format!("{CONFIG}[cursor]\nsize = 32"));
    assert_eq!(desk.told(), ["1+talk"]);
    desk.f.key(KEY_F1, false);
    assert_eq!(desk.told(), ["1-talk"]);
}

/// The configuration's binding of the same keys wins, and the shortcut has none, which the
/// list says why; the policy's gives way to the user's keys.
#[test]
fn the_users_bindings_win_over_a_shortcut_and_it_over_the_policys() {
    let mut desk = Desk::new(
        "[global_shortcuts.\"org.example.Talk\"]\ntalk = \"Mod+F1\"\nmute = \"Mod+F2\"\n\
         [bindings]\n\"Mod+F1\" = \"reload-config\"",
    );
    let decl = BindingDecl {
        spec: "Mod+F2".into(),
        action: BindingAction::Callback(CallbackId(1)),
        flags: BindingFlags::default(),
    };
    desk.f.state_mut().set_policy_bindings(vec![decl]);
    assert_eq!(desk.bind(1, TALK, &["talk", "mute"]), ["", "Super+F2"]);
    desk.f.key_combo(&[KEY_LEFTMETA, KEY_F1]);
    desk.f.key_combo(&[KEY_LEFTMETA, KEY_F2]);
    assert_eq!(desk.told(), ["1+mute", "1-mute"]);
    let list = desk.f.state().global_shortcuts_list();
    let talk = &list.apps[0].shortcuts[0];
    assert_eq!((talk.id.as_str(), &talk.keys), ("talk", &None));
    assert!(talk.problem.is_some(), "{talk:?}");
}

/// What an application would like is its keys only under `auto_assign`, and not when the
/// policy binds them (now or later).
#[test]
fn auto_assign_never_takes_what_the_policy_binds() {
    let mut desk = Desk::new("");
    assert_eq!(desk.bind(1, TALK, &["talk"]), [""]);
    desk.configure("[global_shortcuts]\nauto_assign = true");
    assert_eq!(desk.told(), ["1 talk=Super+F2"]);
    let decl = BindingDecl {
        spec: "Mod+F2".into(),
        action: BindingAction::Callback(CallbackId(1)),
        flags: BindingFlags::default(),
    };
    desk.f.key(KEY_LEFTMETA, true);
    desk.f.key(KEY_F2, true);
    desk.told();
    desk.f.state_mut().set_policy_bindings(vec![decl]);
    assert_eq!(desk.told(), ["1-talk", "1 talk="], "also while it is held");
    desk.f.key(KEY_F2, false);
    desk.f.key(KEY_LEFTMETA, false);
    desk.f.key_combo(&[KEY_LEFTMETA, KEY_F2]);
    assert_eq!(desk.told(), [""; 0]);
}

/// A window that inhibits the shortcuts (a game, a remote desktop) keeps its keys, but those
/// the user flagged.
#[test]
fn an_inhibitor_keeps_the_keys_but_of_a_flagged_shortcut() {
    let mut desk = Desk::new(
        "[global_shortcuts.\"org.example.Talk\"]\ntalk = \"F1\"\n\
         mute = { key = \"F2\", consume = false, when_inhibited = true }",
    );
    desk.bind(1, TALK, &["talk", "mute"]);
    desk.app.inhibit_shortcuts(desk.window).expect("inhibited");
    desk.typed();
    desk.f.key_combo(&[KEY_F1]);
    desk.f.key_combo(&[KEY_F2]);
    assert_eq!(desk.told(), ["1+mute", "1-mute"]);
    assert_eq!(
        desk.typed(),
        [
            (KEY_F1, true),
            (KEY_F1, false),
            (KEY_F2, true),
            (KEY_F2, false)
        ]
    );
}

/// No program types a shortcut: a virtual keyboard's key goes where it went without one, and
/// does not end one the user holds.
#[test]
fn a_virtual_keyboard_sets_no_shortcut_off() {
    let mut desk = talking();
    let mut remote = desk.f.connect().expect("a client");
    remote.start_virtual_keyboard().expect("a keyboard");
    let mut press = |desk: &mut Desk, key, pressed| {
        remote.virtual_key(key, pressed).expect("a key");
        desk.f.roundtrip(&mut remote).expect("a roundtrip");
    };
    for key in [KEY_F1, KEY_F2] {
        press(&mut desk, key, true);
        press(&mut desk, key, false);
    }
    assert_eq!(desk.told(), [""; 0]);
    let typed = desk.typed();
    for key in [KEY_F1, KEY_F2] {
        assert!(typed.contains(&(key, true)), "{key}: {typed:?}");
    }

    desk.f.key(KEY_F2, true);
    press(&mut desk, KEY_F2, true);
    press(&mut desk, KEY_F2, false);
    assert_eq!(desk.told(), ["1+mute"]);
    desk.f.key(KEY_F2, false);
    assert_eq!(desk.told(), ["1-mute"]);
}

/// Nor does a virtual keyboard's modifier make a key the user types a shortcut's, or keep it
/// from being one.
#[test]
fn a_virtual_keyboards_modifiers_count_for_no_shortcut() {
    let mut desk =
        Desk::new("[global_shortcuts.\"org.example.Talk\"]\ntalk = \"Shift+F1\"\nmute = \"F2\"");
    desk.bind(1, TALK, &["talk", "mute"]);
    desk.typed();
    let mut remote = desk.f.connect().expect("a client");
    remote.start_virtual_keyboard().expect("a keyboard");
    remote.virtual_key(KEY_LEFTSHIFT, true).expect("a key");
    desk.f.roundtrip(&mut remote).expect("a roundtrip");

    desk.f.key_combo(&[KEY_F1]);
    assert_eq!(desk.told(), [""; 0], "the user holds no Shift");
    assert!(desk.typed().contains(&(KEY_F1, true)), "a plain key");
    desk.f.key_combo(&[KEY_F2]);
    assert_eq!(desk.told(), ["1+mute", "1-mute"]);
    desk.f.key_combo(&[KEY_LEFTSHIFT, KEY_F1]);
    assert_eq!(desk.told(), ["1+talk", "1-talk"]);
}

/// While an agent has the desktop, the keys are withheld from it, and none sets a shortcut
/// off.
#[test]
fn an_agents_desktop_takes_no_shortcut() {
    use crate::app::agent::{Decision, Scope};
    let mut desk = talking();
    let output = desk.f.output_id();
    let state = desk.f.state_mut();
    let peer = state.agent_connect(200).expect("an agent");
    state.agent_propose(peer, Scope::Desktop).expect("asked");
    // The user can answer only a prompt that was on the screen.
    let revision = state.agent_revision();
    state.agent_panels(output);
    state.agent_submitted(output, FrameId(revision));
    state.agent_shown(output, FrameId(revision));
    state.agent_decide(revision, Decision::Allow);
    assert!(state.agent_desktop());
    desk.f.key_combo(&[KEY_F1]);
    desk.f.key_combo(&[KEY_F2]);
    assert_eq!(desk.told(), [""; 0]);
}

/// While input waits for the policy's answer, a shortcut's press and release wait with it and
/// come in order.
#[test]
fn a_shortcut_waits_for_the_policys_answer_in_order() {
    let mut desk = talking();
    let awaited = desk.f.state_mut().policy.pretend_awaiting();
    desk.f.key_combo(&[KEY_F1]);
    assert_eq!(desk.told(), [""; 0]);
    desk.f.state_mut().policy.pretend_answered(awaited);
    crate::app::input::release_held(desk.f.state_mut());
    assert_eq!(desk.told(), ["1+talk", "1-talk"]);
}

/// The list has every application that asked, also once it left, and what only the
/// configuration names.
#[test]
fn the_list_has_what_was_asked_and_what_is_configured() {
    let mut desk = talking();
    desk.bind(2, OTHER, &["menu"]);
    desk.close(2);
    desk.configure(&format!("{CONFIG}old = \"none\""));
    let list = desk.f.state().global_shortcuts_list();
    assert!(list.portal && !list.auto_assign);
    let apps: Vec<_> = list
        .apps
        .iter()
        .map(|app| {
            let ids: Vec<_> = app
                .shortcuts
                .iter()
                .map(|s| (s.id.as_str(), s.keys.as_deref(), s.consume, s.asked))
                .collect();
            (app.app_id.as_str(), app.connected, ids)
        })
        .collect();
    assert_eq!(
        apps,
        [
            (OTHER, false, vec![("menu", None, false, true)]),
            (
                TALK,
                true,
                vec![
                    ("talk", Some("F1"), true, true),
                    ("mute", Some("F2"), false, true),
                    ("old", None, false, false),
                ]
            ),
        ]
    );
}

/// A key's whole way: from the keyboard through the compositor, koke-dbus and the real
/// xdg-desktop-portal to the application, and its release.
#[test]
fn a_key_reaches_the_application_through_the_real_frontend() {
    let Some(bus) = PortalBus::start("gs-whole", &[TALK]) else {
        return;
    };
    let config = format!("[global_shortcuts.\"{TALK}\"]\ntalk = \"F1\"");
    let mut f = Fixture::new().expect("a fixture");
    f.state_mut()
        .use_config(parse(&config).expect("a configuration"));
    let mut main_loop: EventLoop<'static, Fixture> = EventLoop::try_new().expect("a loop");
    let (sender, channel) = calloop::channel::channel();
    main_loop
        .handle()
        .insert_source(channel, |event, _, f: &mut Fixture| {
            if let Event::Msg(PortalMessage::Query(query)) = event {
                f.state_mut().answer_portal(query);
            }
        })
        .expect("the channel's source");
    let backend = Arc::new(PortalBackend::new(sender));
    let (shortcuts, handle) = GlobalShortcuts::new(Arc::clone(&backend) as Arc<_>);
    let (events_tx, events) = mpsc::channel();
    let (_service, _mutter) = DbusService::start_with_shortcuts(
        DbusConfig::new(
            Some(bus.address()),
            Faces::none().with(Face::GlobalShortcuts),
        ),
        backend,
        shortcuts,
        move |event| {
            let _ = events_tx.send(event);
        },
        |_| {},
    )
    .expect("the D-Bus thread");
    f.state_mut().link_shortcuts(handle);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let (steps_tx, steps) = mpsc::channel();
    let app = std::thread::spawn(move || {
        let app = PortalApp::register(&bus, TALK);
        let session = app.create_session().expect("a session");
        let bound = app.bind(&session, &[("talk", "Push to talk", None), ("x", "", None)]);
        steps_tx.send(()).expect("the test waits");
        let told: Vec<_> = (0..3).map(|_| app.told()).collect();
        (bound, told)
    });
    let mut pump = |f: &mut Fixture, done: &dyn Fn() -> bool| {
        for _ in 0..2000 {
            if done() {
                return;
            }
            main_loop
                .dispatch(Some(Duration::from_millis(5)), f)
                .expect("a dispatch");
        }
        panic!("the application did not get there");
    };
    pump(&mut f, &|| steps.try_recv().is_ok());
    f.key_combo(&[KEY_F1]);
    f.state_mut()
        .use_config(parse("").expect("a configuration"));
    pump(&mut f, &|| app.is_finished());

    let (bound, told) = app.join().expect("the application");
    let own = |id: &str, keys: &str| (id.to_owned(), keys.to_owned());
    assert_eq!(bound, Ok(vec![own("talk", "F1"), own("x", "")]));
    let [
        Told::Activated(down, at),
        Told::Deactivated(up, until),
        Told::Changed(now),
    ] = &told[..]
    else {
        panic!("{told:?}");
    };
    assert_eq!((down.as_str(), up.as_str()), ("talk", "talk"));
    assert!(at <= until, "{told:?}");
    assert_eq!(now, &[own("talk", ""), own("x", "")]);
}
