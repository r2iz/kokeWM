// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (D9): the import against a fake of the user's service managers, which records every
//! call; nothing here reaches the real systemd or bus.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::rc::Rc;

use tracing::Level;

use super::{ActivationEnv, ImportError, PORTAL_UNITS, SessionKind, import};
use crate::testkit::log_capture::capture;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Call {
    Values(Vec<String>),
    Apply(Vec<(String, Option<String>)>),
    Stop(Vec<String>),
    StartSession,
}

/// The unit the fake says holds the graphical session.
const SESSION_UNIT: &str = "fake-graphical-session.service";

/// The service managers' environment, its calls, and the calls it fails.
#[derive(Default)]
struct Managers {
    env: BTreeMap<String, String>,
    calls: Vec<Call>,
    unreadable: bool,
    failing_applies: usize,
    failing_session: bool,
}

/// A fake that shares its state with the test.
#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Managers>>);

impl Fake {
    fn with(env: &[(&str, &str)]) -> Self {
        let fake = Self::default();
        fake.0.borrow_mut().env = env
            .iter()
            .map(|&(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        fake
    }

    fn calls(&self) -> Vec<Call> {
        self.0.borrow().calls.clone()
    }

    fn env(&self) -> BTreeMap<String, String> {
        self.0.borrow().env.clone()
    }
}

fn text(s: &OsString) -> String {
    s.clone().into_string().unwrap()
}

impl ActivationEnv for Fake {
    fn values(&mut self, keys: &[OsString]) -> Result<Vec<Option<OsString>>, ImportError> {
        let mut managers = self.0.borrow_mut();
        managers
            .calls
            .push(Call::Values(keys.iter().map(text).collect()));
        if managers.unreadable {
            return Err(ImportError::Unreadable("fake".into()));
        }
        Ok(keys
            .iter()
            .map(|k| managers.env.get(&text(k)).map(OsString::from))
            .collect())
    }

    fn apply(&mut self, vars: &[(OsString, Option<OsString>)]) -> Result<(), ImportError> {
        let mut managers = self.0.borrow_mut();
        let vars: Vec<(String, Option<String>)> = vars
            .iter()
            .map(|(k, v)| (text(k), v.as_ref().map(text)))
            .collect();
        managers.calls.push(Call::Apply(vars.clone()));
        if managers.failing_applies > 0 {
            managers.failing_applies -= 1;
            // Half done, as a command that failed after another succeeded.
            if let Some((key, value)) = vars.first() {
                set(&mut managers.env, key, value.as_deref());
            }
            return Err(ImportError::Failed {
                program: "fake",
                status: "exit status: 1".into(),
            });
        }
        for (key, value) in &vars {
            set(&mut managers.env, key, value.as_deref());
        }
        Ok(())
    }

    fn stop_units(&mut self, units: &[&str]) -> Result<(), ImportError> {
        let mut managers = self.0.borrow_mut();
        managers
            .calls
            .push(Call::Stop(units.iter().map(|&u| u.to_owned()).collect()));
        if managers.unreadable {
            return Err(ImportError::Unreadable("fake".into()));
        }
        Ok(())
    }

    fn start_graphical_session(&mut self) -> Result<String, ImportError> {
        let mut managers = self.0.borrow_mut();
        managers.calls.push(Call::StartSession);
        if managers.failing_session {
            return Err(ImportError::Failed {
                program: "fake",
                status: "exit status: 1".into(),
            });
        }
        Ok(SESSION_UNIT.to_owned())
    }
}

fn set(env: &mut BTreeMap<String, String>, key: &str, value: Option<&str>) {
    match value {
        Some(value) => env.insert(key.to_owned(), value.to_owned()),
        None => env.remove(key),
    };
}

fn session() -> Vec<(OsString, OsString)> {
    [
        ("WAYLAND_DISPLAY", "kokewm-0"),
        ("DISPLAY", ":0"),
        ("XDG_CURRENT_DESKTOP", "kokeWM"),
    ]
    .iter()
    .map(|&(k, v)| (k.into(), v.into()))
    .collect()
}

fn keys() -> Vec<String> {
    ["WAYLAND_DISPLAY", "DISPLAY", "XDG_CURRENT_DESKTOP"]
        .map(String::from)
        .into()
}

fn some(vars: &[(&str, &str)]) -> Vec<(String, Option<String>)> {
    vars.iter()
        .map(|&(k, v)| (k.to_owned(), Some(v.to_owned())))
        .collect()
}

/// Off (the default): the service managers are never asked or changed.
#[test]
fn off_never_calls_the_importer() {
    let fake = Fake::with(&[("WAYLAND_DISPLAY", "wayland-1")]);
    for session_kind in [SessionKind::Own, SessionKind::Nested, SessionKind::Headless] {
        assert!(import(false, session_kind, &session(), fake.clone()).is_none());
    }
    assert_eq!(fake.calls(), []);
}

/// Nested, the host's session is not kokeWM's; headless, no one's (m3-plan R2): the import
/// is refused without asking, and no graphical session is brought up (fix 4, J-8304).
#[test]
fn a_nested_or_headless_session_never_calls_the_importer() {
    let fake = Fake::with(&[("WAYLAND_DISPLAY", "wayland-1")]);
    for session_kind in [SessionKind::Nested, SessionKind::Headless] {
        assert!(import(true, session_kind, &session(), fake.clone()).is_none());
    }
    assert_eq!(fake.calls(), []);
}

/// kokeWM's own session: the earlier values are read, the session's set (and the graphical
/// session brought up), and the exit puts each back (or unsets it).
#[test]
fn an_import_sets_the_session_and_the_exit_restores_it() {
    let before = [("WAYLAND_DISPLAY", "wayland-1"), ("LANG", "ja_JP.UTF-8")];
    let fake = Fake::with(&before);

    let imported = import(true, SessionKind::Own, &session(), fake.clone()).expect("imported");

    assert_eq!(
        fake.calls(),
        [
            Call::Values(keys()),
            Call::Apply(some(&[
                ("WAYLAND_DISPLAY", "kokewm-0"),
                ("DISPLAY", ":0"),
                ("XDG_CURRENT_DESKTOP", "kokeWM"),
            ])),
            Call::StartSession,
        ]
    );
    imported.restore().expect("restored");
    assert_eq!(
        fake.calls().last(),
        Some(&Call::Apply(vec![
            ("WAYLAND_DISPLAY".into(), Some("wayland-1".into())),
            ("DISPLAY".into(), None),
            ("XDG_CURRENT_DESKTOP".into(), None),
        ]))
    );
    let expected: BTreeMap<String, String> = before
        .iter()
        .map(|&(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    assert_eq!(fake.env(), expected);
}

/// Without the earlier values nothing could be put back at the exit: nothing is imported.
#[test]
fn nothing_is_imported_when_the_earlier_values_cannot_be_read() {
    let fake = Fake::default();
    fake.0.borrow_mut().unreadable = true;

    assert!(import(true, SessionKind::Own, &session(), fake.clone()).is_none());

    assert_eq!(fake.calls(), [Call::Values(keys())]);
}

/// An import that failed halfway is undone at once.
#[test]
fn a_failed_import_is_undone() {
    let fake = Fake::with(&[("WAYLAND_DISPLAY", "wayland-1")]);
    fake.0.borrow_mut().failing_applies = 1;

    assert!(import(true, SessionKind::Own, &session(), fake.clone()).is_none());

    assert_eq!(fake.calls().len(), 3, "{:?}", fake.calls());
    let expected: BTreeMap<String, String> =
        [("WAYLAND_DISPLAY".to_owned(), "wayland-1".to_owned())].into();
    assert_eq!(fake.env(), expected);
}

/// m3-plan P7 (X5 4): once kokeWM's faces are ready, the portal and its GNOME backend are
/// stopped, both, so that the next request activates them in this session: the frontend
/// does not read a backend that came back again. Only an import that was done does it, and
/// a failure to stop them is a WARN.
#[test]
fn the_portals_are_stopped_for_the_next_request_to_start_them_again() {
    assert_eq!(
        PORTAL_UNITS,
        [
            "xdg-desktop-portal-gnome.service",
            "xdg-desktop-portal.service"
        ]
    );
    let fake = Fake::with(&[]);
    let vars = [(
        OsString::from("XDG_SESSION_TYPE"),
        OsString::from("wayland"),
    )];
    let mut imported = import(true, SessionKind::Own, &vars, fake.clone()).expect("imported");
    imported.restart_portals();
    let calls = fake.calls();
    assert_eq!(
        calls.last(),
        Some(&Call::Stop(PORTAL_UNITS.map(str::to_owned).to_vec()))
    );

    fake.0.borrow_mut().unreadable = true;
    imported.restart_portals();
    assert_eq!(
        fake.calls().len(),
        calls.len() + 1,
        "tried, and only a WARN"
    );
}

/// Fix 4 (J-8300): an import brings up the graphical session once the variables are set
/// (what it starts sees them), and before the portals start again: xdg-desktop-portal-gnome
/// requires `graphical-session.target`, so the portals the next request starts find it up.
#[test]
fn the_graphical_session_comes_up_after_the_import_and_before_the_portals_restart() {
    let fake = Fake::with(&[]);

    let mut imported = import(true, SessionKind::Own, &session(), fake.clone()).expect("imported");
    imported.restart_portals();

    assert_eq!(
        fake.calls(),
        [
            Call::Values(keys()),
            Call::Apply(some(&[
                ("WAYLAND_DISPLAY", "kokewm-0"),
                ("DISPLAY", ":0"),
                ("XDG_CURRENT_DESKTOP", "kokeWM"),
            ])),
            Call::StartSession,
            Call::Stop(PORTAL_UNITS.map(str::to_owned).to_vec()),
        ]
    );
}

/// Fix 4 (J-8302, J-8323): the exit stops the unit that holds the graphical session
/// (without waiting) before the variables get their earlier values back. The target, and
/// the portals bound to it, go down once no running unit needs it (the GNOME portal ends
/// with its Wayland connection), so that little starts in the session again with the
/// variables undone.
#[test]
fn the_exit_ends_the_graphical_session_before_it_restores_the_variables() {
    let fake = Fake::with(&[("WAYLAND_DISPLAY", "wayland-1")]);
    let imported = import(true, SessionKind::Own, &session(), fake.clone()).expect("imported");
    let at_exit = fake.calls().len();

    imported.restore().expect("restored");

    assert_eq!(
        fake.calls()[at_exit..],
        [
            Call::Stop(vec![SESSION_UNIT.to_owned()]),
            Call::Apply(vec![
                ("WAYLAND_DISPLAY".into(), Some("wayland-1".into())),
                ("DISPLAY".into(), None),
                ("XDG_CURRENT_DESKTOP".into(), None),
            ]),
        ]
    );
}

/// Fix 4 (J-8302): a session unit that cannot be stopped at the exit is a WARN (its holder
/// ends it with kokeWM's process); the variables are put back all the same.
#[test]
fn a_session_that_cannot_be_stopped_still_has_the_variables_restored() {
    let fake = Fake::with(&[("WAYLAND_DISPLAY", "wayland-1")]);
    let imported = import(true, SessionKind::Own, &session(), fake.clone()).expect("imported");
    fake.0.borrow_mut().unreadable = true;

    let (restored, log) = capture(|| imported.restore());

    assert!(restored.is_ok(), "{restored:?}");
    assert_eq!(
        fake.env(),
        [("WAYLAND_DISPLAY".to_owned(), "wayland-1".to_owned())].into()
    );
    let warned = log.at_or_above(Level::WARN);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert_eq!(warned[0].field("unit"), Some(SESSION_UNIT));
}

/// Fix 4 (J-8303): a graphical session that cannot come up is a WARN that names it; the
/// import stays (the variables still reach what the managers start), and the exit has no
/// session to end, only the variables to put back.
#[test]
fn a_session_that_cannot_come_up_keeps_the_import_and_warns() {
    let fake = Fake::with(&[("WAYLAND_DISPLAY", "wayland-1")]);
    fake.0.borrow_mut().failing_session = true;

    let (imported, log) = capture(|| import(true, SessionKind::Own, &session(), fake.clone()));

    let imported = imported.expect("the import stays");
    assert_eq!(fake.calls().last(), Some(&Call::StartSession));
    assert_eq!(
        fake.env().get("WAYLAND_DISPLAY").map(String::as_str),
        Some("kokewm-0")
    );
    let warned = log.at_or_above(Level::WARN);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(
        warned[0].message.contains("graphical-session.target"),
        "{:?}",
        warned[0]
    );
    let at_exit = fake.calls().len();
    imported.restore().expect("restored");
    assert!(
        matches!(fake.calls()[at_exit..], [Call::Apply(_)]),
        "{:?}",
        fake.calls()
    );
}
