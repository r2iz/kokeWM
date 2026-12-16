// SPDX-License-Identifier: GPL-3.0-or-later
//! The scheduler's headless A/B (m5a-plan 2.1 の 8, 6.3; `headless_scheduler_ab`): kokewm's
//! predictive start on and off in turns on its headless backend, judged by the plan's
//! verdicts ([`sched_ab`](crate::tty_report::sched_ab)). It is `#[ignore]`d and only in S9's
//! gate (`scripts/e2e-tiers.sh`'s `E2E_S9_GATE`, which `check-gpu.sh --tier s9` runs after
//! the full tier; m5a-plan 7.0), and its record must pass on the build S9 runs
//! (`target/m5a/s9/gate-<ID>.txt`).
//!
//! The outputs: DP-2's 3840x2160 at 144 Hz, scale 1.5 (`HEADLESS-1`), and a 1920x1080 at
//! 60 Hz (`HEADLESS-2`). On each a test client's fullscreen window draws a square of its
//! buffer again 1 ms after it saw each frame callback (`CommitDeadline`; the notes tell how
//! late after it the commits came), asking for the presentation feedback of each commit
//! (wp_presentation): the client's own commit to shown, beside kokeWM's stats (its
//! `t_client_commit=`, T2). In front of it the plan's window of compositing load, an
//! on-screen display a quarter of the output's width and height (the overlay layer), draws
//! itself again whole as soon as each of its frame callbacks comes, as a surface animating at
//! the refresh does (J-2193): its commit starts the frame that has no planned start at once,
//! so the test client's commit a millisecond later waits for the flip after; a planned start
//! waits for both. Frame callbacks are answered at the flip either way (T2), so without the
//! load the test client keeps whichever phase it fell into, and the switches leave it in the
//! one the prediction gains nothing over (J-2188). It judges a kokewm of Cargo's session
//! profile, the build S9 runs (6.3; [`session_subject`], J-2199), with small updates: on the
//! debug subject whole-output uploads at 144 Hz left the prediction no headroom on DP-2, and
//! even small ones there delayed the 60 Hz output's planned starts on the one event loop.
//!
//! After a warm-up (30 s), the prediction goes on and off in turns, 60 s each, four times
//! each (`[scheduler] predictive`, kokewm's configuration read again: the switch as the
//! effects' load switches its phases, J-1074; T2's key must take effect on a reload, not only
//! at the start). Each setting then has some 33,000 flips of
//! DP-2 and 13,900 of the 60 Hz output after each section's first 2 s. The verdicts, on each
//! output: from the stats, the plan's three ([`HeadAb::verdicts`]) on enough samples
//! ([`HeadAb::too_few_samples`]); from the client's feedback, the two of the latency
//! ([`latency_verdicts`]) on its commits of each setting, every one told by the end, few
//! discarded and presented about as often as the flips due ([`ClientHalf::verdict`]); and the
//! switch must show in each section of the stats ([`switch_took`]). `verdict.txt` keeps them
//! with the counts; a failed one fails the test.
//!
//! `KOKEWM_SCHED_AB_SECS` and `KOKEWM_SCHED_AB_WARMUP` shorten a trial run (the gate's record
//! is of the plan's lengths).

use std::fs;
use std::time::{Duration, Instant};

use kokewm_core::testkit::client::{
    ClientFeedback, ClientLayerSurface, ClientToplevel, FeedbackEvent, LayerSpec, ShmContents,
    TestClient,
};
use kokewm_core::testkit::sandbox::SandboxDir;
use nix::sys::signal::Signal;

use koke_ipc::{Request, Response};

use crate::artifacts::Artifacts;
use crate::headless::{HeadlessSession, ask};
use crate::kokewm::{Kokewm, Launch};
use crate::stats_log::{self, Outcome, TtyFrameLine};
use crate::sway::STILL_ANIMATIONS;
use crate::tty_report::sched_ab::{
    EDGE_NS, HeadAb, MIN_COMMIT_SHARE, Section, Setting, Verdict, distribution, latency_verdicts,
    ms,
};

/// DP-2's stand-in, and the 60 Hz output.
const OUTPUTS: &str = "3840x2160@144:1.5,1920x1080@60";
const HEADS: [(&str, i64); 2] = [("HEADLESS-1", 6_944_444), ("HEADLESS-2", 16_666_667)];
/// The plan's lengths (6.3), and the variables that shorten a trial.
const SECTION_SECS: u64 = 60;
const WARMUP_SECS: u64 = 30;
const SECTION_VAR: &str = "KOKEWM_SCHED_AB_SECS";
const WARMUP_VAR: &str = "KOKEWM_SCHED_AB_WARMUP";
/// How long after a frame callback the test clients commit (6.3); the loads commit at once.
const AFTER_CALLBACK: Duration = Duration::from_millis(1);
/// The side of the square of its buffer a test client draws again, in buffer pixels.
const CLIENT_SQUARE: i32 = 256;
/// The load is this much narrower and lower than its output (a sixteenth of its area).
const LOAD_DIVISOR: i32 = 4;
/// The longest the clients sleep between their round trips.
const IDLE: Duration = Duration::from_micros(200);
const EXIT_TIMEOUT: Duration = Duration::from_secs(30);
/// The longest the clients wait, after the last section, for kokewm to tell the feedback of
/// their last commits (some refreshes).
const SETTLE: Duration = Duration::from_secs(1);
/// How long the clients sleep between their round trips while they wait.
const SETTLE_POLL: Duration = Duration::from_millis(2);
/// The share of a setting's commits that may be discarded (superseded before they showed):
/// one discarded is a latency not counted, which could have been the slowest. To be
/// calibrated from this A/B's records and S9-2's first run (J-2186; the first run's
/// measurement: `verdict.txt`'s lines, J-2195).
const DISCARD_ALLOWANCE: f64 = 0.001;
/// The least share of an off section's submitted frames that must carry a plan
/// (`start_reason=disabled`) for the section to show its setting. To be calibrated as
/// [`DISCARD_ALLOWANCE`] is (J-2186, J-2195).
const OFF_PLANNED_SHARE: f64 = 0.9;
/// CLOCK_MONOTONIC's id: the presentation clock the client's times must be in.
const CLOCK_MONOTONIC: u32 = 1;
/// kokewm's configuration: the effects still (no animation), no input method.
const BASE_CONFIG: &str = "[ime]\nenabled = false\n";

