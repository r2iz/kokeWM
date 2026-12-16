// SPDX-License-Identifier: GPL-3.0-or-later
//! Japanese input through the real fcitx5-skk (M2 I7; m2-plan 2.1 (1), 6.4 `nested_ime_skk`,
//! 3.40). The nested kokewm starts fcitx5 as its input method (`[ime] command`, with the
//! input method's and the virtual keyboard's privileges, I5) inside the harness's sandbox:
//! HOME, the XDG base directories and the session bus are the sandbox's, and fcitx5-skk
//! reads copies of the default libskk rule and of SKK-JISYO.L there (its learning goes there
//! too), never the user's configuration or dictionaries. kokewm reads the keys with the jp
//! layout, as the user's session does; fcitx5's profile is keyboard-jp and SKK, SKK active
//! from the start, and Enter commits the conversion and passes on (`EggLikeNewLine=False`).
//! M2 I8 holds keys while fcitx5's grab starts and ends, and while fcitx5 restarts.
//!
//! The tests wait on kokewm's log marks (the input method's start, its grabs) and on what a
//! client received, with deadlines. fcitx5's output, with its protocol traffic where a test
//! checks the fake input method's assumptions (`im_wire`), goes to an artifact of its own,
//! never to kokewm's log.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use koke_ipc::{LineCodec, Request, Response, reply};
use kokewm_core::testkit::client::{
    ClientPopup, ClientSurface, ClientTextInput, ClientToplevel, PopupParent, PopupSpec, SeatEvent,
    ShmContents, TextInputEvent, TextInputRequest,
};
use kokewm_core::testkit::input_codes::{
    KEY_DOWN, KEY_ENTER, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
};
use kokewm_core::testkit::sandbox::SandboxDir;

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, poll};
use crate::im_wire;
use crate::input_client::{INPUT_TIMEOUT, InputClient};
use crate::kokewm::Launch;
use crate::nested_input::wait_for_host_events;
use crate::nested_session::{Host, NestedSession};
use crate::sway::HostRenderer;
use crate::sway::STILL_ANIMATIONS;
use crate::wire_log;

/// The programs the tests run, and their packages.
const PROGRAMS: [(&str, &str); 3] = [
    ("fcitx5", "fcitx5"),
    ("foot", "foot"),
    ("busctl", "systemd"),
];
/// The default libskk rule and the large SKK dictionary, which the sandbox gets copies of.
const SKK_RULE: &str = "/usr/share/libskk/rules/default";
const SKK_DICTIONARY: &str = "/usr/share/skk/SKK-JISYO.L";
/// fcitx5-skk's addon, the rule and the dictionary, and their packages.
const SKK_FILES: [(&str, &str); 3] = [
    ("/usr/lib/fcitx5/skk.so", "fcitx5-skk"),
    (SKK_RULE, "libskk"),
    (SKK_DICTIONARY, "skk-jisyo"),
];
/// The lines of fcitx5's output a failure shows.
const FCITX5_TAIL: usize = 40;
/// The lines of foot's protocol traffic a failure shows.
const FOOT_TAIL: usize = 40;
/// fcitx5's profile: keyboard-jp, then SKK, the input method when active.
const PROFILE: &str = "\
[Groups/0]
Name=Default
Default Layout=jp
DefaultIM=skk

[Groups/0/Items/0]
Name=keyboard-jp
Layout=

[Groups/0/Items/1]
Name=skk
Layout=

