// SPDX-License-Identifier: GPL-3.0-or-later
//! The shell's soak (m6-plan 2.1 の 10, F2 and F1's note of 2026-10-23, 付録 C の C-24): a
//! headless kokewm of two outputs runs the soak's policy source (`policies/ShellSoak.cs`, built
//! by the launcher) for two hours: every window's decoration is glass that springs between the
//! states kokeWM switches (focus, maximize) and is rebuilt when its title changes, and each
//! output has the policy's workspaces. A window stays the whole run (its client answers the
//! configures each focus move sends it, as a client does: J-4799). Each stretch between two
//! quiets saves the policy's source anew (a hot reload: the launcher builds it and the host
//! declares everything again), binds the shell's clients and an IPC subscriber
//! (`shell_bound`: a bar, a display tool, an output-power watch, `kokectl events`), and applies
//! an output configuration (the headless backend refuses it: its outputs stay as `--outputs`
//! made them); then its cycles each map two windows of a client of its own (server-side
//! decorations: the focus moves twice, and each move springs the frames it changes; the second
//! goes on the output at scale 1.5), maximize and restore the second (the insets' cases),
//! switch both outputs' workspaces away and back through the bar, rename the first and the
//! kept one (rebuilds), and close both: by their client's requests or by its disconnect, in
//! turn. The quiets ([`SoakPlan`]) unbind the shell's clients, close nothing more and let the
//! springs land; then kokewm's census, the decorations' holdings (`kokectl debug ui`'s counts)
//! and kokewm's resident memory are sampled, and [`shell_soak::verdict`] judges them. The kept
//! window must show its decoration at every quiet, nothing may be refused, the policy host must
//! never be cut, the churn must have happened ([`Churn`]), and kokewm exits with its census and
//! the validation layer clean. Each stretch starts once its save is declared, and must keep
//! the glass and the rebuilds going ([`Stretch`]): every output's glass blurs again by its
//! quiet (`kokectl effects status`), kokeWM asks for at least two rebuilds a cycle and the host
//! answers them, and the kept window's decoration follows each of its retitles (its tree marks
//! a title that ends with "two", so its node count changes with each).
//!
//! `KOKEWM_SHELL_SOAK_SECS` shortens it (a short form, as its `verdict.txt` says).

use std::fs;
use std::time::Duration;

use kokewm_core::testkit::client::{
    ClientToplevel, DecorationMode, OutputManagementEvent, ShmContents, TestClient,
};
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, poll};
use std::collections::BTreeMap;

use koke_ipc::{Request, Response, reply};

use crate::headless::HeadlessSession;
use crate::input_client::InputClient;
use crate::kokewm::{Kokewm, Launch, Sandboxed as _};
use crate::nested_policy::{
    FALLBACK, LAUNCHER_VAR, ON_TRIAL, REBUILD_ANSWERED, REBUILD_ASKED, UI_CHANGED, UI_DRIVE_LOG,
    host_dll, kokewm_config, repository_data,
};
use crate::shell_bound::ShellBound;
use crate::shell_ipc::{Ipc, Kind};
use crate::shell_soak::{self, Churn, ShellSample, SoakPlan, Stretch, StretchCounts, TitleFollow};
use crate::sway::STILL_ANIMATIONS;