#[test]
#[ignore = "the scheduler's A/B (m5a-plan 6.3): S9's gate runs it (check-gpu.sh --tier s9)"]
fn headless_scheduler_ab() {
    if let Err(why) = session_subject(std::env::var("KOKEWM_E2E_BIN").ok().as_deref()) {
        panic!("{why}");
    }
    let section = Duration::from_secs(env_number(SECTION_VAR, SECTION_SECS));
    let warmup = Duration::from_secs(env_number(WARMUP_VAR, WARMUP_SECS));
    let artifacts = Artifacts::new("headless_scheduler_ab");
    let longest = warmup + section * 8 + Duration::from_secs(300);
    let mut run = Run::start(&artifacts, longest);

    run.set_predictive(true);
    run.clients_for(warmup);
    let mut sections = Vec::new();
    for n in 0..8 {
        let setting = if n % 2 == 0 {
            Setting::On
        } else {
            Setting::Off
        };
        run.set_predictive(setting == Setting::On);
        let from = i128::from(monotonic_ns());
        run.clients_for(section);
        sections.push(Section {
            from,
            to: i128::from(monotonic_ns()),
            setting,
        });
    }
    let (lines, commits, delays) = run.end();

    let mut verdicts: Vec<Verdict> = Vec::new();
    // How late each client committed after its callbacks (E4-5: the load is the plan's only
    // while the clients keep to it).
    let mut notes: Vec<String> = delays
        .iter()
        .map(|(head, ns)| {
            format!(
                "client {head}: callback->commit {} (due after {} ms)",
                distribution(ns),
                AFTER_CALLBACK.as_millis()
            )
        })
        .collect();
    for (head, refresh) in HEADS {
        let of_head: Vec<TtyFrameLine> = lines
            .iter()
            .filter(|l| l.output.as_deref() == Some(head))
            .cloned()
            .collect();
        let ab = HeadAb::of(head, &of_head, &sections, refresh);
        notes.push(ab.on.line(head, Setting::On));
        notes.push(ab.off.line(head, Setting::Off));
        notes.push(format!(
            "gpu {head}: kokeWM's commit->GPU done seen on {}, off {} (t_gpu_done; J-2201)",
            gpu_waits(&of_head, &sections, Setting::On),
            gpu_waits(&of_head, &sections, Setting::Off)
        ));
        notes.push(format!(
            "stats {head}: a client commit's latency on {:.1} % of the flips due with the \
             prediction on, {:.1} % off (MIN_COMMIT_SHARE {:.0} %)",
            ab.on.commit_share() * 100.0,
            ab.off.commit_share() * 100.0,
            MIN_COMMIT_SHARE * 100.0
        ));
        if let Some(why) = ab.too_few_samples() {
            verdicts.push(Verdict {
                passed: false,
                text: why,
            });
        }
        verdicts.extend(ab.verdicts());
        let client = |setting| ClientHalf::of(&commits, head, &sections, setting);
        let (on, off) = (client(Setting::On), client(Setting::Off));
        notes.push(format!(
            "client {head}: commit->shown on {}, off {} (wp_presentation)",
            distribution(&on.shown),
            distribution(&off.shown)
        ));
        verdicts.push(on.verdict(head, Setting::On, ab.on.flips));
        verdicts.push(off.verdict(head, Setting::Off, ab.off.flips));
        verdicts.extend(latency_verdicts(
            head,
            "the client's commit->shown",
            ab.refresh_ns,
            &on.shown,
            &off.shown,
        ));
        verdicts.push(switch_took(head, &of_head, &sections));
    }
    let failed: Vec<&Verdict> = verdicts.iter().filter(|v| !v.passed).collect();
    let mut text = format!(
        "{}\nwarm-up {} s, 8 sections of {} s\n",
        if failed.is_empty() {
            "passed"
        } else {
            "failed"
        },
        warmup.as_secs(),
        section.as_secs()
    );
    for v in &verdicts {
        text += &format!("{} {}\n", if v.passed { "ok  " } else { "FAIL" }, v.text);
    }
    for note in &notes {
        text += &format!("note {note}\n");
    }
    artifacts.write("verdict.txt", text.as_bytes());
    assert!(
        failed.is_empty(),
        "the scheduler's A/B failed: {failed:#?}; see {}",
        artifacts.dir().display()
    );
}