[GroupOrder]
0=Default
";
/// fcitx5's own configuration: every input context starts active (SKK), so that no test
/// depends on a toggle key.
const FCITX5_CONFIG: &str = "[Behavior]\nActiveByDefault=True\n";
/// fcitx5-skk's configuration: the default rule; Enter commits and passes on.
const SKK_CONFIG: &str = "Rule=default\nEggLikeNewLine=False\n";
/// What is typed: SKK converts the capital's reading at the space, and Enter commits it.
const TYPED: &str = "Nihongo ";
/// The reading SKK composes, and what it commits.
const READING: &str = "にほんご";
pub(crate) const COMMITTED: &str = "日本語";
/// The preedit SKK shows of the conversion, before Enter commits it.
const CONVERTING: &str = "▼日本語";
/// The key presses of one typing of [`TYPED`] and Enter: Shift, its letters, the space and
/// Enter.
const PRESSES_PER_TYPING: usize = 1 + 7 + 1 + 1;
/// What kokewm logs (at debug) when it activates the input method, and when the input
/// method grabs the keyboard (fcitx5 grabs it once at each activation).
const ACTIVATE_MARK: &str = "activating the input method";
const GRAB_MARK: &str = "the input method grabbed the keyboard";
/// kokewm's log filter when a test waits on its activations and grabs.
const IME_LOG: &str = "info,kokewm_core::app::ime=debug";
/// The census kinds that hold still while nothing but typing happens (not the frames in
/// flight), besides the input method's own (`app.ime.*`).
const STABLE_KINDS: [&str; 11] = [
    "clients",
    "surfaces",
    "toplevels",
    "app.popups",
    "app.layers",
    "app.drags",
    "gpu.image.shm",
    "gpu.image.imported_dmabuf",
    "vk_smithay.dmabuf_cache",
    "vk_smithay.surface_textures",
    "cursor.images",
];
/// The size of the test client's window.
const WINDOW: (i32, i32) = (400, 300);
/// How long fcitx5 may take to start and grab the keyboard (it loads SKK-JISYO.L), and to
/// come back after a restart.
const IME_TIMEOUT: Duration = Duration::from_secs(30);
/// How long foot may take to start and show its window.
pub(crate) const FOOT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the census may take to come back to its baseline.
const CENSUS_TIMEOUT: Duration = Duration::from_secs(10);
/// The rounds of the long run, each of [`TYPINGS_PER_ROUND`] typings and then a new
/// activation: 10 000 key presses in all.
const ROUNDS: usize = 10;
const TYPINGS_PER_ROUND: usize = 100;
const _: () = assert!(ROUNDS * TYPINGS_PER_ROUND * PRESSES_PER_TYPING == 10_000);
const POLL: Duration = Duration::from_millis(50);
/// How long the census must keep still to be the baseline: past two idle maintenances.
const STILL_FOR: Duration = Duration::from_millis(2500);
/// How often the test client looks for what a typing gave: a thousand typings wait on it.
const TYPING_POLL: Duration = Duration::from_millis(5);
/// evdev's R.
const KEY_R: u32 = 19;
/// How long a held key is watched for a key that must not come (a repeat of fcitx5's that
/// goes on): well past the repeat's delay (600 ms) and many of its intervals. An absence
/// can only be watched for a time.
const REPEAT_WATCH: Duration = Duration::from_millis(1500);
/// The presses of a held key that show fcitx5 repeats it: the first and two repeats.
const REPEATING: usize = 3;

/// A nested session whose kokewm starts fcitx5-skk: the session, and fcitx5's output.
pub(crate) struct Skk {
    pub(crate) s: NestedSession,
    fcitx5_log: PathBuf,
}

/// How a test starts its session.
#[derive(Default)]
pub(crate) struct SkkOptions<'a> {
    /// kokewm's other arguments (`--run` clients).
    pub(crate) args: &'a [&'a str],
    /// kokewm's log filter (default [`IME_LOG`]).
    pub(crate) log: Option<&'static str>,
    /// fcitx5 prints its protocol traffic (`WAYLAND_DEBUG=client`) to its output.
    pub(crate) wire: bool,
}

impl Skk {
    /// Starts sway with its input devices, prepares fcitx5-skk in its sandbox, and starts
    /// kokewm with fcitx5 as its input method; waits until the host's devices entered
    /// kokewm's window and fcitx5 was started.
    pub(crate) fn start(artifacts: Artifacts, options: SkkOptions<'_>) -> Self {
        assert_installed();
        let fcitx5_log = artifacts.path("fcitx5.log");
        let mut sway = NestedSession::start_host(&artifacts, host());
        sway.add_input_devices();
        let libskk = prepare_fcitx5(&sway.dir(SandboxDir::Config), &sway.dir(SandboxDir::Data));
        let config = artifacts.path("config");
        fs::create_dir(&config).expect("kokewm's configuration directory");
        fs::write(
            config.join("config.toml"),
            kokewm_config(&libskk, &fcitx5_log, options.wire) + STILL_ANIMATIONS,
        )
        .expect("kokewm's configuration");
        let config = config.to_str().expect("a UTF-8 path").to_owned();
        let mut args = vec!["--config-dir", &config];
        args.extend_from_slice(options.args);
        let launch = Launch {
            log: Some(options.log.unwrap_or(IME_LOG)),
            ..Launch::default()
        };
        let s = NestedSession::start_in(sway, artifacts, &args, launch);
        wait_for_host_events(
            &s,
            &[("wl_keyboard", "enter", 1), ("wl_pointer", "enter", 1)],
        );
        let skk = Self { s, fcitx5_log };
        skk.wait_for_starts(1);
        skk
    }

    /// Waits until kokewm has started fcitx5 `n` times.
    pub(crate) fn wait_for_starts(&self, n: usize) {
        self.wait_for_log("fcitx5's starts", n, |l| {
            l.contains("started client") && l.contains("service=InputMethod")
        });
    }