/// The variable that sets how many seconds the soak runs (the gate's two hours by default).
const LENGTH_VAR: &str = "KOKEWM_SHELL_SOAK_SECS";
/// Two outputs, the second at scale 1.5 (the glass and the text at a fractional scale).
const OUTPUTS: &str = "1920x1080@60,1280x720@60:1.5";
/// The soak's policy source, as a user's.
const POLICY: &str = "policies/ShellSoak.cs";
/// How long the launcher may take to build the source and the host to declare its glass.
const HOST_TIMEOUT: Duration = Duration::from_secs(180);
/// A quiet's length (m6-plan 2.1 の 10): past every spring's landing.
const QUIET: Duration = Duration::from_secs(5);
/// How long kokewm may take to configure a window, and to exit once asked to.
const CONFIGURE_TIMEOUT: Duration = Duration::from_secs(30);
const EXIT_TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);
/// The windows' size, the kept one's app id and the cycles' titles (two of each, in turn).
const WINDOW: (i32, i32) = (320, 200);
const KEPT_APP: &str = "kokewm-soak-kept";
const CYCLE_APPS: [&str; 2] = ["kokewm-soak-a", "kokewm-soak-b"];
const TITLES: [&str; 2] = ["soak one", "soak two"];
/// The outputs as the shell's clients name them, and the workspaces a cycle switches between
/// on each (the policy's first two).
const OUTPUT_NAMES: [&str; 2] = ["HEADLESS-1", "HEADLESS-2"];
const WORKSPACES: [&str; 2] = ["1", "2"];
/// How many workspaces the policy declares for each output.
const WORKSPACES_EACH: usize = 12;
/// The mark's colour in the soak's source, and the one a reload alternates it with.
const MARK: &str = "#F38BA8FF";
const RELOADED_MARK: &str = "#A6E3A1FF";
/// The scale an output configuration asks for (refused).
const ASKED_SCALE: f64 = 1.25;
/// How long kokewm may take to answer an output configuration.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the kept window's decoration may take to follow its retitle (the host rebuilds
/// it), and how often kokewm's log is read while a save is built.
const FOLLOW_TIMEOUT: Duration = Duration::from_secs(10);
const LOG_POLL: Duration = Duration::from_millis(200);

#[test]
#[ignore = "the shell's 2-hour soak (m6-plan C-24): the full tier, or alone with \
            `KOKEWM_SHELL_SOAK_SECS=N scripts/check-gpu.sh -p kokewm --run-ignored only \
            -E 'test(=headless_shell_soak::headless_shell_soak)'`"]