/// kokeWM's commit to the GPU's completion it saw (`t_gpu_done=`; J-2201) of the submitted
/// frames of `lines` in the sections of `setting` after their first 2 s: the GPU's time with
/// the wait of each submission in the queue, which the estimate counts. Its distribution and
/// largest, `-` without any.
fn gpu_waits(lines: &[TtyFrameLine], sections: &[Section], setting: Setting) -> String {
    let waits: Vec<i64> = sections
        .iter()
        .filter(|s| s.setting == setting)
        .flat_map(|s| {
            let measured = s.from + i128::from(EDGE_NS)..s.to;
            lines.iter().filter(move |l| {
                l.frame.outcome == Outcome::Submitted
                    && measured.contains(&i128::from(l.frame.t_render))
            })
        })
        .filter_map(|l| {
            let wait = l.flip.t_gpu_done?.checked_sub(l.frame.t_commit?)?;
            i64::try_from(wait).ok()
        })
        .collect();
    match waits.iter().max() {
        Some(&max) => format!("{} max {} ms", distribution(&waits), ms(max)),
        None => "-".to_owned(),
    }
}

/// 2.1 の 8 needs the switch to have taken in each section (J-2022; T2's key takes on each
/// reload, J-2021), from its submitted frames after its first 2 s: an on section planned
/// some start and started none at once for `disabled`; an off section started every planned
/// frame at once for it (`start_reason=disabled`), and [`OFF_PLANNED_SHARE`] of its frames
/// were planned. The text counts each section's frames.
fn switch_took(head: &str, lines: &[TtyFrameLine], sections: &[Section]) -> Verdict {
    let mut took = !sections.is_empty();
    let mut counts = Vec::new();
    let mut least_off = f64::INFINITY;
    for (n, s) in sections.iter().enumerate() {
        let measured = s.from + i128::from(EDGE_NS)..s.to;
        let submitted: Vec<&TtyFrameLine> = lines
            .iter()
            .filter(|l| {
                l.frame.outcome == Outcome::Submitted
                    && measured.contains(&i128::from(l.frame.t_render))
            })
            .collect();
        let reasons: Vec<&str> = submitted
            .iter()
            .filter_map(|l| l.flip.plan.map(|plan| plan.start_reason))
            .collect();
        let with = |reason: &str| reasons.iter().filter(|&&r| r == reason).count();
        let (planned, disabled) = (with("planned"), with("disabled"));
        let share = reasons.len() as f64 / submitted.len().max(1) as f64;
        if s.setting == Setting::Off {
            least_off = least_off.min(share);
        }
        let shown = match s.setting {
            Setting::On => planned > 0 && disabled == 0,
            Setting::Off => {
                !reasons.is_empty()
                    && disabled == reasons.len()
                    && reasons.len() as f64 >= OFF_PLANNED_SHARE * submitted.len() as f64
            }
        };
        took &= shown;
        counts.push(format!(
            "{n} {}: {} submitted, {} with a plan ({:.1} %), {planned} as planned, {disabled} \
             disabled{}",
            match s.setting {
                Setting::On => "on",
                Setting::Off => "off",
            },
            submitted.len(),
            reasons.len(),
            share * 100.0,
            if shown { "" } else { " (not shown)" }
        ));
    }
    Verdict {
        passed: took,
        text: format!(
            "{head}: the switch took in each section (an on section plans a start and none \
             disabled; an off section's plans all disabled, on {:.0} % of its frames at least; \
             the least off section's {}): {}",
            OFF_PLANNED_SHARE * 100.0,
            if least_off.is_finite() {
                format!("{:.1} %", least_off * 100.0)
            } else {
                "-".to_owned()
            },
            counts.join("; ")
        ),
    }
}

/// A client's commits on a head in the sections of a setting after their first 2 s, by what
/// their presentation feedback told.
#[derive(Clone, Debug, Default)]
struct ClientHalf {
    /// The presented ones' commit to shown, ns.
    shown: Vec<i64>,
    discarded: usize,
    /// Not told by the end of the run.
    pending: usize,
}

impl ClientHalf {
    fn of(commits: &[Commit], head: &str, sections: &[Section], setting: Setting) -> Self {
        let edge = i128::from(EDGE_NS);
        let mut half = Self::default();
        for c in commits.iter().filter(|c| c.head == head).filter(|c| {
            let t = i128::from(c.at);
            sections
                .iter()
                .any(|s| s.setting == setting && (s.from + edge..s.to).contains(&t))
        }) {
            match c.presentation {
                Presentation::Presented(shown) => half.shown.push(shown as i64 - c.at as i64),
                Presentation::Discarded => half.discarded += 1,
                Presentation::Pending => half.pending += 1,
            }
        }
        half
    }

    fn commits(&self) -> usize {
        self.shown.len() + self.discarded + self.pending
    }