    /// How many times kokewm has activated the input method so far.
    pub(crate) fn activations(&self) -> usize {
        self.s
            .kokewm
            .log()
            .lines()
            .filter(|l| l.contains(ACTIVATE_MARK))
            .count()
    }

    /// Waits until kokewm has activated the input method more than `before` times and the
    /// input method has grabbed the keyboard at every activation: the latest activation's
    /// grab takes the keys.
    pub(crate) fn wait_for_grab(&self, before: usize) {
        let mut counts = (0, 0);
        let done = poll(IME_TIMEOUT, POLL, || {
            let log = self.s.kokewm.log();
            let count = |mark: &str| log.lines().filter(|l| l.contains(mark)).count();
            counts = (count(ACTIVATE_MARK), count(GRAB_MARK));
            (counts.0 > before && counts.1 >= counts.0).then_some(())
        });
        assert!(
            done.is_some(),
            "(activations, grabs) are {counts:?}, not a grab for an activation after the \
             first {before}, within {IME_TIMEOUT:?}\n{}",
            self.fcitx5_tail()
        );
    }

    /// Waits until kokewm's log has `n` lines that `matches`.
    fn wait_for_log(&self, what: &str, n: usize, matches: impl Fn(&str) -> bool) {
        let mut seen = 0;
        let done = poll(IME_TIMEOUT, POLL, || {
            seen = self.s.kokewm.log().lines().filter(|l| matches(l)).count();
            (seen >= n).then_some(())
        });
        assert!(
            done.is_some(),
            "{what}: {seen} of {n} within {IME_TIMEOUT:?}\n{}",
            self.fcitx5_tail()
        );
    }

    /// fcitx5's output so far.
    fn fcitx5_output(&self) -> String {
        fs::read_to_string(&self.fcitx5_log).unwrap_or_default()
    }

    /// The last lines of fcitx5's output, and where the whole of it is.
    fn fcitx5_tail(&self) -> String {
        let output = self.fcitx5_output();
        let lines: Vec<&str> = output.lines().collect();
        format!(
            "--- fcitx5's output, last lines ({}):\n{}",
            self.fcitx5_log.display(),
            lines[lines.len().saturating_sub(FCITX5_TAIL)..].join("\n")
        )
    }

    /// Types [`TYPED`] and Enter on the host's keyboard.
    fn type_nihongo(&mut self) {
        let input = self.s.sway.input();
        input.type_text(TYPED).expect("the reading is typed");
        input.key_combo(&[KEY_ENTER]).expect("Enter");
    }

    /// Types [`TYPED`] on the host's keyboard, waits until foot (its protocol traffic in
    /// `foot_log`) caught up with the conversion of its `typing`th typing, and presses Enter.
    ///
    /// foot drops a text input's `done` whose serial is not the count of its own commits
    /// (text-input-v3 says to apply it anyway), and it commits a new cursor rectangle each
    /// time it draws a preedit. Typed in one go, SKK's commit of 日本語 at the Enter could come
    /// while such a commit of foot's is on its way to kokewm, and foot would drop the text and
    /// read an empty line, though kokewm sent the text before the Enter (the flake of M2
    /// wave 8). A person sees the conversion before pressing Enter.
    pub(crate) fn type_nihongo_into_foot(&mut self, foot_log: &Path, typing: usize) {
        let input = self.s.sway.input();
        input.type_text(TYPED).expect("the reading is typed");
        let mut log = String::new();
        let caught_up = poll(INPUT_TIMEOUT, TYPING_POLL, || {
            log = fs::read_to_string(foot_log).unwrap_or_default();
            im_wire::text_input_caught_up(&im_wire::messages(&log), CONVERTING, typing)
                .then_some(())
        });
        let tail: Vec<&str> = log.lines().rev().take(FOOT_TAIL).collect();
        assert!(
            caught_up.is_some(),
            "foot did not catch up with conversion {typing} within {INPUT_TIMEOUT:?}; the end \
             of its log, last first:\n{}\n{}",
            tail.join("\n"),
            self.fcitx5_tail()
        );
        input.key_combo(&[KEY_ENTER]).expect("Enter");
    }

    /// kokewm's census over its IPC socket, as `kokectl debug census` asks for it: the
    /// count of each kind with live resources.
    fn census(&self) -> BTreeMap<String, u64> {
        let response = self.ask(&Request::DebugCensus);
        let Response::Ok(payload) = response else {
            panic!("the census was refused: {response:?}");
        };
        reply::decode::<reply::Census>(payload)
            .expect("a census")
            .kinds
            .into_iter()
            .map(|kind| (kind.name, kind.count))
            .collect()
    }

    /// Restarts fcitx5 over kokewm's IPC socket, as `kokectl ime restart` does (O3: the
    /// Supervisor's restart of the input method).
    pub(crate) fn restart_over_ipc(&self) {
        let response = self.ask(&Request::ImeRestart);
        assert_eq!(response, Response::Ok(koke_ipc::Value::Null), "ime restart");
    }

