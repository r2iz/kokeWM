// SPDX-License-Identifier: GPL-3.0-or-later
//! The desktop's side of `scripts/tty-run.sh`: which VT is the desktop's (logind's one live
//! Wayland session of the user; M2's pre-merge s6-vt-auto switched ten times to the VT of a
//! closing session, which a text login held), the pre-check that nothing else holds that
//! VT, and `desktop.log`, the journal's desktop lines with each message's repeats capped.
//! `loginctl` and `journalctl` are stand-ins first in `PATH`.

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use super::{
    SCRIPT, ScriptRepo, command, commands, holds, kokewm_args, output, prechecks, sourced, stdout,
    workspace,
};
use crate::artifacts::Artifacts;

/// logind's sessions at M2's pre-merge s6-vt-auto (2026-10-08), one per line: `ID UID CLASS
/// TYPE STATE VTNR` (`me` is the test's uid). The boot's gdm-autologin Wayfire, closing on
/// VT 2 since the evening before; the systemd user manager; this VT's login; the text login
/// that took VT 2; the live Wayfire, on VT 4; another user's greeter.
const PRE_MERGE: &str = "\
1 me user wayland closing 2
2 me manager unspecified active 0
3 me user tty online 3
13 me user tty online 2
14 me user wayland online 4
c1 60578 greeter wayland online 1
";

/// logind's sessions on 2026-10-07, when the round trips reached Wayfire on VT 2.
const ON_10_07: &str = "\
1 me user wayland online 2
2 me manager unspecified active 0
3 me user tty online 3
";

/// Two live Wayland sessions of the user on VT 4 (a session change whose old session logind
/// still has online, say): which of them VT 4 shows is not known.
const TWO_ON_VT_4: &str = "\
14 me user wayland online 4
15 me user wayland active 4
";

/// Two live Wayland sessions of the user, one without a VT: there is no one desktop either.
const ONE_WITHOUT_VT: &str = "\
14 me user wayland online 4
15 me user wayland active 0
";