    /// Whether its latencies stand for the setting: every commit told (a pending one could
    /// have been the slowest), at most [`DISCARD_ALLOWANCE`] of them discarded, and presented
    /// commits for [`MIN_COMMIT_SHARE`] of the `flips_due` the stats counted.
    fn verdict(&self, head: &str, setting: Setting, flips_due: usize) -> Verdict {
        let commits = self.commits();
        Verdict {
            passed: self.pending == 0
                && self.discarded as f64 <= DISCARD_ALLOWANCE * commits as f64
                && !self.shown.is_empty()
                && self.shown.len() as f64 >= MIN_COMMIT_SHARE * flips_due as f64,
            text: format!(
                "{head}: the client's feedback with the prediction {}: {} presented, {} \
                 discarded ({:.3} %), {} pending of {commits} commits, for {flips_due} flips due \
                 (presented for {:.1} %; needs none pending, at most {:.1} % discarded, \
                 presented for {:.0} % of the flips)",
                match setting {
                    Setting::On => "on",
                    Setting::Off => "off",
                },
                self.shown.len(),
                self.discarded,
                self.discarded as f64 * 100.0 / commits.max(1) as f64,
                self.pending,
                self.shown.len() as f64 * 100.0 / flips_due.max(1) as f64,
                DISCARD_ALLOWANCE * 100.0,
                MIN_COMMIT_SHARE * 100.0
            ),
        }
    }
}

/// Whether `bin` (`KOKEWM_E2E_BIN`) is a subject of the session profile, which the A/B
/// judges (m5a-plan 6.3: the build S9 runs; J-2199): a debug build's loop work, some seven
/// times the session build's, would be its verdict. Why not, if not.
fn session_subject(bin: Option<&str>) -> Result<(), String> {
    match bin {
        Some(bin) if bin.ends_with("/session/kokewm") => Ok(()),
        _ => Err(format!(
            "the scheduler's A/B judges a kokewm of the session profile, not {bin:?}: run it \
             through scripts/check-gpu.sh --tier s9, or alone with --session-subject -p kokewm \
             --run-ignored only -E 'test(=headless_scheduler::headless_scheduler_ab)'"
        )),
    }
}

/// `var`'s number, or `default` when it is unset.
fn env_number(var: &str, default: u64) -> u64 {
    std::env::var(var).map_or(default, |v| {
        v.parse()
            .unwrap_or_else(|e| panic!("{var}={v} is no number: {e}"))
    })
}

/// CLOCK_MONOTONIC in ns: kokewm's clock, which its frame lines' times are of.
fn monotonic_ns() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    u64::try_from(t.tv_sec).expect("a time after boot") * 1_000_000_000
        + u64::try_from(t.tv_nsec).expect("nanoseconds")
}

/// What became of a client's commit, by its presentation feedback.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Presentation {
    /// It showed at this time (CLOCK_MONOTONIC ns).
    Presented(u64),
    /// It was superseded before it showed.
    Discarded,
    /// kokewm had not told its feedback by the end of the run.
    Pending,
}

/// A commit of a client: its output, when it was made (CLOCK_MONOTONIC ns) and what became
/// of it.
struct Commit {
    head: &'static str,
    at: u64,
    presentation: Presentation,
}

/// When a pacing client commits: [`AFTER_CALLBACK`] after it saw a frame callback, counted
/// from the time its round trip read it (cp-m5a-3-review E4-5: not from before the round
/// trips, which would let a slow round trip commit at once); and how long after each
/// callback it saw it committed.
#[derive(Debug, Default)]
struct CommitDeadline {
    /// When the last callback was seen, while its commit waits.
    seen: Option<Instant>,
    delays: Vec<Duration>,
}

impl CommitDeadline {
    /// A frame callback was seen at `now`, its round trip done.
    fn callback_seen(&mut self, now: Instant) {
        self.seen = Some(now);
    }

    /// When the commit is due, if one waits.
    fn due(&self) -> Option<Instant> {
        self.seen.map(|seen| seen + AFTER_CALLBACK)
    }

    /// Whether the commit is due at `now`: then it is made, and how long after its
    /// callback is recorded.
    fn take(&mut self, now: Instant) -> bool {
        let Some(seen) = self
            .seen
            .filter(|_| self.due().is_some_and(|due| due <= now))
        else {
            return false;
        };
        self.seen = None;
        self.delays.push(now.saturating_duration_since(seen));
        true
    }

    /// How long after its callback each commit was made.
    fn delays(&self) -> &[Duration] {
        &self.delays
    }
}