    /// kokewm's answer to `request` over its IPC socket, as kokectl asks.
    fn ask(&self, request: &Request) -> Response {
        let path = koke_ipc::address::socket_path(
            Some(self.s.sway.runtime_dir().as_os_str()),
            self.s.kokewm.socket().as_ref(),
        )
        .expect("the IPC socket's path");
        let mut stream = UnixStream::connect(&path)
            .unwrap_or_else(|e| panic!("cannot connect to {}: {e}", path.display()));
        stream
            .set_read_timeout(Some(INPUT_TIMEOUT))
            .expect("a read timeout");
        let codec = LineCodec::default();
        let line = codec.encode(request).expect("the request");
        stream.write_all(&line).expect("the request is sent");
        let mut answer = LineCodec::default();
        let mut buffer = [0; 4096];
        loop {
            if let Some(response) = answer.next_value::<Response>().expect("a response") {
                break response;
            }
            let n = stream.read(&mut buffer).expect("the response");
            assert!(n > 0, "kokewm closed the IPC connection");
            answer.push(&buffer[..n]);
        }
    }
}

fn host() -> Host {
    Host::full_hd(HostRenderer::Gles2, 1.0)
}

/// Writes fcitx5's profile and configurations into the sandbox's `config` and `data`
/// directories, with copies of the default libskk rule and of SKK-JISYO.L; returns the
/// directory that holds the rule (`LIBSKK_DATA_PATH`).
fn prepare_fcitx5(config: &Path, data: &Path) -> PathBuf {
    let fcitx5 = config.join("fcitx5");
    fs::create_dir_all(fcitx5.join("conf")).expect("fcitx5's configuration directory");
    fs::write(fcitx5.join("profile"), PROFILE).expect("fcitx5's profile");
    fs::write(fcitx5.join("config"), FCITX5_CONFIG).expect("fcitx5's configuration");
    fs::write(fcitx5.join("conf/skk.conf"), SKK_CONFIG).expect("fcitx5-skk's configuration");
    let skk = data.join("fcitx5/skk");
    fs::create_dir_all(&skk).expect("fcitx5-skk's data directory");
    let dictionary = data.join("skk/SKK-JISYO.L");
    fs::create_dir_all(data.join("skk")).expect("the dictionary's directory");
    fs::copy(SKK_DICTIONARY, &dictionary).expect("a copy of SKK-JISYO.L");
    fs::write(
        skk.join("dictionary_list"),
        format!(
            "type=file,file={},mode=readwrite\ntype=file,file={},mode=readonly\n",
            skk.join("user.dict").display(),
            dictionary.display()
        ),
    )
    .expect("fcitx5-skk's dictionary list");
    let libskk = data.join("libskk");
    copy_dir(Path::new(SKK_RULE), &libskk.join("rules/default"));
    libskk
}

/// Copies the directory `from` (files and directories only) to `to`.
fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap_or_else(|e| panic!("cannot create {}: {e}", to.display()));
    for entry in fs::read_dir(from).expect("the directory is read").flatten() {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            fs::copy(&path, &target)
                .unwrap_or_else(|e| panic!("cannot copy {}: {e}", path.display()));
        }
    }
}

/// kokewm's configuration: the jp layout, no X display, and fcitx5 as the input method,
/// told where libskk's rule is and printing (with its protocol traffic if `wire`) to
/// `log`, which each instance appends to.
fn kokewm_config(libskk: &Path, log: &Path, wire: bool) -> String {
    let debug = if wire {
        "export WAYLAND_DEBUG=client; "
    } else {
        ""
    };
    let script =
        format!("{debug}export LIBSKK_DATA_PATH=\\\"$1\\\"; exec fcitx5 >>\\\"$2\\\" 2>&1");
    format!(
        "[input.keyboard]\nlayout = \"jp\"\n\n[xwayland]\nenabled = false\n\n\
         [ime]\ncommand = [\"sh\", \"-c\", \"{script}\", \"fcitx5\", \"{}\", \"{}\"]\n",
        libskk.display(),
        log.display()
    )
}

fn assert_installed() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let on_path =
        |program: &str| std::env::split_paths(&path).any(|dir| dir.join(program).is_file());
    let missing: Vec<String> = PROGRAMS
        .iter()
        .filter(|(program, _)| !on_path(program))
        .map(|(program, package)| format!("{program} (package {package})"))
        .chain(
            SKK_FILES
                .iter()
                .filter(|(file, _)| !Path::new(file).exists())
                .map(|(file, package)| format!("{file} (package {package})")),
        )
        .collect();
    assert!(
        missing.is_empty(),
        "install what the input method tests run: {}",
        missing.join(", ")
    );
}