fn headless_shell_soak() {
    let plan = SoakPlan::new(Duration::from_secs(length_secs()));
    let artifacts = Artifacts::new("headless_shell_soak");
    let session = HeadlessSession::start();
    let mut kokewm = start(&session, &artifacts, &plan);
    let host_log = artifacts.path("policy-host.log");
    let declared = poll(HOST_TIMEOUT, POLL, || {
        let on_trial = fs::read_to_string(&host_log)
            .unwrap_or_default()
            .contains(ON_TRIAL);
        (on_trial && kokewm.log().contains(UI_CHANGED)).then_some(())
    });
    assert!(
        declared.is_some(),
        "the soak's policy is not built and declared within {HOST_TIMEOUT:?}; see {}",
        artifacts.dir().display()
    );

    let ipc = Ipc::of(session.runtime_dir(), &kokewm);
    let source = artifacts.path("config/policy").join(
        std::path::Path::new(POLICY)
            .file_name()
            .expect("the source's file name"),
    );
    let base = fs::read_to_string(&source).expect("the copied source");
    let mut churn = Churn::default();
    let mut scene = GlassScene::map(&kokewm, &ipc);
    let run = Deadline::after(plan.length());
    let mut samples = Vec::new();
    let mut failed = Vec::new();
    while !run.passed() {
        churn.reloads += 1;
        let declared = lines_with(&kokewm.log(), UI_CHANGED);
        fs::write(&source, reloaded_source(&base, churn.reloads)).expect("the source saved");
        let redeclared = poll(HOST_TIMEOUT, LOG_POLL, || {
            (lines_with(&kokewm.log(), UI_CHANGED) > declared).then_some(())
        });
        if redeclared.is_none() {
            failed.push(format!(
                "save {} was not declared within {HOST_TIMEOUT:?}",
                churn.reloads
            ));
        }
        let stretch = Deadline::after(plan.quiet_every().min(run.remaining()));
        let start = stretch_counts(&ipc, &kokewm);
        let cycles = scene.cycles;
        let mut bound = ShellBound::bind(&kokewm, &ipc);
        churn.subscriptions += 1;
        bound.until("the workspaces of both outputs", |told| {
            OUTPUT_NAMES.iter().all(|output| {
                told.workspaces
                    .get(*output)
                    .is_some_and(|w| w.len() == WORKSPACES_EACH)
            })
        });
        churn.configurations += 1;
        if refused_configuration(&kokewm) {
            churn.refused += 1;
        }
        loop {
            churn.switches += scene.cycle(&kokewm, &ipc, &mut bound);
            if stretch.passed() {
                break;
            }
        }
        drop(bound);
        std::thread::sleep(QUIET);
        let at = plan.length().saturating_sub(run.remaining());
        let (kinds, quiet_failures) = held(&ipc);
        failed.extend(quiet_failures.into_iter().map(|f| format!("at {at:?} {f}")));
        let stretch = Stretch {
            outputs: OUTPUT_NAMES.map(str::to_owned).to_vec(),
            start,
            quiet: stretch_counts(&ipc, &kokewm),
            cycles: scene.cycles - cycles,
            titles: std::mem::take(&mut scene.titles),
        };
        failed.extend(
            stretch
                .failures()
                .into_iter()
                .map(|f| format!("at {at:?} {f}")),
        );
        let sample = ShellSample {
            at,
            rss_kib: kokewm
                .rss_kib()
                .expect("kokewm's resident memory (VmRSS in its /proc status)"),
            kinds,
        };
        artifacts.write(
            &format!("sample-{:03}.txt", samples.len()),
            format!("{sample:?}\n"),
        );
        samples.push(sample);
    }
    let cycles = scene.cycles;
    drop(scene);

    churn.trials = u64::try_from(
        fs::read_to_string(&host_log)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains(ON_TRIAL))
            .count(),
    )
    .expect("a count");
    failed.extend(churn.failures());
    let log = kokewm.log();
    let (asked, answered, cut) = (
        lines_with(&log, REBUILD_ASKED),
        lines_with(&log, REBUILD_ANSWERED),
        lines_with(&log, FALLBACK),
    );
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    failed.extend(
        shell_soak::verdict(&plan, &samples)
            .err()
            .unwrap_or_default(),
    );
    if cut > 0 {
        failed.push(format!(
            "FloatingPolicy decided in the host's stead {cut} times"
        ));
    }
    failed.extend(kokewm.exit_check_failures());
    let rss = |s: Option<&ShellSample>| s.map_or(0, |s| s.rss_kib);
    artifacts.write(
        "verdict.txt",
        format!(
            "{}; {} samples; {} cycles; rebuilds asked {asked}, answer batches {answered}; \
             reloads {}, generations on trial {}; workspace switches {}; output \
             configurations {}, refused {}; subscribed stretches {}; resident memory {} KiB at \
             the first sample, {} KiB at the last; {}\n",
            plan.describe(),
            samples.len(),
            cycles,
            churn.reloads,
            churn.trials,
            churn.switches,
            churn.configurations,
            churn.refused,
            churn.subscriptions,
            rss(samples.first()),
            rss(samples.last()),
            if failed.is_empty() {
                "passed".to_owned()
            } else {
                format!("failed: {}", failed.join("; "))
            }
        ),
    );
    assert!(
        failed.is_empty(),
        "the soak failed: {failed:#?}; see {}",
        artifacts.dir().display()
    );
}

/// How many lines of `log` hold `mark`.
fn lines_with(log: &str, mark: &str) -> u64 {
    u64::try_from(log.lines().filter(|l| l.contains(mark)).count()).expect("a count")
}

/// What a stretch counts at its start and at its quiet: each output's blurs, and the rebuilds
/// kokeWM asked for and the host's answers (kokewm's log).
fn stretch_counts(ipc: &Ipc, kokewm: &Kokewm) -> StretchCounts {
    let log = kokewm.log();
    StretchCounts {
        blurs: ipc
            .effects()
            .blur
            .into_iter()
            .map(|b| (b.output, b.blurs))
            .collect(),
        rebuilds_asked: lines_with(&log, REBUILD_ASKED),
        rebuilds_answered: lines_with(&log, REBUILD_ANSWERED),
    }
}