/// How long after each callback each client committed (ns), by its output.
type CallbackDelays = Vec<(&'static str, Vec<i64>)>;

/// A client's fullscreen window on one output that draws a square again 1 ms after each
/// frame callback, and in front of it the output's load: an on-screen display that draws
/// itself again whole as soon as each of its frame callbacks comes.
struct Pacer {
    head: &'static str,
    client: TestClient,
    window: ClientToplevel,
    frame: [i32; 4],
    callbacks: usize,
    load: ClientLayerSurface,
    load_callbacks: usize,
    deadline: CommitDeadline,
    sent: Vec<(ClientFeedback, u64)>,
}

impl Pacer {
    fn start(kokewm: &Kokewm, head: &'static str) -> Self {
        let mut client = kokewm.connect();
        client.roundtrip_blocking().expect("the outputs");
        assert_eq!(
            client.presentation_clock(),
            Some(CLOCK_MONOTONIC),
            "wp_presentation's clock is CLOCK_MONOTONIC"
        );
        let window = client
            .create_toplevel_without_commit()
            .expect("the client's window");
        client
            .set_fullscreen_on(window, head)
            .expect("fullscreen on its output");
        client.commit(window).expect("the initial commit");
        while !client.is_configured(window) {
            client.roundtrip_blocking().expect("a round trip");
        }
        let configure = client.last_configure(window).expect("the configure");
        let (width, height) = configure.size;
        assert!(
            configure.fullscreen && width > 0 && height > 0,
            "the window covers {head}: {configure:?}"
        );
        client
            .ack_configure_and_attach_shm(window, ShmContents::White { width, height })
            .expect("the first frame");
        let callbacks = client.frames_done(window);
        client.request_frame(window).expect("a frame callback");
        let part = |v: i32| u32::try_from(v / LOAD_DIVISOR).expect("a positive size");
        let load = client
            .create_layer_surface(&LayerSpec::osd((part(width), part(height))).on(head))
            .expect("the load");
        while !client.is_layer_configured(load) {
            client.roundtrip_blocking().expect("a round trip");
        }
        client.ack_layer_and_attach(load).expect("the load drawn");
        let load_callbacks = client.layer_frames_done(load);
        client.request_layer_frame(load).expect("a frame callback");
        Self {
            head,
            client,
            window,
            frame: [0, 0, CLIENT_SQUARE.min(width), CLIENT_SQUARE.min(height)],
            callbacks,
            load,
            load_callbacks,
            deadline: CommitDeadline::default(),
            sent: Vec::new(),
        }
    }

    /// Reads what kokewm sent; draws the load again at once after its frame callback, and
    /// commits the window when its commit is due ([`CommitDeadline`]). Returns when the next
    /// is due.
    #[expect(
        clippy::disallowed_methods,
        reason = "the client commits at a wall-clock time after its callback; nothing is \
                  injected into kokewm"
    )]
    fn step(&mut self) -> Option<Instant> {
        self.client
            .roundtrip_blocking()
            .expect("the client's connection");
        let now = Instant::now();
        let load_callbacks = self.client.layer_frames_done(self.load);
        if load_callbacks > self.load_callbacks {
            self.load_callbacks = load_callbacks;
            self.client
                .redraw_layer(self.load)
                .expect("the load's next frame");
        }
        let callbacks = self.client.frames_done(self.window);
        if callbacks > self.callbacks {
            self.callbacks = callbacks;
            self.deadline.callback_seen(now);
        }
        if self.deadline.take(now) {
            let feedback = self
                .client
                .request_presentation_feedback(self.window)
                .expect("a presentation feedback");
            let at = monotonic_ns();
            self.client
                .redraw(self.window, self.frame)
                .expect("the next frame");
            self.sent.push((feedback, at));
        }
        self.deadline.due()
    }

    /// Reads what kokewm sent without committing; returns whether some commit's feedback is
    /// still untold.
    fn untold(&mut self) -> bool {
        self.client
            .roundtrip_blocking()
            .expect("the client's connection");
        self.client.feedback_order().len() < self.sent.len()
    }

    /// The commits made, with what became of each.
    fn commits(&mut self) -> Vec<Commit> {
        self.client.roundtrip_blocking().expect("the last feedback");
        self.sent
            .iter()
            .map(|&(feedback, at)| Commit {
                head: self.head,
                at,
                presentation: match self.client.feedback_event(feedback) {
                    Some(FeedbackEvent::Presented(p)) => Presentation::Presented(
                        u64::try_from(p.time.as_nanos()).expect("a time in u64 ns"),
                    ),
                    Some(FeedbackEvent::Discarded) => Presentation::Discarded,
                    None => Presentation::Pending,
                },
            })
            .collect()
    }
}

/// kokewm on its headless backend with the two outputs, and a pacing client on each.
struct Run<'a> {
    artifacts: &'a Artifacts,
    session: HeadlessSession,
    kokewm: Kokewm,
    pacers: Vec<Pacer>,
}

impl<'a> Run<'a> {
    fn start(artifacts: &'a Artifacts, longest: Duration) -> Self {
        let session = HeadlessSession::start();
        fs::write(config_path(&session), config(true)).expect("kokewm's configuration");
        let stats = artifacts.path("stats.log");
        let args = [
            "--backend",
            "headless",
            "--outputs",
            OUTPUTS,
            "--stats",
            stats.to_str().expect("a UTF-8 artifact path"),
        ];
        let launch = Launch {
            watchdog: longest,
            wire_log: false,
            commit_trace: false,
            validation: "off",
            ..Launch::default()
        };
        let kokewm = Kokewm::start(&session, artifacts, &args, launch);
        let pacers = HEADS
            .iter()
            .map(|&(head, _)| Pacer::start(&kokewm, head))
            .collect();
        Self {
            artifacts,
            session,
            kokewm,
            pacers,
        }
    }

    /// Has kokewm read its configuration again with the prediction `on`.
    fn set_predictive(&self, on: bool) {
        fs::write(config_path(&self.session), config(on)).expect("kokewm's configuration");
        let response = ask(&self.session, &self.kokewm, &Request::ConfigReload);
        assert!(
            matches!(response, Response::Ok(_)),
            "the reload with predictive = {on}: {response:?} (kokewm reads [scheduler] \
             predictive from m5a-plan T2 on)"
        );
    }