/// The lines of `typed` (what foot's shell read), once there are `n`.
pub(crate) fn wait_for_lines(typed: &Path, n: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let done = poll(INPUT_TIMEOUT, POLL, || {
        lines = fs::read_to_string(typed)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        (lines.len() >= n).then_some(())
    });
    assert!(
        done.is_some(),
        "foot read {lines:?}, not {n} lines, within {INPUT_TIMEOUT:?}"
    );
    lines
}

/// m2-plan 2.1 (1) and 3.36: fcitx5-skk commits 日本語 into foot, and again after kokectl's
/// `ime restart` (over kokewm's IPC socket, O3) restarted it through the Supervisor; the
/// binding Mod+Ctrl+Shift+R asks the same restart (the held-keys test presses it).
/// kokewm logs at trace all along, and neither what was typed, nor the reading, nor what
/// was committed, nor any key's keysym or keycode shows in its log (3.40; the host's
/// protocol, which the harness has kokewm print, carries the host's keycodes and no text).
/// fcitx5 keeps the fake input method's assumptions over both instances. foot prints its
/// protocol traffic to its log, so that Enter waits until foot caught up with the
/// conversion (`Skk::type_nihongo_into_foot`).
#[test]
fn nested_ime_skk_commits_nihongo_into_foot_and_again_after_a_restart() {
    let artifacts =
        Artifacts::new("nested_ime_skk_commits_nihongo_into_foot_and_again_after_a_restart");
    let ready = artifacts.path("ready");
    let typed = artifacts.path("typed.txt");
    let foot_log = artifacts.path("foot.log");
    let foot = format!(
        "WAYLAND_DEBUG=client foot --config=/dev/null -e sh -c 'touch \"{}\"; while IFS= read -r line; do printf \"%s\\n\" \"$line\" >> \"{}\"; done' >'{}' 2>&1",
        ready.display(),
        typed.display(),
        foot_log.display()
    );
    let mut skk = Skk::start(
        artifacts,
        SkkOptions {
            args: &["--run", &foot],
            log: Some("trace"),
            wire: true,
        },
    );
    let found = poll(FOOT_TIMEOUT, POLL, || ready.exists().then_some(()));
    assert!(found.is_some(), "foot did not start");
    skk.wait_for_grab(0);

    skk.type_nihongo_into_foot(&foot_log, 1);
    assert_eq!(wait_for_lines(&typed, 1), [COMMITTED]);

    let activations = skk.activations();
    skk.restart_over_ipc();
    skk.wait_for_starts(2);
    skk.wait_for_grab(activations);
    skk.type_nihongo_into_foot(&foot_log, 2);
    assert_eq!(wait_for_lines(&typed, 2), [COMMITTED, COMMITTED]);

    let log = skk.s.kokewm.log();
    for secret in [TYPED.trim_end(), READING, COMMITTED] {
        assert!(!log.contains(secret), "kokewm logged {secret:?}");
    }
    let keys: Vec<&str> = log
        .lines()
        .filter(|l| !wire_log::is_wire_line(l))
        .filter(|l| l.contains("sym=") || l.contains("keycode"))
        .take(5)
        .collect();
    assert!(keys.is_empty(), "kokewm logged keys: {keys:#?}");
    let report = im_wire::report(&im_wire::messages(&skk.fcitx5_output()));
    assert!(report.activations >= 2, "{report:?}");
    assert_eq!(report.departures, Vec::<String>::new(), "{report:?}");
    skk.s.close_from_host();
}

/// The test client's window with a text input, and the text input's events so far.
struct Typing {
    c: InputClient,
    window: ClientToplevel,
    text_input: ClientTextInput,
    events: Vec<TextInputEvent>,
}

impl Typing {
    /// Maps a window with an enabled text input; waits until the input method is active for
    /// it and grabbed the keyboard.
    fn start(skk: &Skk) -> Self {
        let mut c = InputClient::connect(&skk.s.kokewm);
        let window = c.map(WINDOW);
        c.until("the window has the keyboard", |c| {
            c.keyboard_focus() == Some(ClientSurface::Toplevel(window))
        });
        let text_input = c.client().text_input().expect("a text input");
        let mut typing = Self {
            c,
            window,
            text_input,
            events: Vec::new(),
        };
        typing.until("the text input entered the window", |t| {
            t.events
                .contains(&TextInputEvent::Enter(Some(ClientSurface::Toplevel(
                    window,
                ))))
        });
        let activations = skk.activations();
        typing.enable(true);
        skk.wait_for_grab(activations);
        typing
    }