/// The soak's length in seconds: [`LENGTH_VAR`], or the gate's.
fn length_secs() -> u64 {
    std::env::var(LENGTH_VAR).map_or(shell_soak::GATE_LENGTH.as_secs(), |v| {
        v.parse()
            .unwrap_or_else(|e| panic!("{LENGTH_VAR}={v} is no number: {e}"))
    })
}

/// Starts kokewm on its headless backend with the soak's policy source, the
/// validation layer fatal, the census checked at its exit, and the decorations' debug lines.
fn start(session: &HeadlessSession, artifacts: &Artifacts, plan: &SoakPlan) -> Kokewm {
    let tmp = artifacts.path("policy-host-tmp");
    fs::create_dir(&tmp).expect("the host's temporary directory");
    let policy = artifacts.path("config/policy");
    fs::create_dir_all(&policy).expect("the configuration's policy directory");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/e2e")
        .join(POLICY);
    fs::copy(
        &source,
        policy.join(source.file_name().expect("the source's file name")),
    )
    .expect("the soak's policy source");
    fs::write(
        artifacts.path("config/config.toml"),
        kokewm_config(
            &host_dll(LAUNCHER_VAR),
            &tmp,
            &artifacts.path("policy-host.log"),
            None,
        ) + "source = \"policy\"\n"
            + STILL_ANIMATIONS,
    )
    .expect("kokewm's configuration");
    let [config, state, cache] = ["config", "state", "cache"].map(|name| {
        artifacts
            .path(name)
            .to_str()
            .expect("a UTF-8 path")
            .to_owned()
    });
    let data = repository_data();
    let args = [
        "--backend",
        "headless",
        "--outputs",
        OUTPUTS,
        "--validation",
        "fatal",
        "--census-check",
        "--config-dir",
        &config,
        "--state-dir",
        &state,
        "--cache-dir",
        &cache,
        "--data-dir",
        data.to_str().expect("a UTF-8 path"),
    ];
    let launch = Launch {
        watchdog: plan.length() + Duration::from_secs(20 * 60),
        wire_log: false,
        commit_trace: false,
        log: Some(UI_DRIVE_LOG),
        ..Launch::default()
    };
    Kokewm::start(session, artifacts, &args, launch)
}

/// The decorations' holdings that a quiet must show at most as it did while settling (the
/// others of `kokectl debug ui`'s counts are totals of a run, or must stay 0).
const UI_HOLDINGS: [&str; 7] = [
    "nodes",
    "regions",
    "moving",
    "tracks",
    "bindings",
    "fading",
    "copy_bytes",
];
/// The counts of `kokectl debug ui` that must stay 0.
const UI_NEVER: [&str; 3] = ["refused", "diffs_over_cap", "copy_failed"];

/// What kokewm holds in a quiet: its census and the decorations' holdings (as `ui.<name>`,
/// counts only); and what the quiet shows that may not be (a count of [`UI_NEVER`], a window
/// whose decoration is not shown).
fn held(ipc: &Ipc) -> (BTreeMap<String, Kind>, Vec<String>) {
    let mut kinds = ipc.census();
    let Response::Ok(payload) = ipc.ask(&Request::DebugUi {
        window: None,
        text_page: None,
    }) else {
        panic!("kokewm refused `debug ui`");
    };
    let ui = reply::decode::<reply::Ui>(payload).expect("the decorations' counts");
    let mut failures = Vec::new();
    for count in &ui.counts {
        if UI_HOLDINGS.contains(&count.name.as_str()) {
            kinds.insert(
                format!("ui.{}", count.name),
                Kind {
                    count: count.value,
                    bytes: 0,
                },
            );
        } else if UI_NEVER.contains(&count.name.as_str()) && count.value > 0 {
            failures.push(format!(
                "the decorations' {} is {}",
                count.name, count.value
            ));
        }
    }
    let shown: Vec<&str> = ui.windows.iter().map(|w| w.shows.as_str()).collect();
    if shown != ["decorated"] {
        failures.push(format!(
            "the windows show {shown:?}, not the kept one's decoration"
        ));
    }
    (kinds, failures)
}

