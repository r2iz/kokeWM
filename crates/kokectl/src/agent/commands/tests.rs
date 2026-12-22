// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: the arguments of the agent commands.

use std::ffi::OsString;

use super::{AgentCommand, Show, parse, parse_program};
use crate::shot::ShotOutput;

fn act(line: &str) -> (serde_json::Value, Show) {
    let words: Vec<_> = line.split(' ').collect();
    match parse(&words) {
        Ok(AgentCommand::Act { request, show, .. }) => (request, show),
        other => panic!("{line}: {other:?}"),
    }
}

#[test]
fn options_come_anywhere_and_with_or_without_an_equals_sign() {
    let expected = act("click h --observation o-1 4 -5.5 --button right --count 2");
    for line in [
        "click h 4 -5.5 --observation=o-1 --button=right --count=2",
        "click h 4 --count 2 -5.5 --button right --observation o-1",
    ] {
        assert_eq!(act(line), expected, "{line}");
    }
    assert_eq!(
        expected.0,
        serde_json::json!({"op":"click","x":4.0,"y":-5.5,"observation":"o-1",
            "button":273,"count":2})
    );
}

#[test]
fn notches_are_whole_and_pixels_need_not_be() {
    assert_eq!(
        act("scroll h 1 2 0 -10.5").0,
        serde_json::json!({"op":"scroll_at","x":1.0,"y":2.0,"dx":0.0,"dy":-10.5})
    );
    assert_eq!(
        act("scroll h --notches 1.5 2 64 -64 --observation o").0,
        serde_json::json!({"op":"scroll_at","x":1.5,"y":2.0,"dx":64,"dy":-64,"unit":"notch",
            "observation":"o"})
    );
}

#[test]
fn a_name_reaches_the_broker_as_it_was_given() {
    let words = [
        "open",
        "--input",
        "--window",
        "1.1",
        "--name",
        "日本 語",
        "--seat",
        "existing",
    ];
    let Ok(AgentCommand::Open(open)) = parse(&words) else {
        panic!("not a command to open");
    };
    let mut broker = vec![super::BROKER];
    broker.extend(open.arguments());
    assert!(broker.contains(&"日本 語"));
    let parsed = parse(&broker);
    assert_eq!(parsed, Ok(AgentCommand::Broker(open)));
}

#[test]
fn a_wait_has_the_limits_of_what_it_is_for() {
    assert_eq!(
        act("wait h --for quiet").0,
        serde_json::json!({"op":"wait","for":"quiet","quiet_ms":400,"timeout_ms":10000})
    );
    assert_eq!(
        act("wait h --for change --since 0 --timeout-ms 30000").0,
        serde_json::json!({"op":"wait","for":"change","since":0,"timeout_ms":30000})
    );
    act("wait h --for active --timeout-ms 120000");
}

#[test]
fn an_observation_goes_to_one_place() {
    assert_eq!(
        act("observe h -o a.png --json").1,
        Show::Observation {
            to: ShotOutput::File("a.png".into()),
            json: true
        }
    );
    assert_eq!(
        act("observe h -o -").1,
        Show::Observation {
            to: ShotOutput::Stdout,
            json: false
        }
    );
}

#[test]
fn wrong_arguments_are_no_command() {
    for line in [
        "",
        "click",
        "click h",
        "click h 1",
        "click h 1 2 3",
        "click h 1 nan",
        "click h 1 2 --count 0",
        "click h 1 2 --button wheel",
        "click h 1 2 --observation",
        "click h 1 2 --observation a --observation b",
        "click h 1 2 --json",
        "scroll h 1 2 3",
        "scroll h 1 2 0 1.5 --notches",
        "scroll h 1 2 0 65 --notches",
        "scroll h 1 2 -65 0 --notches",
        "click h 1 2 --notches",
        "open --screen --desktop --name",
        "open --screen --desktop --name --input",
        "status h --name a",
        "drag h 1 2 3",
        "chord h",
        "chord h ctrl+nokey",
        "type h",
        "type h a b",
        "observe h",
        "observe h -o - --json",
        "wait h",
        "wait h --for grant",
        "wait h --for change --quiet-ms 300",
        "wait h --for quiet --since 4",
        "wait h --for quiet --timeout-ms 30001",
        "open --window 1.1",
        "open --screen",
        "open --screen --window 1.1 --desktop",
        "open --screen --desktop --seat existing",
        "open --screen --desktop --session ../k",
        "open --screen --desktop extra",
        "button h 1 2",
        "offer 0 --desktop",
        "offer 5 --desktop --access all",
    ] {
        let words: Vec<_> = line.split(' ').collect();
        assert!(parse(&words).is_err(), "{line}");
    }
}

#[test]
fn run_takes_its_options_before_the_separator_only() {
    let run = |line: &str| {
        let args: Vec<_> = line.split(' ').map(OsString::from).collect();
        parse_program(&args)
    };
    let Some(Ok(AgentCommand::Run { dotnet, argv, .. })) = run("run --dotnet -- a --dotnet --help")
    else {
        panic!("not a command to run");
    };
    assert!(dotnet);
    assert_eq!(argv, ["a", "--dotnet", "--help"]);
    for line in ["run --bind / -- a", "run a -- b", "run --session x -- a"] {
        assert!(matches!(run(line), Some(Err(_))), "{line}");
    }
    assert_eq!(run("run a"), None);
}