    /// Enables (or disables) the text input.
    fn enable(&mut self, on: bool) {
        let request = if on {
            TextInputRequest::Enable
        } else {
            TextInputRequest::Disable
        };
        self.c
            .client()
            .text_input_requests(self.text_input, &[request, TextInputRequest::Commit])
            .expect("the requests");
        self.until("kokewm has the request", |_| true);
    }

    /// Waits (round trips to kokewm) until `done` holds, gathering the text input's events.
    fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let found = poll(INPUT_TIMEOUT, TYPING_POLL, || {
            let client = self.c.client();
            client
                .roundtrip_blocking()
                .unwrap_or_else(|e| panic!("{what}: the connection failed: {e:?}"));
            let new = client.take_text_input_events(self.text_input);
            self.events.extend(new);
            done(self).then_some(())
        });
        assert!(
            found.is_some(),
            "{what}: not within {INPUT_TIMEOUT:?}; the text input received {:?}",
            self.events
        );
    }

    /// Presses `key` on the host's keyboard, and holds it until fcitx5 has handed it back
    /// and repeated it.
    fn hold_repeating(&mut self, skk: &mut Skk, key: u32) {
        let presses = |keys: &[(u32, bool)]| keys.iter().filter(|&&k| k == (key, true)).count();
        let before = presses(&self.c.client().keys());
        skk.s.sway.input().key(key, true).expect("a press");
        self.c
            .until("fcitx5 hands the key back and repeats it", |c| {
                presses(&c.keys()) >= before + REPEATING
            });
    }

    /// Watches the held `key` for [`REPEAT_WATCH`] after `change`, releases it, and watches
    /// as long again: no key reaches the window while `key` is held, and nothing but the
    /// release of `key` once it is up.
    fn release_after_watching(&mut self, skk: &mut Skk, key: u32, change: &str) {
        let held = self.keys_over(REPEAT_WATCH);
        assert_eq!(
            held,
            [],
            "keys reached the window while {key} was held after {change}"
        );
        skk.s.sway.input().key(key, false).expect("a release");
        let released = self.keys_over(REPEAT_WATCH);
        assert!(
            released.is_empty() || released == [(key, false)],
            "after {change}, the release of {key} let {released:?} reach the window"
        );
    }

    /// The keys the window gets over `span`, from what is on its way now on (round trips to
    /// kokewm all along).
    fn keys_over(&mut self, span: Duration) -> Vec<(u32, bool)> {
        self.until("what came before is in", |_| true);
        let before = self.c.client().keys().len();
        let client = self.c.client();
        let _: Option<()> = poll(span, TYPING_POLL, || {
            client
                .roundtrip_blocking()
                .unwrap_or_else(|e| panic!("the connection failed: {e:?}"));
            None
        });
        client.keys()[before..].to_vec()
    }

    /// How many times [`COMMITTED`] was committed.
    fn commits(&self) -> usize {
        self.events
            .iter()
            .filter(|e| **e == TextInputEvent::Commit(Some(COMMITTED.into())))
            .count()
    }

    /// Waits until [`COMMITTED`] was committed `n` times.
    fn wait_for_commits(&mut self, n: usize) {
        self.until(&format!("{n} commits of {COMMITTED}"), |t| t.commits() >= n);
    }

    /// A menu of the window that grabs the keyboard, opened by a click on the window.
    fn open_menu(&mut self, skk: &mut Skk) -> ClientPopup {
        let buttons = self.c.client().seat_events().len();
        skk.s.sway.input().click(20.0, 20.0).expect("a click");
        self.c.until("the window gets the click", |c| {
            c.seat_events().len() >= buttons + 2
        });
        let client = self.c.client();
        let menu = client
            .create_popup(
                PopupParent::Toplevel(self.window),
                PopupSpec::at((20, 20), (120, 80)),
            )
            .expect("a popup");
        client.grab_popup(menu).expect("a grab request");
        client.commit_popup(menu).expect("the initial commit");
        self.c
            .until("the menu is configured", |c| c.is_popup_configured(menu));
        self.c
            .client()
            .ack_popup_and_attach(
                menu,
                ShmContents::White {
                    width: 120,
                    height: 80,
                },
            )
            .expect("the menu is mapped");
        self.c.until("the menu has the keyboard", |c| {
            c.keyboard_focus() == Some(ClientSurface::Popup(menu))
        });
        menu
    }
}