    /// Paces the clients for `length` of wall time.
    #[expect(
        clippy::disallowed_methods,
        reason = "the A/B runs for a length of wall time; nothing is injected into kokewm"
    )]
    fn clients_for(&mut self, length: Duration) {
        let began = Instant::now();
        while began.elapsed() < length {
            let next = self.pacers.iter_mut().filter_map(Pacer::step).min();
            // Nothing due: the round trips wait for the next callback.
            let wait = next.map_or(IDLE, |next| next.saturating_duration_since(Instant::now()));
            std::thread::sleep(wait.min(IDLE));
        }
    }

    /// Stops pacing and reads what kokewm sends until it told the feedback of every commit,
    /// for [`SETTLE`] at most: the last section's last commits show a refresh or two later.
    #[expect(
        clippy::disallowed_methods,
        reason = "the clients wait a length of wall time for kokewm's feedback"
    )]
    fn settle(&mut self) {
        let began = Instant::now();
        while began.elapsed() < SETTLE {
            let mut untold = false;
            for pacer in &mut self.pacers {
                untold |= pacer.untold();
            }
            if !untold {
                return;
            }
            std::thread::sleep(SETTLE_POLL);
        }
    }

    /// Ends kokewm (SIGTERM, exit 0) after the clients' feedback settled and returns its
    /// frame lines, the clients' commits, and how long after each callback each client
    /// committed (ns, by its output).
    fn end(mut self) -> (Vec<TtyFrameLine>, Vec<Commit>, CallbackDelays) {
        self.settle();
        let commits: Vec<Commit> = self.pacers.iter_mut().flat_map(Pacer::commits).collect();
        let delays = self
            .pacers
            .iter()
            .map(|p| {
                let ns = p.deadline.delays().iter();
                (
                    p.head,
                    ns.map(|d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
                        .collect(),
                )
            })
            .collect();
        drop(self.pacers);
        self.kokewm.signal(Signal::SIGTERM);
        self.kokewm.expect_exit(0, EXIT_TIMEOUT);
        let failures = self.kokewm.exit_check_failures();
        assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
        let text = fs::read_to_string(self.artifacts.path("stats.log")).expect("the stats");
        let lines = stats_log::parse_tty(&text).unwrap_or_else(|e| panic!("{e}"));
        (lines, commits, delays)
    }
}

fn config_path(session: &HeadlessSession) -> std::path::PathBuf {
    session
        .sandbox()
        .dir(SandboxDir::Config)
        .join("kokewm/config.toml")
}

