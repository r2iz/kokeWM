// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-010 decision 11 on a private PipeWire: a consumer that keeps every buffer of a cast, alone
//! or beside another, or that is killed with them, wakes no output; the cast goes on with new
//! ones, or ends.

use std::process::{Child, Stdio};

use super::cast::{Cast, accepts};
use super::*;
use crate::testkit::log_capture;

/// The buffers of a cast.
const ALL: usize = 4;
/// Where the consumer in a process of its own finds the cast: its PipeWire, the clients'
/// configuration and the node.
const KEEPER: [&str; 3] = [
    "KOKEWM_KEEPER_REMOTE",
    "KOKEWM_KEEPER_CONFIG",
    "KOKEWM_KEEPER_NODE",
];

impl Cast {
    /// A consumer has every buffer. The monitor shows nothing new from then on.
    #[track_caller]
    fn stalls(&mut self) {
        self.moving = true;
        let mut quiet = 0;
        self.until("every buffer is kept", |cast| {
            quiet = if cast.waits() { quiet + 1 } else { 0 };
            quiet > 20
        });
        (self.moving, self.wakes) = (false, 0);
    }

    /// The consumer in a process of its own is linked and has every buffer.
    fn keeper(&mut self) -> Killed {
        let (_, ClientConfig::File(config)) = self.address() else {
            unreachable!("it is a file");
        };
        let exe = std::env::current_exe().expect("the test binary's path");
        let test = concat!(module_path!(), "::a_consumer_that_keeps_all_for_ever");
        let test = test.split_once("::").expect("in the crate").1;
        let mut command = self.sandbox.command(exe);
        let child = command
            .args(["--exact", test, "--ignored", "--test-threads=1"])
            .env(KEEPER[0], self.sandbox.pipewire_remote())
            .env(KEEPER[1], config)
            .env(KEEPER[2], self.node.to_string())
            .stdout(Stdio::null())
            .spawn()
            .expect("the consumer's process");
        Killed(child)
    }
}

/// How often the buffers were made again, and why the casts ended, as the log says.
fn told(log: &log_capture::CapturedLog) -> (usize, Vec<String>) {
    let remade = log.lines("no buffer of a cast is free for long: they are made again");
    let ended = log.lines("a screen cast ended");
    let why = |line: &&log_capture::LoggedEvent| line.field("why").unwrap_or("").to_owned();
    (remade.len(), ended.iter().map(why).collect())
}

/// Killed with what it holds.
struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The consumer lost its buffers: it goes on with new ones, and no output is woken until then.
#[test]
fn a_consumer_that_lost_its_buffers_gets_new_ones_on_a_private_pipewire() {
    let ((), log) = log_capture::capture(|| {
        let mut cast = Cast::new("p5-lost", 1);
        cast.flows(0, 8);
        cast.readers[0].keep(ALL);
        cast.stalls();
        cast.wait(Duration::from_secs(1));
        assert_eq!(cast.wakes, 0);
        cast.flows(0, 8);
        cast.wait(Duration::from_secs(40));
        assert!(cast.runs());
    });
    assert_eq!(told(&log).0, 1);
}

/// One of two has every buffer: the other goes on with it once they are new, or, if the one keeps
/// those too, the cast ends for both. None of it wakes an output.
#[test]
fn a_consumer_beside_one_that_keeps_all_goes_on_on_a_private_pipewire() {
    for keeps_all in [false, true] {
        let ((), log) = log_capture::capture(|| {
            let mut cast = Cast::new("p5-beside", 2);
            cast.flows(0, 8);
            cast.flows(1, 8);
            cast.readers[0].keep(if keeps_all { usize::MAX } else { ALL });
            cast.stalls();
            cast.wait(Duration::from_secs(1));
            assert_eq!(cast.wakes, 0, "{keeps_all}");
            cast.flows(1, if keeps_all { 1 } else { 8 });
            if keeps_all {
                cast.stalls();
                cast.wait(Duration::from_secs(25));
                assert_eq!((cast.runs(), cast.wakes), (true, 0));
                cast.until("it ends", |cast| !cast.runs());
                assert_eq!(cast.fixture.census().count(SCREENCAST_BUFFERS), 0);
            } else {
                cast.flows(0, 8);
                assert!(cast.runs());
            }
        });
        let (remade, ended) = told(&log);
        assert_eq!(remade, 1, "{keeps_all}");
        assert_eq!(ended.len(), usize::from(keeps_all), "{ended:?}");
    }
}