/// The kept window, and the cycles of windows that come and go around it.
struct GlassScene {
    kept: InputClient,
    window: ClientToplevel,
    cycles: u64,
    /// The kept window's title, and the nodes of the decoration it showed with it.
    kept_title: &'static str,
    kept_nodes: u64,
    /// The kept window's retitles since they were last taken, and those its decoration
    /// followed.
    titles: TitleFollow,
}

impl GlassScene {
    /// Maps the kept window, and waits for its decoration.
    fn map(kokewm: &Kokewm, ipc: &Ipc) -> Self {
        let mut kept = InputClient::connect(kokewm);
        let window = map_glass(&mut kept, KEPT_APP, TITLES[0]);
        let shown = poll(FOLLOW_TIMEOUT, POLL, || {
            ipc.ui_of(KEPT_APP).filter(|w| w.shows == "decorated")
        })
        .expect("the kept window's decoration");
        Self {
            kept,
            window,
            cycles: 0,
            kept_title: TITLES[0],
            kept_nodes: shown.nodes,
            titles: TitleFollow::default(),
        }
    }

    /// One cycle (see the module's doc), with the shell's clients `bound`; the workspace
    /// commits it made.
    fn cycle(&mut self, kokewm: &Kokewm, ipc: &Ipc, bound: &mut ShellBound) -> u64 {
        let n = self.cycles;
        let title = TITLES[usize::from(n % 2 == 1)];
        let mut client = InputClient::connect(kokewm);
        let a = map_glass(&mut client, CYCLE_APPS[0], title);
        let b = map_glass(&mut client, CYCLE_APPS[1], title);
        let c = client.client();
        c.set_maximized(b).expect("a maximize request");
        settle(c, b, true);
        c.unset_maximized(b).expect("an unmaximize request");
        settle(c, b, false);
        for workspace in [WORKSPACES[1], WORKSPACES[0]] {
            bound.commit(&OUTPUT_NAMES.map(|output| (output, workspace)));
        }
        c.set_title(a, TITLES[usize::from(n.is_multiple_of(2))])
            .expect("a title");
        c.commit(a).expect("a commit");
        let kept = self.kept.client();
        kept.roundtrip_blocking().expect("the kept window's client");
        kept.set_title(self.window, title).expect("a title");
        commit_answering(kept, self.window);
        kept.roundtrip_blocking().expect("the kept window's client");
        if title != self.kept_title {
            self.follow(ipc, title);
        }
        if n.is_multiple_of(2) {
            for window in [a, b] {
                c.unmap(window).expect("unmapped");
                c.destroy_toplevel(window).expect("destroyed");
            }
            c.roundtrip_blocking().expect("the cycle's client");
        }
        drop(client);
        self.cycles += 1;
        2
    }
}

impl GlassScene {
    /// Counts the kept window's retitle to `title`, and whether its decoration followed it:
    /// the mark comes or goes, so its node count changes.
    fn follow(&mut self, ipc: &Ipc, title: &'static str) {
        self.titles.retitles += 1;
        let before = self.kept_nodes;
        let followed = poll(FOLLOW_TIMEOUT, POLL, || {
            ipc.ui_of(KEPT_APP)
                .filter(|w| w.shows == "decorated" && w.nodes != before)
        });
        if let Some(shown) = followed {
            self.titles.followed += 1;
            self.kept_nodes = shown.nodes;
        } else if let Some(shown) = ipc.ui_of(KEPT_APP) {
            // Not followed: the next retitle is judged from what it shows now.
            self.kept_nodes = shown.nodes;
        }
        self.kept_title = title;
    }
}