/// m2-plan 2.1 (1), I3: while fcitx5-skk takes the keys, a menu that grabs the keyboard
/// opens; once the window's text input lets go of the input method (as GTK disables it
/// when its entry loses the keyboard), the menu gets the arrows and Enter, and fcitx5 gets
/// none of the arrows. When the menu closes and the text input is enabled again, fcitx5 is
/// activated again and the keys go to it: 日本語 is committed once more. fcitx5 keeps the
/// fake input method's assumptions over both activations.
#[test]
fn nested_ime_skk_menu_opened_while_typing_takes_the_arrows_and_enter() {
    let mut skk = Skk::start(
        Artifacts::new("nested_ime_skk_menu_opened_while_typing_takes_the_arrows_and_enter"),
        SkkOptions {
            wire: true,
            ..SkkOptions::default()
        },
    );
    let mut t = Typing::start(&skk);
    skk.type_nihongo();
    t.wait_for_commits(1);
    t.c.until("the window gets the Enter SKK passes on", |c| {
        c.keys().contains(&(KEY_ENTER, false))
    });

    let menu = t.open_menu(&mut skk);
    t.enable(false);
    t.c.client().take_seat_events();
    for key in [KEY_DOWN, KEY_DOWN, KEY_ENTER] {
        skk.s.sway.input().key_combo(&[key]).expect("a key");
    }
    t.c.until("the menu gets two arrows and Enter", |c| {
        c.keys().len() >= 6
    });
    assert_eq!(
        t.c.client().keys(),
        [
            (KEY_DOWN, true),
            (KEY_DOWN, false),
            (KEY_DOWN, true),
            (KEY_DOWN, false),
            (KEY_ENTER, true),
            (KEY_ENTER, false),
        ]
    );
    assert_eq!(
        t.c.client().keyboard_focus(),
        Some(ClientSurface::Popup(menu))
    );

    t.c.client().destroy_popup(menu).expect("the menu closes");
    let window = t.window;
    t.until("the text input is back on the window", |t| {
        t.events
            .iter()
            .rev()
            .find(|e| matches!(e, TextInputEvent::Enter(_) | TextInputEvent::Leave(_)))
            == Some(&TextInputEvent::Enter(Some(ClientSurface::Toplevel(
                window,
            ))))
    });
    let activations = skk.activations();
    t.enable(true);
    skk.wait_for_grab(activations);
    t.c.client().take_seat_events();
    skk.type_nihongo();
    t.wait_for_commits(2);
    t.c.until("the window gets the keys SKK passes on", |c| {
        c.keys().len() >= 4
    });
    assert_eq!(
        t.c.client().keys(),
        [
            (KEY_LEFTSHIFT, true),
            (KEY_LEFTSHIFT, false),
            (KEY_ENTER, true),
            (KEY_ENTER, false),
        ],
        "of the keys fcitx5 took, it passes on only Shift and Enter"
    );

    let messages = im_wire::messages(&skk.fcitx5_output());
    let arrows = messages
        .iter()
        .filter(|m| m.interface == "zwp_input_method_keyboard_grab_v2" && m.name == "key")
        .filter(|m| m.args.get(2).map(String::as_str) == Some(&KEY_DOWN.to_string()))
        .count();
    assert_eq!(arrows, 0, "fcitx5 got the menu's arrows");
    let report = im_wire::report(&messages);
    assert!(report.activations >= 2, "{report:?}");
    assert_eq!(report.departures, Vec::<String>::new(), "{report:?}");
    skk.s.close_from_host();
}

/// The keys a client still holds pressed after `events`, as it sees them: those an enter
/// listed and those pressed, until their releases or a leave.
fn unpaired(events: &[SeatEvent]) -> BTreeSet<u32> {
    let mut held = BTreeSet::new();
    for event in events {
        match event {
            SeatEvent::KeyboardEnter { keys, .. } => held.extend(keys.iter().copied()),
            SeatEvent::KeyboardLeave { .. } => held.clear(),
            SeatEvent::Key { key, pressed: true } => {
                assert!(held.insert(*key), "{key} pressed twice: {events:?}");
            }
            SeatEvent::Key {
                key,
                pressed: false,
            } => assert!(held.remove(key), "{key} released unpressed: {events:?}"),
            _ => {}
        }
    }
    held
}