/// One that hangs with every buffer takes no new ones either: the cast ends, though PipeWire
/// pauses it as it offers them.
#[test]
fn a_consumer_that_hangs_with_every_buffer_ends_its_cast_on_a_private_pipewire() {
    let ((), log) = log_capture::capture(|| {
        let mut cast = Cast::new("p5-hangs", 1);
        cast.flows(0, 8);
        cast.readers[0].keep(ALL);
        cast.stalls();
        cast.reads_every = usize::MAX;
        cast.wait(Duration::from_secs(28));
        assert_eq!((cast.runs(), cast.wakes), (true, 0));
        cast.wait(Duration::from_secs(4));
        assert!(!cast.runs());
    });
    let why = "none of its buffers was free for too long".to_owned();
    assert_eq!(told(&log), (1, vec![why]));
}

/// One that pauses for long, and one that looks for frames twice a second or less often, keep the
/// buffers they have.
#[test]
fn a_slow_or_paused_consumer_keeps_its_buffers_on_a_private_pipewire() {
    for reads_every in [60, 300] {
        let ((), log) = log_capture::capture(|| {
            let mut cast = Cast::new("p5-slow", 1);
            cast.flows(0, 8);
            cast.readers[0].set_active(false).expect("paused");
            cast.until("it paused", |cast| !cast.readers[0].streaming());
            cast.wait(Duration::from_secs(40));
            cast.readers[0].set_active(true).expect("on");
            cast.flows(0, 8);
            cast.reads_every = reads_every;
            let time = cast.flows(0, 12);
            assert!(cast.runs(), "after {time:?}");
        });
        assert_eq!(told(&log), (0, vec![]), "{reads_every}");
    }
}

/// The consumer in a process of its own, beside one here, is killed with every buffer: the one
/// here goes on.
#[test]
fn a_consumer_killed_with_every_buffer_stops_no_other_on_a_private_pipewire() {
    let ((), log) = log_capture::capture(|| {
        let mut cast = Cast::new("p5-killed", 1);
        cast.flows(0, 8);
        let keeper = cast.keeper();
        cast.stalls();
        assert!(cast.runs());
        drop(keeper);
        let time = cast.flows(0, 16);
        eprintln!("it went on after {time:?}");
        cast.wait(Duration::from_secs(40));
        assert!(cast.runs());
        cast.flows(0, 8);
    });
    eprintln!("{:?}", told(&log));
    assert!(told(&log).0 <= 1);
}

/// The other process of [`Cast::keeper`].
#[test]
#[ignore = "a consumer in a process of its own, started by another test"]
fn a_consumer_that_keeps_all_for_ever() {
    let [Some(remote), Some(config), Some(node)] = KEEPER.map(std::env::var_os) else {
        return;
    };
    let killed_with = rustix::process::Signal::KILL;
    rustix::process::set_parent_process_death_signal(Some(killed_with)).expect("it is set");
    let node: u32 = (node.to_str().and_then(|node| node.parse().ok())).expect("a node");
    let remote = PipeWireRemote::new(std::path::PathBuf::from(remote)).expect("a remote");
    let connection =
        PipeWire::connect(&remote, &ClientConfig::File(config.into())).expect("a connection");
    let mut reader =
        Reader::new(&connection, "kokewm-test-keeper", &accepts(), false).expect("a reader");
    reader.keep(usize::MAX);
    let mut linked = false;
    for _ in 0..TIMEOUT.as_millis() {
        connection.dispatch().expect("its dispatch");
        if !linked && reader.node().is_some() && reader.knows_port_of(node) {
            reader.link(node).expect("a link");
            linked = true;
        }
        thread::sleep(Duration::from_millis(1));
    }
}
