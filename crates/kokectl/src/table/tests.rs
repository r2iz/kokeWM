// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: kokectl's command table (m6-plan I3): each command's synopsis and shape, what may come
//! next while one is typed, and the synopsis of `help`.

use super::{COMMANDS, Next, Value, find, first_words, topic, usage};

fn words(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

#[test]
fn every_example_has_the_shape_of_its_command_alone() {
    for spec in COMMANDS {
        let example = words(spec.example);
        assert!(spec.matches(&example), "{}", spec.example);
        let shaped: Vec<_> = COMMANDS.iter().filter(|s| s.matches(&example)).collect();
        assert_eq!(shaped, [spec], "{}", spec.example);
    }
}

#[test]
fn the_synopsis_shows_words_values_tails_and_flags() {
    let synopses: Vec<String> = COMMANDS.iter().map(|spec| spec.synopsis()).collect();
    for expected in [
        "output NAME scale SCALE [--save]",
        "output NAME hdr on|off|toggle [--sdr-white N] [--peak N] [--min N] [--save]",
        "output NAME|* power on|off",
        "output NAME vrr off|on-demand|always [--save]",
        "output NAME mirror SOURCE|off [--save]",
        "output test [NAME=SETTING[,SETTING...] ...]",
        "events [--kind KIND[,KIND...]]...",
        "debug toplevels [--focused]",
        "debug ui [WINDOW|--focused]",
        "outputs [--json]",
        "toplevel activate WINDOW|--focused [--json]",
        "toplevel maximize|minimize|fullscreen WINDOW|--focused on|off|toggle [--json]",
        "toplevel move WINDOW|--focused X Y [--output NAME] [--json]",
        "toplevel resize WINDOW|--focused WIDTH HEIGHT [--json]",
        "toplevel send WINDOW|--focused [--workspace WORKSPACE] [--output NAME] [--json]",
        "session exit [--json]",
        "effects reset [EFFECT]",
        "screenshot window [--focused] [--id WINDOW] [--no-shadow] [-o FILE|-]",
        "completions bash|zsh|fish",
        "help [COMMAND ...]",
    ] {
        assert!(
            synopses.iter().any(|s| s == expected),
            "{expected}: {synopses:#?}"
        );
    }
}

#[test]
fn what_has_no_commands_shape_matches_none() {
    for line in [
        "",
        "reboot",
        "output",
        "output DP-2",
        "output DP-2 scale",
        "output DP-2 scale 1.5 --save --save",
        "output DP-2 scale 1.5 --save=yes",
        "output DP-2 scale 1.5 extra",
        "output DP-2 hdr on --peak",
        "output DP-2 mirror",
        "output DP-2 mirror --save",
        "output status extra",
        "version --save",
        "events extra",
        "events --kind",
        "events --verbose",
        "debug ui a b",
        "debug ui --focused 0000002a.7",
        "debug ui --all",
        "debug toplevels --focused --focused",
        "agent offer 1 --window --focused",
        "toplevel activate",
        "toplevel activate --all",
        "toplevel activate --focused 0000002a.7",
        "toplevel maximize --focused",
        "toplevel move 0000002a.7 10",
        "toplevel resize 0000002a.7 10 20 --output DP-2",
        "toplevel list --json --json",
        "share",
        "share window",
        "share output --all",
        "share none --focused",
        "session",
        "session exit now",
        "effects reset zap expo",
        "completions",
        "completions bash zsh",
    ] {
        assert_eq!(find(&words(line)), None, "{line:?}");
    }
    for line in [
        "events --kind outputs --kind=focus",
        "output DP-2 hdr on --peak=600 --save --min 0",
        "output test",
        "output test DP-2=off DP-4=on",
        "debug ui",
        "debug ui --focused",
        "outputs --json",
        "toplevel activate --focused",
        "toplevel minimize 0000002a.7 on --json",
        "toplevel move --focused -10 -20.5 --output=DP-2",
        "toplevel send --focused --output DP-2 --workspace 2",
        "share window 0000002a.7",
        "share output DP-2",
        "share output --focused --json",
        "share none",
        "share status",
        "help",
        "help debug ui",
    ] {
        assert!(find(&words(line)).is_some(), "{line:?}");
    }
}

fn next(done: &str) -> Vec<Next> {
    let done = words(done);
    COMMANDS
        .iter()
        .filter_map(|spec| spec.next(&done))
        .flatten()
        .collect()
}

#[test]
fn what_may_come_next_follows_the_words_then_the_flags_and_tail() {
    let first = next("");
    for word in ["outputs", "output", "events", "debug", "effects", "help"] {
        assert!(first.contains(&Next::Word(word)), "{word}: {first:?}");
    }
    let output = next("output");
    for next in [
        Next::Value(Value::Output),
        Next::Value(Value::OutputOrAll),
        Next::Word("status"),
        Next::Word("test"),
    ] {
        assert!(output.contains(&next), "{next:?}: {output:?}");
    }
    let named = next("output DP-2");
    for word in ["scale", "hdr", "color", "power", "vrr", "mirror"] {
        assert!(named.contains(&Next::Word(word)), "{word}: {named:?}");
    }
    assert_eq!(
        next("output DP-2 hdr"),
        [Next::OneOf(&["on", "off", "toggle"])]
    );
    assert_eq!(
        next("output DP-2 hdr on --save"),
        [
            Next::Word("--sdr-white"),
            Next::Word("--peak"),
            Next::Word("--min")
        ]
    );
    assert_eq!(
        next("output DP-2 hdr on --peak"),
        [Next::Value(Value::Number("N"))]
    );
    assert_eq!(
        next("output DP-2 mirror"),
        [Next::Value(Value::MirrorSource)]
    );
    assert_eq!(next("output DP-2 mirror off"), [Next::Word("--save")]);
    assert_eq!(
        next("events --kind toplevels"),
        [Next::Word("--kind")],
        "--kind repeats"
    );
    assert_eq!(next("events --kind"), [Next::Value(Value::Kinds)]);
    assert_eq!(next("debug ui"), [Next::Value(Value::WindowOrFocused)]);
    assert_eq!(
        next("toplevel move --focused 10 20"),
        [Next::Word("--output"), Next::Word("--json")]
    );
    assert_eq!(next("debug ui 0000002a.7"), []);
    assert_eq!(
        next("output test DP-2=off"),
        [Next::Value(Value::TestChange)]
    );
    assert_eq!(next("reboot"), []);
}

#[test]
fn the_synopsis_of_help_fits_80_columns_and_tells_every_command() {
    let all: Vec<_> = COMMANDS.iter().collect();
    let text = usage(&all);
    assert!(
        text.starts_with("usage: kokectl COMMAND\ncommands:\n"),
        "{text}"
    );
    for line in text.lines() {
        assert!(line.chars().count() <= 80, "{line:?}");
    }
    // A long synopsis goes on in the next line, between two of its parts.
    let unwrapped = text.split_whitespace().collect::<Vec<_>>().join(" ");
    for spec in COMMANDS {
        assert!(unwrapped.contains(&spec.synopsis()), "{}", spec.synopsis());
    }
    assert!(text.contains("\n      [--name NAME]\n"), "{text}");
    assert!(text.ends_with("3 cannot reach kokeWM"), "{text}");
    assert!(text.contains(", 1 refused or failed, "), "{text}");
}

#[test]
fn a_topic_is_the_commands_that_start_with_its_words() {
    let synopses =
        |t: &str| -> Vec<String> { topic(&words(t)).iter().map(|s| s.synopsis()).collect() };
    assert_eq!(synopses("").len(), COMMANDS.len());
    assert_eq!(synopses("debug ui"), ["debug ui [WINDOW|--focused]"]);
    let output = synopses("output");
    assert_eq!(output.len(), 9, "{output:#?}");
    assert!(
        output.iter().all(|s| s.starts_with("output ")),
        "{output:#?}"
    );
    assert_eq!(synopses("reboot"), Vec::<String>::new());
}

#[test]
fn the_first_words_come_once_each_in_order() {
    let first = first_words();
    assert_eq!(first[..3], ["outputs", "output", "ime"]);
    assert_eq!(first.iter().filter(|w| **w == "output").count(), 1);
    assert_eq!(first.last(), Some(&"help"));
}