/// m2-plan I8 (fcitx5 #1699, umbriel #237): Down, which fcitx5-skk hands back and repeats
/// while its grab holds it, is held while fcitx5's grab ends and another starts (the text
/// input is disabled and enabled again), and while fcitx5 restarts (Mod+Ctrl+Shift+R);
/// Down pressed while the text input is disabled is held while the grab starts. Each time
/// no key reaches the window while Down is still held after the change, nor after its
/// release but that release, and the window is left with no key held; fcitx5 got the
/// release of each key its grabs got before it let go of them, and keeps the fake input
/// method's assumptions.
#[test]
fn nested_ime_skk_held_keys_neither_stick_nor_repeat_forever() {
    let mut skk = Skk::start(
        Artifacts::new("nested_ime_skk_held_keys_neither_stick_nor_repeat_forever"),
        SkkOptions {
            wire: true,
            ..SkkOptions::default()
        },
    );
    let mut t = Typing::start(&skk);

    t.hold_repeating(&mut skk, KEY_DOWN);
    let activations = skk.activations();
    t.enable(false);
    t.enable(true);
    skk.wait_for_grab(activations);
    t.release_after_watching(&mut skk, KEY_DOWN, "the grab ended and another started");

    t.hold_repeating(&mut skk, KEY_DOWN);
    let activations = skk.activations();
    skk.s
        .sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_R])
        .expect("Super+Ctrl+Shift+R");
    skk.wait_for_starts(2);
    skk.wait_for_grab(activations);
    t.release_after_watching(&mut skk, KEY_DOWN, "fcitx5 restarted");

    t.enable(false);
    skk.s.sway.input().key(KEY_DOWN, true).expect("a press");
    t.c.until("the window gets Down", |c| {
        c.keys().last() == Some(&(KEY_DOWN, true))
    });
    let activations = skk.activations();
    t.enable(true);
    skk.wait_for_grab(activations);
    t.release_after_watching(&mut skk, KEY_DOWN, "the grab started");

    assert_eq!(
        unpaired(t.c.client().seat_events()),
        BTreeSet::new(),
        "the window"
    );
    let messages = im_wire::messages(&skk.fcitx5_output());
    assert_eq!(
        im_wire::deactivations_holding_keys(&messages),
        Vec::<String>::new()
    );
    let report = im_wire::report(&messages);
    assert!(report.activations >= 4, "{report:?}");
    assert_eq!(report.departures, Vec::<String>::new(), "{report:?}");
    skk.s.close_from_host();
}

/// The census kinds that hold still while only typing happens ([`stable`]), once they kept
/// still for [`STILL_FOR`]: a buffer that a frame in flight still samples is given back once
/// the GPU completed it, at the latest by the idle maintenance (every second).
fn stable_at_rest(skk: &Skk) -> BTreeMap<String, u64> {
    let mut last = stable(&skk.census());
    let mut still = Deadline::after(STILL_FOR);
    let rest = poll(CENSUS_TIMEOUT, POLL, || {
        let now = stable(&skk.census());
        if now != last {
            last = now;
            still = Deadline::after(STILL_FOR);
            return None;
        }
        still.passed().then(|| last.clone())
    });
    rest.unwrap_or_else(|| panic!("the census did not keep still: {last:?}"))
}

/// The census kinds of `census` that hold still while only typing happens.
fn stable(census: &BTreeMap<String, u64>) -> BTreeMap<String, u64> {
    census
        .iter()
        .filter(|(name, _)| STABLE_KINDS.contains(&name.as_str()) || name.starts_with("app.ime."))
        .map(|(name, &count)| (name.clone(), count))
        .collect()
}

/// m2-plan I7: 10 000 key presses through fcitx5-skk, in rounds of 100 typings of
/// "Nihongo", space and Enter, with a new activation of the input method after each round
/// (a new grab and a new virtual keyboard), leave kokewm's census as it was after the first
/// typing; at the exit every client-owned kind is zero again (`--census-check`).
#[test]
fn nested_ime_skk_ten_thousand_keys_leave_the_census_at_its_baseline() {
    let mut skk = Skk::start(
        Artifacts::new("nested_ime_skk_ten_thousand_keys_leave_the_census_at_its_baseline"),
        // A slow GPU, as one that other tests share: the frames of the window's first
        // buffers are still in flight as the first typing ends.
        SkkOptions {
            args: &["--debug-gpu-delay", "40"],
            ..SkkOptions::default()
        },
    );
    let mut t = Typing::start(&skk);
    skk.type_nihongo();
    t.wait_for_commits(1);
    let baseline = stable_at_rest(&skk);

    let mut typings = 1;
    for _ in 0..ROUNDS {
        for _ in 0..TYPINGS_PER_ROUND {
            skk.type_nihongo();
            typings += 1;
            t.wait_for_commits(typings);
        }
        let activations = skk.activations();
        t.enable(false);
        t.enable(true);
        skk.wait_for_grab(activations);
    }

    let mut last = BTreeMap::new();
    let settled = poll(CENSUS_TIMEOUT, POLL, || {
        last = stable(&skk.census());
        (last == baseline).then_some(())
    });
    skk.s.artifacts.write(
        "census.txt",
        format!("baseline {baseline:#?}\nafter {typings} typings {last:#?}\n"),
    );
    assert!(
        baseline
            .keys()
            .filter(|name| name.starts_with("app.ime."))
            .count()
            >= 4,
        "the census counts the input method's objects: {baseline:?}"
    );
    assert!(
        settled.is_some(),
        "after {} key presses the census is {last:?}, not its baseline {baseline:?}",
        typings * PRESSES_PER_TYPING
    );
    skk.s.close_from_host();
}