/// kokewm's configuration with the prediction `on`.
fn config(on: bool) -> String {
    format!("{BASE_CONFIG}{STILL_ANIMATIONS}\n[scheduler]\npredictive = {on}\n")
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::{
        AFTER_CALLBACK, ClientHalf, Commit, CommitDeadline, Presentation, gpu_waits,
        session_subject, switch_took,
    };
    use crate::stats_log::{Flip, FrameLine, Outcome, Plan, Refresh, TtyFrameLine};
    use crate::tty_report::sched_ab::{EDGE_NS, Section, Setting};

    const MS: u64 = 1_000_000;
    const SECTION: u64 = 4_000 * MS;
    const WARM_UP: u64 = 1_000 * MS;

    /// A frame line at `t` with the plan's start reason `reason`, if it has a plan.
    fn line(t: u64, outcome: Outcome, reason: Option<&'static str>) -> TtyFrameLine {
        TtyFrameLine {
            frame: FrameLine {
                seq: t / MS,
                t_render: t,
                t_commit: None,
                t_frame_done: None,
                outcome,
                ack: None,
                work_at_done: None,
                in_flight: None,
                wakeups: 0,
            },
            flip: Flip {
                plan: reason.map(|start_reason| Plan {
                    target: t + 5 * MS,
                    class: "composite",
                    estimate: None,
                    start_reason,
                    start_offset: None,
                    overload: false,
                    refresh: Refresh::Fixed(7 * MS),
                }),
                ..Flip::default()
            },
            output: Some("H".to_owned()),
            instance: 0,
        }
    }

    /// The sections of `settings`, `SECTION` each after the warm-up.
    fn sections(settings: &[Setting]) -> Vec<Section> {
        settings
            .iter()
            .enumerate()
            .map(|(n, &setting)| {
                let from = i128::from(WARM_UP + n as u64 * SECTION);
                Section {
                    from,
                    to: from + i128::from(SECTION),
                    setting,
                }
            })
            .collect()
    }

    /// A submitted frame every 10 ms after a warm-up of `planned` and `disabled` frames, its
    /// plan by `reason(section, setting, frame)`; within each section's first 2 s by its
    /// reason too, or, `against` the setting, the other's reason.
    fn run(
        sections: &[Section],
        against: bool,
        reason: impl Fn(usize, Setting, u64) -> Option<&'static str>,
    ) -> Vec<TtyFrameLine> {
        let mut lines: Vec<TtyFrameLine> = (0..WARM_UP / (10 * MS))
            .map(|i| {
                let why = if i % 2 == 0 { "planned" } else { "disabled" };
                line(i * 10 * MS, Outcome::Submitted, Some(why))
            })
            .collect();
        for (n, s) in sections.iter().enumerate() {
            let from = u64::try_from(s.from).unwrap();
            let wrong = match s.setting {
                Setting::On => "disabled",
                Setting::Off => "planned",
            };
            for i in 0..EDGE_NS / (10 * MS) {
                let why = if against {
                    Some(wrong)
                } else {
                    reason(n, s.setting, i)
                };
                lines.push(line(from + i * 10 * MS, Outcome::Submitted, why));
            }
            for i in 0..(SECTION - EDGE_NS) / (10 * MS) {
                let t = from + EDGE_NS + i * 10 * MS;
                lines.push(line(t, Outcome::Submitted, reason(n, s.setting, i)));
                // A skipped attempt between, without a plan: no submitted frame.
                lines.push(line(t + 5 * MS, Outcome::Skipped, None));
            }
        }
        lines
    }

    /// J-2201's note: kokeWM's commit to the GPU's completion it saw, of a setting's submitted
    /// frames after each section's first 2 s; a frame not seen complete is left out.
    #[test]
    fn the_gpu_waits_are_those_of_a_settings_sections() {
        let sections = sections(&[Setting::On, Setting::Off]);
        let at = |t: u64, commit: u64, done: Option<u64>| {
            let mut l = line(t, Outcome::Submitted, None);
            l.frame.t_commit = Some(t + commit);
            l.flip.t_gpu_done = done.map(|d| t + commit + d);
            l
        };
        let on = WARM_UP + EDGE_NS;
        let off = WARM_UP + SECTION + EDGE_NS;
        let lines = [
            at(WARM_UP, MS, Some(9 * MS)),
            at(on, MS, Some(MS)),
            at(on + 10 * MS, MS, Some(3 * MS)),
            at(on + 20 * MS, MS, None),
            at(off, MS, Some(2 * MS)),
        ];
        assert_eq!(
            gpu_waits(&lines, &sections, Setting::On),
            "p50 3.00 p95 3.00 p99 3.00 ms max 3.00 ms"
        );
        assert_eq!(
            gpu_waits(&lines, &sections, Setting::Off),
            "p50 2.00 p95 2.00 p99 2.00 ms max 2.00 ms"
        );
        assert_eq!(gpu_waits(&lines[..1], &sections, Setting::On), "-");
    }

    /// Each on section plans some start and each off section starts every planned frame at
    /// once (`disabled`), whatever the warm-up and each section's first 2 s did.
    #[test]
    fn the_switch_takes_when_each_section_carries_its_setting() {
        let sections = sections(&[Setting::On, Setting::Off, Setting::On, Setting::Off]);
        let lines = run(&sections, true, |_, setting, i| match setting {
            Setting::On if i % 3 == 0 => Some("planned"),
            Setting::On => Some("not-later"),
            Setting::Off => Some("disabled"),
        });
        let verdict = switch_took("H", &lines, &sections);
        assert!(verdict.passed, "{verdict:?}");
        assert!(
            verdict.text.contains(
                "0 on: 200 submitted, 200 with a plan (100.0 %), 67 as planned, 0 disabled"
            ),
            "{}",
            verdict.text
        );
        assert!(
            verdict.text.contains(
                "1 off: 200 submitted, 200 with a plan (100.0 %), 0 as planned, 200 disabled"
            ),
            "{}",
            verdict.text
        );
        assert!(
            verdict.text.contains("the least off section's 100.0 %"),
            "the measure OFF_PLANNED_SHARE is calibrated by (J-2195): {}",
            verdict.text
        );
    }

    /// The switch must show in every section: an off section without a plan does not show
    /// it, though an on section planned a start.
    #[test]
    fn the_switch_fails_an_off_section_without_a_plan() {
        let two = sections(&[Setting::On, Setting::Off]);
        let lines = run(&two, false, |_, setting, i| match setting {
            Setting::On if i == 0 => Some("planned"),
            Setting::On => Some("cold"),
            Setting::Off => None,
        });
        let verdict = switch_took("H", &lines, &two);
        assert!(!verdict.passed, "{verdict:?}");
    }

    /// An on section after a reload that left the prediction off (only `disabled`) does not
    /// show the switch, though the first on section planned starts.
    #[test]
    fn the_switch_fails_an_on_section_that_stayed_off() {
        let three = sections(&[Setting::On, Setting::Off, Setting::On]);
        let lines = run(&three, false, |n, setting, _| match (n, setting) {
            (0, Setting::On) => Some("planned"),
            _ => Some("disabled"),
        });
        let verdict = switch_took("H", &lines, &three);
        assert!(!verdict.passed, "{verdict:?}");
    }

    /// An off section whose submitted frames carry a plan only every other frame does not
    /// show the switch: its frames without a plan show no setting.
    #[test]
    fn the_switch_fails_an_off_section_of_frames_half_without_a_plan() {
        let two = sections(&[Setting::On, Setting::Off]);
        let lines = run(&two, false, |_, setting, i| match setting {
            Setting::On => Some("planned"),
            Setting::Off => (i % 2 == 0).then_some("disabled"),
        });
        let verdict = switch_took("H", &lines, &two);
        assert!(!verdict.passed, "{verdict:?}");
        assert!(
            verdict.text.contains("100 with a plan (50.0 %)")
                && verdict.text.contains("the least off section's 50.0 %"),
            "{}",
            verdict.text
        );
    }

    /// The A/B runs only a subject of the session profile (check-gpu.sh's `--tier s9` or
    /// `--session-subject`), and says how to run it otherwise.
    #[test]
    fn the_ab_takes_a_session_subject_alone() {
        assert_eq!(
            session_subject(Some("/r/target/e2e-subject/session/kokewm")),
            Ok(())
        );
        for bin in [Some("/r/target/e2e-subject/debug/kokewm"), None] {
            let why = session_subject(bin).expect_err("not a session build");
            assert!(why.contains("--session-subject"), "{why}");
        }
    }

    /// A commit a millisecond in each section after its edge (`count` of them, at most 2,000),
    /// told `told(section, commit)`, after a warm-up's commit left pending.
    fn commits(
        sections: &[Section],
        count: u64,
        told: impl Fn(usize, u64) -> Presentation,
    ) -> Vec<Commit> {
        let mut commits = vec![Commit {
            head: "H",
            at: 0,
            presentation: Presentation::Pending,
        }];
        for (n, s) in sections.iter().enumerate() {
            let from = u64::try_from(s.from).unwrap() + EDGE_NS;
            commits.extend((0..count).map(|i| Commit {
                head: "H",
                at: from + i * MS,
                presentation: told(n, i),
            }));
        }
        commits
    }

    /// Commit `i` of section `n` shown 5 ms after it was made.
    fn presented(n: usize, i: u64) -> Presentation {
        let at = WARM_UP + u64::try_from(n).unwrap() * SECTION + EDGE_NS + i * MS;
        Presentation::Presented(at + 5 * MS)
    }

    /// The client's commits of a setting count when each was told (none pending at the end)
    /// and few were discarded, and the presented ones are about as many as the flips due;
    /// commits outside the measured parts (the warm-up's) count for nothing.
    #[test]
    fn the_clients_feedback_must_be_told_and_presented_for_its_flips() {
        let two = sections(&[Setting::On, Setting::Off]);
        let all = commits(&two, 200, |n, i| {
            if n == 1 && i == 7 {
                Presentation::Discarded
            } else {
                presented(n, i)
            }
        });
        let off = ClientHalf::of(&all, "H", &two, Setting::Off);
        assert_eq!((off.shown.len(), off.discarded, off.pending), (199, 1, 0));
        // One discarded of 200 is over the 0.1 % allowance; one of 2000 is not.
        let verdict = off.verdict("H", Setting::Off, 200);
        assert!(!verdict.passed, "{verdict:?}");
        assert!(
            verdict.text.contains("1 discarded (0.500 %)")
                && verdict.text.contains("(presented for 99.5 %;"),
            "the measures DISCARD_ALLOWANCE and MIN_COMMIT_SHARE are calibrated by (J-2195): {}",
            verdict.text
        );
        let on = ClientHalf::of(&all, "H", &two, Setting::On);
        let verdict = on.verdict("H", Setting::On, 200);
        assert!(verdict.passed, "{verdict:?}");
        assert!(
            verdict
                .text
                .contains("200 presented, 0 discarded (0.000 %), 0 pending of 200 commits"),
            "{}",
            verdict.text
        );

        let many = commits(&two, 2_000, |n, i| {
            if i == 7 {
                Presentation::Discarded
            } else {
                presented(n, i)
            }
        });
        let off = ClientHalf::of(&many, "H", &two, Setting::Off);
        assert!(off.verdict("H", Setting::Off, 2_000).passed, "{off:?}");
        // Presented for too few of the flips due: 1,999 for 10,000 flips.
        assert!(!off.verdict("H", Setting::Off, 10_000).passed, "{off:?}");
    }

    /// A commit not told by the end of the run (pending) in a measured part fails the
    /// setting: its feedback could have been the slowest.
    #[test]
    fn a_pending_feedback_in_a_measured_part_fails_the_setting() {
        let two = sections(&[Setting::On, Setting::Off]);
        let all = commits(&two, 2_000, |n, i| {
            if n == 0 && i == 1_999 {
                Presentation::Pending
            } else {
                presented(n, i)
            }
        });
        let on = ClientHalf::of(&all, "H", &two, Setting::On);
        assert_eq!(on.pending, 1);
        let verdict = on.verdict("H", Setting::On, 2_000);
        assert!(!verdict.passed, "{verdict:?}");
        assert!(
            ClientHalf::of(&all, "H", &two, Setting::Off)
                .verdict("H", Setting::Off, 2_000)
                .passed
        );
    }

    /// cp-m5a-3-review E4-5: a client's commit is due [`AFTER_CALLBACK`] after it saw the
    /// frame callback (the time of the round trip that read it, not of its start), and each
    /// commit records how long after its callback it came.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "a point in time to count from; nothing waits"
    )]
    fn a_commit_is_due_after_the_callback_was_seen() {
        let seen = Instant::now();
        let mut deadline = CommitDeadline::default();
        assert_eq!(deadline.due(), None);

        deadline.callback_seen(seen);

        assert_eq!(deadline.due(), Some(seen + AFTER_CALLBACK));
        assert!(!deadline.take(seen + AFTER_CALLBACK / 2));
        assert!(deadline.take(seen + AFTER_CALLBACK * 3));
        assert_eq!(deadline.due(), None);
        assert!(
            !deadline.take(seen + AFTER_CALLBACK * 4),
            "one commit a callback"
        );
        assert_eq!(deadline.delays(), [AFTER_CALLBACK * 3]);
    }
}
