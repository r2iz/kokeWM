// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: `kokectl events` (m6-plan 4.7, I3): the stream's lines as kokeWM sends them, a snapshot
//! in chunks joined into one `sync` line, and how the stream ends.

use std::io::{self, ErrorKind, Write};

use koke_ipc::Value;
use koke_ipc::event::Snapshot;

use koke_ipc::EventStream;

use super::{Ended, relay, relay_through};

/// Relays `input` (whole) into lines, and how it ended.
fn relayed(input: &str) -> (Vec<String>, Ended) {
    let mut out = Vec::new();
    let ended = relay(input.as_bytes(), &mut out);
    let text = String::from_utf8(out).expect("UTF-8");
    (text.lines().map(Into::into).collect(), ended)
}

/// A chunk line of the snapshot of `revision`.
fn chunk(seq: u64, index: u64, last: bool, data: &str) -> String {
    let data = Value::String(data.into());
    format!(
        "{{\"seq\":{seq},\"event\":\"sync_chunk\",\"revision\":7,\"index\":{index},\
         \"last\":{last},\"data\":{data}}}\n"
    )
}

#[test]
fn a_snapshot_in_chunks_is_one_sync_line_and_the_rest_comes_as_sent() {
    let snapshot = r#"{"outputs":[],"toplevels":[{"id":"a.1","app_id":"foot","output":null,"state":[],"later":1}]}"#;
    let (first, rest) = snapshot.split_at(40);
    let (second, third) = rest.split_at(30);
    let event = r#"{"seq":4,"event":"toplevel_removed","id":"a.1"}"#;
    let lagged = r#"{"seq":8,"lagged":3}"#;
    let sync = r#"{"seq":9,"event":"sync","revision":12,"outputs":[]}"#;
    let input = chunk(1, 0, false, first)
        + &chunk(2, 1, false, second)
        + &chunk(3, 2, true, third)
        + event
        + "\n"
        + lagged
        + "\n"
        + sync
        + "\n";

    let (lines, ended) = relayed(&input);

    assert_eq!(ended, Ended::Closed);
    let joined = format!(
        r#"{{"seq":3,"event":"sync","revision":7,{}"#,
        &snapshot[1..]
    );
    assert_eq!(lines, [joined.as_str(), event, lagged, sync]);
    // What a reader of kokectl's lines gets: the snapshot whole, a field kokectl does not
    // know kept.
    let value: Value = serde_json::from_str(&lines[0]).expect("JSON");
    assert_eq!(value["toplevels"][0]["later"], 1);
    assert_eq!(
        (&value["seq"], &value["event"], &value["revision"]),
        (&Value::from(3), &Value::from("sync"), &Value::from(7))
    );
    let snapshot: Snapshot = serde_json::from_value(value).expect("a snapshot");
    assert_eq!(snapshot.toplevels.map(|t| t.len()), Some(1));
}

/// CP-M6-3 G5-1: a snapshot whose chunks join past the reader's limit ends the stream as
/// malformed (kokectl exits 3), though each chunk is far within a line.
#[test]
fn a_snapshot_past_the_limit_ends_the_stream() {
    let input = chunk(1, 0, false, r#"{"outputs":"#) + &chunk(2, 1, true, "[]}");
    let relayed_within = |limit| {
        let mut out = Vec::new();
        let ended = relay_through(
            EventStream::with_snapshot_limit(limit),
            input.as_bytes(),
            &mut out,
        );
        (String::from_utf8(out).expect("UTF-8"), ended)
    };
    let (lines, ended) = relayed_within(14);
    assert_eq!(
        lines,
        "{\"seq\":2,\"event\":\"sync\",\"revision\":7,\"outputs\":[]}\n"
    );
    assert_eq!(ended, Ended::Closed);
    let (lines, ended) = relayed_within(13);
    assert_eq!(lines, "");
    assert!(matches!(ended, Ended::Malformed(_)), "{ended:?}");
}

#[test]
fn an_empty_snapshot_in_one_chunk_is_a_sync_line() {
    let (lines, _) = relayed(&chunk(1, 0, true, "{}"));
    assert_eq!(lines, [r#"{"seq":1,"event":"sync","revision":7}"#]);
}

#[test]
fn a_refusal_ends_the_stream_with_its_reason() {
    let (lines, ended) =
        relayed("{\"error\":{\"code\":\"refused\",\"message\":\"16 subscribers already\"}}\n");
    assert_eq!(lines, Vec::<String>::new());
    let Ended::Refused(why) = ended else {
        panic!("{ended:?}")
    };
    assert!(
        why.contains("refused") && why.contains("16 subscribers"),
        "{why}"
    );
}

#[test]
fn what_is_not_the_stream_ends_it() {
    for input in [
        "garbage\n",
        "{\"seq\":2,\"event\":\"focus\",\"toplevel\":null,\"output\":null}\n",
        &(chunk(1, 1, true, "{}")),
        &(chunk(1, 0, false, "{\"outputs\"") + "{\"seq\":2,\"lagged\":0}\n"),
        &(chunk(1, 0, true, "{\"outputs\"")),
    ] {
        let (_, ended) = relayed(input);
        assert!(matches!(ended, Ended::Malformed(_)), "{input:?}: {ended:?}");
    }
}

#[test]
fn a_line_over_the_cap_ends_the_stream() {
    let long = "x".repeat(koke_ipc::MAX_LINE + 1);
    let (_, ended) = relayed(&long);
    assert!(matches!(ended, Ended::Malformed(_)), "{ended:?}");
}

#[test]
fn the_end_of_the_stream_is_kokewms_close_and_a_half_line_is_dropped() {
    let focus = r#"{"seq":1,"event":"sync","revision":1}"#;
    let (lines, ended) = relayed(&format!("{focus}\n{{\"seq\":2,"));
    assert_eq!(lines, [focus]);
    assert_eq!(ended, Ended::Closed);
}

/// A reader that stopped reading (`kokectl events | head -1`) ends the relay.
#[test]
fn an_output_gone_ends_the_relay() {
    struct Gone;
    impl Write for Gone {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let sync = "{\"seq\":1,\"event\":\"sync\",\"revision\":1}\n";
    assert_eq!(relay(sync.as_bytes(), Gone), Ended::OutputGone);
}

/// ADR-031 decision 40 (I4): the effects' snapshot with each output's blur, and a `blur`
/// event, come out as kokeWM sent them; a `blur` of the wrong shape ends the stream.
#[test]
fn the_outputs_blur_is_relayed_and_checked() {
    let sync = r#"{"seq":1,"event":"sync","revision":3,"effects":[],"blur":[{"output":"DP-2","state":"enabled","reason":null}]}"#;
    let blur = r#"{"seq":2,"event":"blur","outputs":[{"output":"DP-2","state":"fallback","reason":"overrun"}]}"#;
    let (lines, ended) = relayed(&format!("{sync}\n{blur}\n"));
    assert_eq!(ended, Ended::Closed);
    assert_eq!(lines, [sync, blur]);

    let wrong = r#"{"seq":2,"event":"blur","outputs":"DP-2"}"#;
    let (lines, ended) = relayed(&format!("{sync}\n{wrong}\n"));
    assert_eq!(lines, [sync]);
    assert!(matches!(ended, Ended::Malformed(_)), "{ended:?}");
}