/// The soak's policy source as its `n`th save after the first (`base` as it is for 0): the
/// mark's colour alternates, so every save is a change the launcher builds and the host
/// declares again whole.
fn reloaded_source(base: &str, n: u64) -> String {
    assert!(base.contains(MARK), "the soak's source marks with {MARK}");
    if n.is_multiple_of(2) {
        base.to_owned()
    } else {
        base.replace(MARK, RELOADED_MARK)
    }
}

/// Applies an output configuration that asks every head of `kokewm` for another scale, from a
/// display tool of its own; whether kokeWM refused it (`failed`). The tool disconnects after.
fn refused_configuration(kokewm: &Kokewm) -> bool {
    let mut tool = kokewm.connect();
    tool.roundtrip_blocking().expect("a round trip");
    let manager = tool.bind_output_manager(4).expect("the output manager");
    let serial = poll(ANSWER_TIMEOUT, POLL, || {
        tool.roundtrip_blocking().expect("a round trip");
        tool.output_serial(manager)
    })
    .expect("the heads told");
    let configuration = tool.create_output_configuration(manager, serial);
    for head in tool.told_heads(manager) {
        let enabled = tool.enable_output_head(configuration, head.head.expect("a head object"));
        tool.set_output_head_scale(enabled, ASKED_SCALE);
    }
    tool.apply_output_configuration(configuration);
    let answers = poll(ANSWER_TIMEOUT, POLL, || {
        tool.roundtrip_blocking().expect("a round trip");
        let answers = tool.configuration_answers(configuration);
        (!answers.is_empty()).then_some(answers)
    })
    .expect("an answer to the configuration");
    answers == [OutputManagementEvent::Failed(configuration)]
}

/// Maps a window of `client` with server-side decorations, `app_id` and `title`.
fn map_glass(client: &mut InputClient, app_id: &str, title: &str) -> ClientToplevel {
    client.map_with(WINDOW, |c, t| {
        c.decorate(t, Some(DecorationMode::Server))
            .expect("a decoration");
        c.set_app_id(t, app_id).expect("an app id");
        c.set_title(t, title).expect("a title");
    })
}

/// Commits `window` as a client does: acknowledging its latest configure, with a buffer of
/// its size, if one came (J-4799: the kept window's activations, each focus move's, stay
/// with kokeWM until it acknowledges one).
fn commit_answering(client: &mut TestClient, window: ClientToplevel) {
    if client.is_configured(window) {
        let (width, height) = client
            .last_configure(window)
            .map(|c| c.size)
            .filter(|&(w, h)| w > 0 && h > 0)
            .unwrap_or(WINDOW);
        client
            .ack_configure_and_attach_shm(window, ShmContents::White { width, height })
            .expect("the configure acknowledged");
    } else {
        client.commit(window).expect("a commit");
    }
}

/// Acknowledges `window`'s configures (with a buffer of their size) until it was last
/// configured `maximized` and has no configure left to acknowledge.
fn settle(client: &mut TestClient, window: ClientToplevel, maximized: bool) {
    let done = poll(CONFIGURE_TIMEOUT, POLL, || {
        client.roundtrip_blocking().expect("a round trip");
        if client.is_configured(window) {
            commit_answering(client, window);
            return None;
        }
        client
            .last_configure(window)
            .is_some_and(|c| c.maximized == maximized)
            .then_some(())
    });
    assert!(
        done.is_some(),
        "the window is not configured {} within {CONFIGURE_TIMEOUT:?}: {:?}",
        if maximized { "maximized" } else { "restored" },
        client.last_configure(window)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> String {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/e2e")
            .join(POLICY);
        fs::read_to_string(source).expect("the soak's policy source")
    }

    /// Each save differs from the one before, and the first is the source itself.
    #[test]
    fn every_save_of_the_soaks_source_is_a_change() {
        let base = base();
        assert_eq!(reloaded_source(&base, 0), base);
        for n in 1..4 {
            assert_ne!(
                reloaded_source(&base, n),
                reloaded_source(&base, n - 1),
                "save {n}"
            );
        }
        assert_eq!(reloaded_source(&base, 2), base);
    }
}