fn write_executable(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A directory, for `PATH`, with a `loginctl` that answers as logind would from `table` (as
/// [`PRE_MERGE`]): `list-sessions --no-legend` (SESSION UID USER SEAT LEADER CLASS TTY IDLE
/// SINCE) and `show-session ID [--value] -p NAME...` (only the properties asked for, as
/// NAME=value, or the values alone). Anything else fails, as does an unknown session. It notes each call in `<name>/calls`.
fn fake_loginctl(artifacts: &Artifacts, name: &str, table: &str) -> PathBuf {
    let dir = artifacts.path(name);
    let sessions = dir.join("sessions");
    fs::create_dir_all(&dir).unwrap();
    fs::write(&sessions, table).unwrap();
    write_executable(
        &dir.join("bin/loginctl"),
        &format!(
            r#"#!/bin/sh
echo "loginctl $*" >>'{calls}'
table='{sessions}'
me=$(id -u)
if [ "$*" = "list-sessions --no-legend" ]; then
  exec awk -v me="$me" '{{ print "   " $1, ($2 == "me" ? me : $2), "u seat0 1", $3, "tty" $6, "no -" }}' "$table"
fi
[ "$1" = show-session ] && [ $# -ge 2 ] || exit 2
id=$2
shift 2
props= value=
while [ $# -gt 0 ]; do
  case $1 in
    --value) value=1; shift ;;
    -p) [ $# -ge 2 ] || exit 2; props="$props $2"; shift 2 ;;
    *) exit 2 ;;
  esac
done
exec awk -v id="$id" -v props="$props" -v value="$value" '
  $1 == id {{
    found = 1
    v["Class"] = $3; v["Type"] = $4; v["State"] = $5; v["VTNr"] = $6
    n = split(props, p, " ")
    for (i = 1; i <= n; i++) if (p[i] in v) print (value ? "" : p[i] "=") v[p[i]]
  }}
  END {{ exit !found }}' "$table"
"#,
            calls = dir.join("calls").display(),
            sessions = sessions.display(),
        ),
    );
    dir.join("bin")
}

/// The calls the stand-in `loginctl` of `name` noted.
fn loginctl_calls(artifacts: &Artifacts, name: &str) -> String {
    fs::read_to_string(artifacts.path(name).join("calls")).unwrap_or_default()
}

/// The test's uid, as the stand-in `loginctl` gives it to the test's sessions.
fn my_uid(artifacts: &Artifacts) -> u32 {
    fs::metadata(artifacts.dir()).unwrap().uid()
}

/// Without TTY_RUN_DESKTOP_VT, the desktop's VT is that of the user's one live (online or
/// active) Wayland session of class user: not the VT a closing session still names (the
/// pre-merge's VT 2, which a text login held), not another user's greeter, and none when
/// the user has two live Wayland sessions (on two VTs or on one) or none. TTY_RUN_DESKTOP_VT
/// is taken as it is, without asking logind.
#[test]
fn the_desktops_vt_is_that_of_the_users_live_wayland_session() {
    let artifacts = Artifacts::new("tty_run_desktop_vt");
    let script = workspace().join(SCRIPT);
    let find = |name: &str, table: &str, desktop_vt: &str| {
        let bin = fake_loginctl(&artifacts, name, table);
        sourced(
            &script,
            "PATH=$1:$PATH\nTTY_RUN_DESKTOP_VT=$2\nfind_desktop_vt\necho \"status $?\"",
            &[bin.to_str().unwrap(), desktop_vt],
        )
    };
    assert_eq!(find("pre-merge", PRE_MERGE, ""), "4\nstatus 0\n");
    assert_eq!(find("10-07", ON_10_07, ""), "2\nstatus 0\n");
    let two = "14 me user wayland online 4\n15 me user wayland active 5\n";
    assert_eq!(find("two", two, ""), "status 1\n");
    assert_eq!(find("two-on-one-vt", TWO_ON_VT_4, ""), "status 1\n");
    assert_eq!(find("one-without-vt", ONE_WITHOUT_VT, ""), "status 1\n");
    let none = "1 me user wayland closing 2\n3 me user tty online 3\n";
    assert_eq!(find("none", none, ""), "status 1\n");
    assert!(
        loginctl_calls(&artifacts, "pre-merge").starts_with("loginctl list-sessions --no-legend\n"),
        "{}",
        loginctl_calls(&artifacts, "pre-merge")
    );

    assert_eq!(find("given", PRE_MERGE, "2"), "2\nstatus 0\n");
    assert_eq!(find("given-junk", PRE_MERGE, "tty2"), "status 1\n");
    for name in ["given", "given-junk"] {
        assert_eq!(loginctl_calls(&artifacts, name), "", "{name} asked logind");
    }
}

/// The pre-checks refuse a desktop VT that another live session holds (a second live Wayland
/// session of the user's among them) or where no live Wayland session of the user is (the
/// pre-merge's VT 2, given by TTY_RUN_DESKTOP_VT=2: the text login of session 13 held it).
/// A real run asks logind even with TTY_RUN_DESKTOP_VT; a dry run given it asks logind
/// nothing and says what the real run checks.
#[test]
fn the_pre_checks_refuse_a_desktop_vt_that_another_live_session_holds() {
    let artifacts = Artifacts::new("tty_run_desktop_vt_holders");
    let script = workspace().join(SCRIPT);
    let uid = my_uid(&artifacts);
    let checked_in = |table: &str, name: &str, desktop_vt: &str, dry_run: &str| {
        let bin = fake_loginctl(&artifacts, name, table);
        sourced(
            &script,
            r#"PATH=$1:$PATH
TTY_RUN_DESKTOP_VT=$2
tree_id=t dry_run=$3
desktop_vt=$(find_desktop_vt) || desktop_vt=
precheck roundtrip | grep -F "the desktop's VT""#,
            &[bin.to_str().unwrap(), desktop_vt, dry_run],
        )
    };
    let checked = |name: &str, desktop_vt: &str, dry_run: &str| {
        checked_in(PRE_MERGE, name, desktop_vt, dry_run)
    };

    let given = checked("given-2", "2", "false");
    assert_eq!(
        given,
        format!(
            "  ok    the desktop's VT is known (VT 2, from TTY_RUN_DESKTOP_VT)\n\
             \x20 FAIL  the desktop's VT 2 holds your live Wayland session and no other live \
             session (yours: none; your other Wayland sessions: 14; also there: session 13 (uid {uid}, \
             tty, online))\n"
        ),
        "{given}"
    );
    let found = checked("found", "", "false");
    assert_eq!(
        found,
        "  ok    the desktop's VT is known (VT 4, from loginctl: the VT of your one live \
         Wayland session)\n\
         \x20 ok    the desktop's VT 4 holds your live Wayland session and no other live \
         session (yours: 14)\n",
        "{found}"
    );
    let empty = checked("given-5", "5", "false");
    assert!(
        empty.contains(
            "  FAIL  the desktop's VT 5 holds your live Wayland session and no other live \
             session (yours: none; your other Wayland sessions: 14)\n"
        ),
        "{empty}"
    );
    let two = checked_in(TWO_ON_VT_4, "given-4-two", "4", "false");
    assert_eq!(
        two,
        "  ok    the desktop's VT is known (VT 4, from TTY_RUN_DESKTOP_VT)\n\
         \x20 FAIL  the desktop's VT 4 holds your live Wayland session and no other live \
         session (yours: 14 15)\n",
        "{two}"
    );

    let elsewhere = checked_in(ONE_WITHOUT_VT, "given-4-elsewhere", "4", "false");
    assert_eq!(
        elsewhere,
        "  ok    the desktop's VT is known (VT 4, from TTY_RUN_DESKTOP_VT)\n\
         \x20 FAIL  the desktop's VT 4 holds your live Wayland session and no other live \
         session (yours: 14; your other Wayland sessions: 15)\n",
        "{elsewhere}"
    );

    let dry = checked("dry-given-2", "2", "true");
    assert!(
        dry.contains(
            "  (run) the desktop's VT 2 holds your live Wayland session and no other live \
             session (a dry run given TTY_RUN_DESKTOP_VT asks logind nothing)\n"
        ),
        "{dry}"
    );
    assert_eq!(loginctl_calls(&artifacts, "dry-given-2"), "");
}

/// The dry run of a round trip without TTY_RUN_DESKTOP_VT asks logind (only what it lists
/// and each session's properties) and gives kokewm the live desktop's VT, as the run's text
/// and the user's way back do.
#[test]
fn a_round_trip_goes_to_the_live_desktops_vt() {
    let artifacts = Artifacts::new("tty_run_round_trip_to_the_live_desktop");
    let repo = ScriptRepo::new(&artifacts);
    let bin = fake_loginctl(&artifacts, "pre-merge", PRE_MERGE);
    let path = std::env::join_paths(
        std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let out = output(
        command(repo.script())
            .env_remove("TTY_RUN_DESKTOP_VT")
            .env("PATH", path)
            .args(["--dry-run", "roundtrip"]),
    );
    let text = stdout(&out);
    artifacts.write("roundtrip.txt", &text);
    let checks = prechecks(&text);
    for check in [
        "  ok    the desktop's VT is known (VT 4, from loginctl: the VT of your one live Wayland \
         session)",
        "  ok    the desktop's VT 4 holds your live Wayland session and no other live session \
         (yours: 14)",
    ] {
        assert!(checks.contains(&check), "{check} in {checks:#?}");
    }
    assert!(
        text.contains("\n== roundtrip: vkcube; after 20 s kokewm switches to the desktop (VT 4),"),
        "{text}"
    );
    let runs = commands(&text);
    assert_eq!(runs.len(), 1, "{text}");
    let args = kokewm_args(&runs[0].1).expect("the subject");
    assert!(holds(args, &["--tty-vt-roundtrip", "4:20s"]), "{args:?}");
    for call in loginctl_calls(&artifacts, "pre-merge").lines() {
        assert!(
            call == "loginctl list-sessions --no-legend"
                || call.starts_with("loginctl show-session ") && call.contains(" -p "),
            "{call}"
        );
    }

    let script = workspace().join(SCRIPT);
    let said = sourced(
        &script,
        r#"TTY_RUN_DESKTOP_VT=4
build_id() { echo tree; }
precheck() { :; }
desktop_routing_gate() { :; }
run_one() { started=true rc=0 passed=true interrupted=false ended_by_signal=false; }
main roundtrip"#,
        &[],
    );
    assert!(
        said.contains("\ndone. Ctrl+Alt+F4 returns to the desktop;"),
        "{said}"
    );
}

/// What the stand-in `journalctl` gives `desktop_log`: logind's lines, Wayfire's seat, DRM
/// and output lines of a resume whose commits fail (as at the pre-merge), its swapchain test
/// failing 30 times (and HDMI-A-2's twice), and a message of the user's own that must not be
/// kept, of two lines, which name logind and output and seat code (its source is Wayfire's
/// view code, and its second line has no source of its own).
fn journal() -> String {
    let wayfire = "host /usr/lib/gdm-wayland-session[1831078]:";
    let mut lines = vec![
        format!(
            "[335206.116606] {wayfire} II 2026-10-08 17:15:07.247 - [libseat] \
             [libseat/backend/logind.c:355] Enabling seat"
        ),
        format!(
            "[335206.148574] {wayfire} II 2026-10-08 17:15:07.279 - \
             [backend/drm/backend.c:112] DRM FD resumed"
        ),
        format!(
            "[335206.911745] {wayfire} EE 2026-10-08 17:15:08.042 - \
             [wayfire/src/core/output-layout.cpp:941] Failed to change adaptive sync on output: \
             DP-2"
        ),
        format!(
            "[335206.911745] {wayfire} EE 2026-10-08 17:15:08.042 - [backend/drm/atomic.c:82] \
             connector DP-2: Atomic commit failed: Invalid argument"
        ),
        format!(
            "[335206.911800] {wayfire} II 2026-10-08 17:15:08.043 - [wayfire/src/view/view.cpp:1] \
             a private window title: notes about systemd-logind, types/output and libseat"
        ),
        // journalctl indents the next lines of a message of several.
        "                II 2026-10-08 17:15:08.043 - [backend/drm/drm.c:1] the private \
         notes' second line"
            .to_owned(),
    ];
    for i in 0..30 {
        lines.push(format!(
            "[335207.{:06}] {wayfire} EE 2026-10-08 17:15:08.{:03} - \
             [types/output/swapchain.c:109] Swapchain for output 'DP-2' failed test",
            100 + i,
            900 + i
        ));
        lines.push(format!(
            "[335207.{:06}] {wayfire} EE 2026-10-08 17:15:08.{:03} - \
             [wayfire/src/output/render-manager.cpp:204] Failed to configure primary output \
             swapchain for output DP-2",
            200 + i,
            900 + i
        ));
        if i < 2 {
            lines.push(format!(
                "[335207.{:06}] {wayfire} EE 2026-10-08 17:15:08.{:03} - \
                 [types/output/swapchain.c:109] Swapchain for output 'HDMI-A-2' failed test",
                300 + i,
                900 + i
            ));
        }
    }
    lines.push(
        "[335272.979188] host systemd-logind[1044]: New session '15' of user 'gdm-greeter' \
         with class 'greeter' and type 'wayland'."
            .to_owned(),
    );
    lines.join("\n") + "\n"
}

/// `desktop.log` keeps logind's lines and Wayfire's seat, DRM and output lines (its
/// swapchain and adaptive sync failures among them), by the journal's identifier and the
/// source file Wayfire names, never by what a message says: none of the user's own, even
/// one that names that code. Each message (its times aside) keeps its first 20 lines, and
/// the end gives the count and the last line of each message that had more. It reads the
/// journal from the run's start.
#[test]
fn the_desktop_log_keeps_the_output_lines_and_caps_each_message() {
    let artifacts = Artifacts::new("tty_run_desktop_log");
    let script = workspace().join(SCRIPT);
    let journal = journal();
    artifacts.write("journal.txt", &journal);
    let calls = artifacts.path("calls");
    let bin = artifacts.path("bin");
    write_executable(
        &bin.join("journalctl"),
        &format!(
            "#!/bin/sh\necho \"journalctl $*\" >>'{}'\ncat '{}'\n",
            calls.display(),
            artifacts.path("journal.txt").display()
        ),
    );
    let log = sourced(
        &script,
        "PATH=$1:$PATH\ndesktop_log 1791443670",
        &[bin.to_str().unwrap()],
    );
    artifacts.write("desktop.log", &log);
    assert_eq!(
        fs::read_to_string(&calls).unwrap(),
        "journalctl --since @1791443670 --no-pager -o short-monotonic _COMM=systemd-logind + \
         _COMM=wayfire\n"
    );

    let lines: Vec<&str> = log.lines().collect();
    let journal_lines: Vec<&str> = journal.lines().collect();
    let kept = |text: &str| lines.iter().filter(|l| l.contains(text)).count();
    assert_eq!(kept("private"), 0, "{log}");
    for once in [
        "Enabling seat",
        "DRM FD resumed",
        "Failed to change adaptive sync on output: DP-2",
        "Atomic commit failed",
        "New session '15'",
    ] {
        assert_eq!(kept(once), 1, "{once} in {log}");
    }
    assert_eq!(
        kept("Swapchain for output 'HDMI-A-2' failed test"),
        2,
        "{log}"
    );
    let dp2 = "Swapchain for output 'DP-2' failed test";
    let configure = "Failed to configure primary output swapchain for output DP-2";
    let body: Vec<&str> = lines
        .iter()
        .copied()
        .take_while(|l| !l.starts_with("-- "))
        .collect();
    let expected: Vec<&str> = {
        let (mut dp2_seen, mut configure_seen) = (0, 0);
        journal_lines
            .iter()
            .copied()
            .filter(|l| !l.contains("private"))
            .filter(|l| {
                if l.contains(dp2) {
                    dp2_seen += 1;
                    dp2_seen <= 20
                } else if l.contains(configure) {
                    configure_seen += 1;
                    configure_seen <= 20
                } else {
                    true
                }
            })
            .collect()
    };
    assert_eq!(
        body, expected,
        "the first 20 of each message, in order: {log}"
    );
    let last = |text: &str| *journal_lines.iter().rfind(|l| l.contains(text)).unwrap();
    let capped = |text: &str| {
        format!(
            "-- capped: 30 lines of this message, the first 20 above; the last: {}",
            last(text)
        )
    };
    assert_eq!(
        lines[body.len()..],
        [capped(dp2).as_str(), capped(configure).as_str()],
        "{log}"
    );
}

/// What the stand-in `journalctl` of the routing gate gives: Wayfire's lines of a pause (its
/// libseat's "Disabling seat", then the CRTC each connector kept, as wlroots 0.19 and later
/// log it when the commit that would turn the CRTC off is refused), `kept` connector by
/// connector, after an earlier pause that kept others.
fn wayfire_pauses(kept: &[(&str, u32)]) -> String {
    let wayfire = "host /usr/lib/gdm-wayland-session[1831078]:";
    let pause = |at: &str, kept: &[(&str, u32)]| {
        let mut lines = vec![format!(
            "[335180.000000] {wayfire} II 2026-10-08 {at} - [libseat] \
             [libseat/backend/logind.c:366] Disabling seat"
        )];
        lines.extend(kept.iter().map(|(connector, crtc)| {
            format!(
                "[335180.000100] {wayfire} EE 2026-10-08 {at} - [backend/drm/drm.c:1384] \
                 connector {connector}: Failed to disable CRTC {crtc}"
            )
        }));
        lines
    };
    let mut lines = pause("02:59:00.000", &[("DP-2", 1), ("HDMI-A-2", 2), ("DP-4", 3)]);
    lines.push(format!(
        "[335190.000000] {wayfire} II 2026-10-08 03:00:00.000 - [libseat] \
         [libseat/backend/logind.c:355] Enabling seat"
    ));
    lines.extend(pause("17:13:59.000", kept));
    lines.join("\n") + "\n"
}

/// kokewm's start-up lines of the connectors, with the CRTC each was on (`None` for the
/// disconnected ones), as at the pre-merge's s5a-check (2026-10-08 17:14:27).
fn kokewm_connectors(on: &[(&str, u32, Option<u32>)]) -> String {
    let mut lines = vec![
        "2026-10-08T08:14:27.863928Z  INFO kokewm: kokewm starting build=96b6baf853a9".to_owned(),
    ];
    for (name, id, crtc) in on {
        let (connected, crtc) = match crtc {
            Some(crtc) => (true, format!("Some({crtc})")),
            None => (false, "None".to_owned()),
        };
        lines.push(format!(
            "2026-10-08T08:14:27.885622Z  INFO kokewm_core::app::tty: connector name={name} \
             id={id} connected={connected} current_crtc={crtc} modes=[\"1920x1080@60000\"]"
        ));
    }
    lines.join("\n") + "\n"
}

/// The kernel's routing at the pre-merge, as kokewm read it at its start: fbcon's.
const KERNELS: [(&str, u32, Option<u32>); 4] = [
    ("DP-1", 508, None),
    ("DP-2", 521, Some(151)),
    ("HDMI-A-2", 544, Some(269)),
    ("DP-4", 548, Some(387)),
];

/// A stand-in `journalctl` in `<name>/bin` that prints `journal` and notes its arguments in
/// `<name>/calls`.
fn fake_journalctl(artifacts: &Artifacts, name: &str, journal: &str) -> PathBuf {
    let dir = artifacts.path(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("journal.txt"), journal).unwrap();
    write_executable(
        &dir.join("bin/journalctl"),
        &format!(
            "#!/bin/sh\necho \"journalctl $*\" >>'{}'\ncat '{}'\n",
            dir.join("calls").display(),
            dir.join("journal.txt").display()
        ),
    );
    dir.join("bin")
}

/// Gate B (M2's pre-merge session; m3-plan Z12): before a run that goes to the desktop and
/// back, the CRTCs the desktop kept over its last pause (Wayfire's wlroots 0.19 and later
/// keep them, and resume on them) must be the kernel's, as the newest kokewm log read them
/// at its start. At the pre-merge, Wayfire kept DP-2 on 269, HDMI-A-2 on 387 and DP-4 on
/// 151 while fbcon had put them on 151, 269 and 387: every commit of Wayfire's failed after
/// the switch back. On 10-07 it kept 151, 269 and 387, and came back.
#[test]
fn the_routing_gate_refuses_a_desktop_that_kept_other_crtcs_than_the_kernels() {
    let artifacts = Artifacts::new("tty_run_routing_gate");
    let script = workspace().join(SCRIPT);
    artifacts.write("kokewm.log", kokewm_connectors(&KERNELS));
    let log = artifacts.path("kokewm.log");
    let gate = |name: &str, journal: &str, log: &Path| {
        let bin = fake_journalctl(&artifacts, name, journal);
        let said = sourced(
            &script,
            "PATH=$1:$PATH\ndesktop_routing_gate \"$2\"\necho \"status $?\"",
            &[bin.to_str().unwrap(), log.to_str().unwrap()],
        );
        artifacts.write(&format!("{name}.txt"), &said);
        said
    };

    let pre_merge = gate(
        "pre-merge",
        &wayfire_pauses(&[("DP-2", 269), ("HDMI-A-2", 387), ("DP-4", 151)]),
        &log,
    );
    let fail = pre_merge
        .lines()
        .find(|l| l.starts_with("  FAIL  "))
        .unwrap_or_else(|| panic!("no FAIL: {pre_merge}"));
    for named in [
        "DP-2 on CRTC 269 where the kernel has 151",
        "HDMI-A-2 on CRTC 387 where the kernel has 269",
        "DP-4 on CRTC 151 where the kernel has 387",
        "log out of the desktop and log in again (or restart)",
    ] {
        assert!(fail.contains(named), "{named}: {fail}");
    }
    assert!(pre_merge.ends_with("status 1\n"), "{pre_merge}");
    let calls = fs::read_to_string(artifacts.path("pre-merge/calls")).unwrap();
    assert!(
        calls.starts_with("journalctl ")
            && calls.contains("_COMM=wayfire")
            && calls.contains(" -b "),
        "{calls}"
    );

    let on_10_07 = gate(
        "10-07",
        &wayfire_pauses(&[("DP-2", 151), ("HDMI-A-2", 269), ("DP-4", 387)]),
        &log,
    );
    assert!(
        on_10_07.starts_with(
            "  ok    the desktop kept the kernel's CRTCs over its last pause (DP-2 151, \
             HDMI-A-2 269, DP-4 387)\n"
        ),
        "{on_10_07}"
    );
    assert!(on_10_07.ends_with("status 0\n"), "{on_10_07}");

    // One connector's record is enough to fail.
    let one = gate(
        "one",
        &wayfire_pauses(&[("DP-2", 151), ("HDMI-A-2", 269), ("DP-4", 151)]),
        &log,
    );
    assert!(
        one.contains("DP-4 on CRTC 151 where the kernel has 387") && !one.contains("DP-2 on"),
        "{one}"
    );
    assert!(one.ends_with("status 1\n"), "{one}");
}

/// The gate fails when it cannot tell: no kokewm run has read the kernel's routing yet (a
/// check run comes first), the log has no connector lines, or the journal cannot be read. A
/// desktop that kept no CRTC over its last pause (no Wayfire, or a pause that turned them
/// off) passes.
#[test]
fn the_routing_gate_fails_when_it_cannot_tell() {
    let artifacts = Artifacts::new("tty_run_routing_gate_unknown");
    let script = workspace().join(SCRIPT);
    artifacts.write("kokewm.log", kokewm_connectors(&KERNELS));
    artifacts.write(
        "empty.log",
        "2026-10-08T08:14:27Z  INFO kokewm: kokewm starting\n",
    );
    let gate = |name: &str, journal: Option<&str>, log: &str| {
        let bin = match journal {
            Some(journal) => fake_journalctl(&artifacts, name, journal),
            None => {
                let bin = artifacts.path(name).join("bin");
                write_executable(
                    &bin.join("journalctl"),
                    "#!/bin/sh\necho 'Failed to open the journal' >&2\nexit 1\n",
                );
                bin
            }
        };
        sourced(
            &script,
            "PATH=$1:$PATH\ndesktop_routing_gate \"$2\"\necho \"status $?\"",
            &[bin.to_str().unwrap(), log],
        )
    };
    let pre_merge = wayfire_pauses(&[("DP-2", 269), ("HDMI-A-2", 387), ("DP-4", 151)]);
    let log = artifacts.path("kokewm.log");
    let log = log.to_str().unwrap();

    let no_run = gate("no-run", Some(&pre_merge), "");
    assert!(
        no_run.starts_with("  FAIL  ") && no_run.contains("s5a-check"),
        "{no_run}"
    );
    assert!(no_run.ends_with("status 1\n"), "{no_run}");
    let empty = artifacts.path("empty.log");
    let no_lines = gate("no-lines", Some(&pre_merge), empty.to_str().unwrap());
    assert!(no_lines.ends_with("status 1\n"), "{no_lines}");
    let unread = gate("unread", None, log);
    assert!(
        unread.starts_with("  FAIL  ") && unread.contains("journal"),
        "{unread}"
    );
    assert!(unread.ends_with("status 1\n"), "{unread}");

    let nothing_kept = gate("nothing-kept", Some(""), log);
    assert!(
        nothing_kept.starts_with("  ok    the desktop kept no CRTC over its last pause"),
        "{nothing_kept}"
    );
    assert!(nothing_kept.ends_with("status 0\n"), "{nothing_kept}");
}

/// The runs that go to the desktop and back wait for the gate, against the newest kokewm
/// log of the invocation (s5a-check's): at the pre-merge's routing the invocation stops
/// before s6-vt-auto, saying why; on 10-07's it runs it. A run that stays away from the
/// desktop is not gated.
#[test]
fn a_round_trip_waits_for_the_routing_gate() {
    let artifacts = Artifacts::new("tty_run_routing_gate_runs");
    let script = workspace().join(SCRIPT);
    artifacts.write("kokewm.log", kokewm_connectors(&KERNELS));
    let log = artifacts.path("kokewm.log");
    let invoke = |name: &str, kept: &[(&str, u32)], runs: &str| {
        let bin = fake_journalctl(&artifacts, name, &wayfire_pauses(kept));
        let said = sourced(
            &script,
            r#"PATH=$1:$PATH
log=$2
shift 2
run_one() {
  echo "ran $1"
  started=true rc=0 passed=true interrupted=false ended_by_signal=false
  [[ $1 != s5a-check ]] || routing_log=$log
}
after_the_last_run() { :; }
sleep() { :; }
run_all "$@"
echo "status $?""#,
            &[bin.to_str().unwrap(), log.to_str().unwrap()]
                .into_iter()
                .chain(runs.split(' '))
                .collect::<Vec<_>>(),
        );
        artifacts.write(&format!("{name}.txt"), &said);
        said
    };

    let stopped = invoke(
        "pre-merge",
        &[("DP-2", 269), ("HDMI-A-2", 387), ("DP-4", 151)],
        "s5a-check s6-vt-auto",
    );
    assert!(stopped.contains("ran s5a-check\n"), "{stopped}");
    assert!(!stopped.contains("ran s6-vt-auto"), "{stopped}");
    assert!(
        stopped.contains("stopped before s6-vt-auto") && stopped.contains("DP-2 on CRTC 269"),
        "{stopped}"
    );
    assert!(stopped.ends_with("status 1\n"), "{stopped}");

    let went = invoke(
        "10-07",
        &[("DP-2", 151), ("HDMI-A-2", 269), ("DP-4", 387)],
        "s5a-check s6-vt-auto",
    );
    assert!(went.contains("ran s6-vt-auto\n"), "{went}");
    assert!(
        went.contains("  ok    the desktop kept the kernel's CRTCs over its last pause"),
        "the gate's line before the run: {went}"
    );
    assert!(went.ends_with("status 0\n"), "{went}");

    let away = invoke(
        "away",
        &[("DP-2", 269), ("HDMI-A-2", 387), ("DP-4", 151)],
        "s5a-check s6-scale",
    );
    assert!(away.contains("ran s6-scale\n"), "{away}");
    assert!(
        !fs::read_to_string(artifacts.path("away/calls"))
            .unwrap_or_default()
            .contains("journalctl"),
        "a run away from the desktop asks the journal nothing"
    );
}
