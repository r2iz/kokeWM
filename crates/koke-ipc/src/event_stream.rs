// SPDX-License-Identifier: GPL-3.0-or-later
//! The subscriber's side of the stream: its lines read back into snapshots and events, with
//! the chunks joined and `seq` checked.

use serde_json::Value;

use crate::event::{Event, Snapshot};
use crate::{ErrorCode, Response};

/// What one line of the stream told, once whole.
#[derive(Clone, Debug, PartialEq)]
pub enum Received {
    /// The state at `revision`: the first thing, and again after a lag. A snapshot in chunks is
    /// told at its last chunk, with that chunk's `seq`.
    Sync {
        /// The line's `seq`.
        seq: u64,
        /// The app's event number the snapshot was made at.
        revision: u64,
        /// The state.
        snapshot: Snapshot,
    },
    /// A change.
    Event {
        /// The line's `seq`.
        seq: u64,
        /// The change.
        event: Event,
    },
    /// The subscriber missed `lost` events; a snapshot follows.
    Lagged {
        /// The line's `seq`: `lost` more than one past the previous line's.
        seq: u64,
        /// How many events it missed.
        lost: u64,
    },
    /// An event of a newer kokeWM, by its name.
    Unknown {
        /// The line's `seq`.
        seq: u64,
        /// The event's name.
        event: String,
    },
}

/// The stream is not what kokeWM sends.
#[derive(Debug, thiserror::Error)]
pub enum StreamError {
    /// kokeWM refused the subscription.
    #[error("{code}: {message}")]
    Refused {
        /// Why, for programs.
        code: ErrorCode,
        /// Why, for people.
        message: String,
    },
    /// A line is not a line of the stream, or a known event or a snapshot has another shape.
    #[error("not a line of the event stream: {0}")]
    Malformed(String),
    /// `seq` did not rise by one, nor by a lag's count at a `lagged` line.
    #[error("seq {got} where {expected} was due")]
    Gap {
        /// The `seq` due.
        expected: u64,
        /// The `seq` read.
        got: u64,
    },
    /// A chunk is not the next one of the snapshot being joined, or another line came between
    /// its chunks.
    #[error("a snapshot's chunks are out of order: {0}")]
    Chunks(String),
}

/// The bytes of a snapshot a reader joins from its chunks by default (64 MiB): far over what
/// kokeWM sends (it keeps a snapshot within 8 MiB, m6-plan 3 の 43), so that only a stream that
/// is not kokeWM's, or a broken one, reaches it ([`StreamError::Malformed`]).
pub const SNAPSHOT_RECEIVE_MAX: usize = 64 << 20;

/// A snapshot being joined from its chunks.
#[derive(Debug)]
struct Partial {
    revision: u64,
    next_index: u64,
    data: String,
}

/// Reads the lines of a subscription, in order: each through [`push`](Self::push).
#[derive(Debug)]
pub struct EventStream {
    last_seq: Option<u64>,
    partial: Option<Partial>,
    /// The bytes a snapshot's chunks may join to.
    limit: usize,
    /// The text of the snapshot the last chunk joined, until the next line.
    joined: Option<String>,
}

impl Default for EventStream {
    fn default() -> Self {
        Self::with_snapshot_limit(SNAPSHOT_RECEIVE_MAX)
    }
}

impl EventStream {
    /// A reader whose snapshots in chunks join to at most `limit` bytes (the default is
    /// [`SNAPSHOT_RECEIVE_MAX`]): a chunk past it is [`StreamError::Malformed`].
    pub fn with_snapshot_limit(limit: usize) -> Self {
        Self {
            last_seq: None,
            partial: None,
            limit,
            joined: None,
        }
    }

    /// The JSON object of the snapshot the line just pushed completed from its chunks (its
    /// fields as kokeWM wrote them, unknown ones too), once; `None` after any other line.
    pub fn take_joined(&mut self) -> Option<String> {
        self.joined.take()
    }

    /// What `line`, the next line of the stream, tells: `None` for a chunk before the last.
    pub fn push(&mut self, line: Value) -> Result<Option<Received>, StreamError> {
        self.joined = None;
        let Value::Object(mut fields) = line else {
            return Err(malformed("not an object"));
        };
        if fields.contains_key("error") {
            return match serde_json::from_value(Value::Object(fields)) {
                Ok(Response::Error { code, message }) => {
                    Err(StreamError::Refused { code, message })
                }
                _ => Err(malformed("an answer")),
            };
        }
        let seq = take_u64(&mut fields, "seq")?;
        let lost = if fields.contains_key("lagged") {
            Some(take_u64(&mut fields, "lagged")?)
        } else {
            None
        };
        let expected = self
            .last_seq
            .map_or(Some(1), |last| last.checked_add(1))
            .and_then(|next| next.checked_add(lost.unwrap_or(0)))
            .ok_or_else(|| malformed("seq past u64"))?;
        if seq != expected {
            return Err(StreamError::Gap { expected, got: seq });
        }
        self.last_seq = Some(seq);
        let name = match fields.get("event") {
            Some(Value::String(name)) => name.clone(),
            _ if lost.is_some() => String::new(),
            _ => return Err(malformed("neither an event nor a lag")),
        };
        if name == "sync_chunk" {
            return self.chunk(seq, fields);
        }
        if self.partial.is_some() {
            return Err(StreamError::Chunks(format!(
                "line {seq} came between the chunks of a snapshot"
            )));
        }
        if let Some(lost) = lost {
            return Ok(Some(Received::Lagged { seq, lost }));
        }
        if name == "sync" {
            let revision = take_u64(&mut fields, "revision")?;
            fields.remove("event");
            let snapshot = serde_json::from_value(Value::Object(fields))
                .map_err(|e| malformed(&format!("a snapshot: {e}")))?;
            return Ok(Some(Received::Sync {
                seq,
                revision,
                snapshot,
            }));
        }
        match serde_json::from_value::<Event>(Value::Object(fields)) {
            Ok(event) => Ok(Some(Received::Event { seq, event })),
            Err(_) if !Event::NAMES.contains(&name.as_str()) => {
                Ok(Some(Received::Unknown { seq, event: name }))
            }
            Err(e) => Err(malformed(&format!("{name}: {e}"))),
        }
    }

    /// Joins chunk `seq`, and tells the snapshot at its last.
    fn chunk(
        &mut self,
        seq: u64,
        mut fields: serde_json::Map<String, Value>,
    ) -> Result<Option<Received>, StreamError> {
        let revision = take_u64(&mut fields, "revision")?;
        let index = take_u64(&mut fields, "index")?;
        let (Some(Value::Bool(last)), Some(Value::String(data))) =
            (fields.remove("last"), fields.remove("data"))
        else {
            return Err(malformed("a chunk without last or data"));
        };
        if index == 0 {
            self.partial = Some(Partial {
                revision,
                next_index: 0,
                data: String::new(),
            });
        }
        let Some(partial) = self
            .partial
            .as_mut()
            .filter(|partial| partial.revision == revision && partial.next_index == index)
        else {
            return Err(StreamError::Chunks(format!(
                "chunk {index} of revision {revision} at line {seq}"
            )));
        };
        let joined = partial
            .data
            .len()
            .checked_add(data.len())
            .filter(|&joined| joined <= self.limit)
            .ok_or_else(|| {
                malformed(&format!(
                    "a snapshot past {} bytes in its chunks",
                    self.limit
                ))
            })?;
        partial
            .data
            .try_reserve_exact(joined - partial.data.len())
            .map_err(|_| malformed(&format!("no room to join a snapshot of {joined} bytes")))?;
        partial.data.push_str(&data);
        partial.next_index += 1;
        if !last {
            return Ok(None);
        }
        let data = self
            .partial
            .take()
            .map(|partial| partial.data)
            .unwrap_or_default();
        let snapshot =
            serde_json::from_str(&data).map_err(|e| malformed(&format!("a snapshot: {e}")))?;
        self.joined = Some(data);
        Ok(Some(Received::Sync {
            seq,
            revision,
            snapshot,
        }))
    }
}

fn take_u64(fields: &mut serde_json::Map<String, Value>, name: &str) -> Result<u64, StreamError> {
    fields
        .remove(name)
        .and_then(|value| value.as_u64())
        .ok_or_else(|| malformed(&format!("no {name}")))
}

fn malformed(what: &str) -> StreamError {
    StreamError::Malformed(what.to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{EventStream, Received, StreamError};
    use crate::ErrorCode;
    use crate::event::{CaptureState, Event, Snapshot};

    fn read(lines: &[Value]) -> Result<Vec<Received>, StreamError> {
        let mut stream = EventStream::default();
        let mut received = Vec::new();
        for line in lines {
            received.extend(stream.push(line.clone())?);
        }
        Ok(received)
    }

    fn capture(sessions: u32) -> Snapshot {
        Snapshot {
            capture: Some(CaptureState {
                active: sessions > 0,
                sessions,
            }),
            ..Snapshot::default()
        }
    }

    /// The chunks of `snapshot` cut at `cut`.
    fn chunks(seq: u64, revision: u64, snapshot: &Snapshot, cut: usize) -> Vec<Value> {
        let text = serde_json::to_string(snapshot).unwrap();
        let (a, b) = text.split_at(cut);
        vec![
            json!({"seq": seq, "event": "sync_chunk", "revision": revision, "index": 0,
                "last": false, "data": a}),
            json!({"seq": seq + 1, "event": "sync_chunk", "revision": revision, "index": 1,
                "last": true, "data": b}),
        ]
    }

    #[test]
    fn the_documented_lines_read_back() {
        let received = read(&[
            json!({"seq": 1, "event": "sync", "revision": 4711,
                "capture": {"active": false, "sessions": 0}}),
            json!({"seq": 2, "event": "capture", "active": true, "sessions": 1}),
            json!({"seq": 41, "lagged": 38}),
        ])
        .unwrap();
        assert_eq!(
            received,
            [
                Received::Sync {
                    seq: 1,
                    revision: 4711,
                    snapshot: capture(0)
                },
                Received::Event {
                    seq: 2,
                    event: Event::Capture(CaptureState {
                        active: true,
                        sessions: 1
                    })
                },
                Received::Lagged { seq: 41, lost: 38 },
            ]
        );
    }

    #[test]
    fn chunks_join_into_the_snapshot_at_the_last() {
        let mut lines = vec![json!({"seq": 1, "event": "sync", "revision": 1})];
        lines.extend(chunks(2, 9, &capture(3), 7));
        let received = read(&lines).unwrap();
        assert_eq!(
            received[1],
            Received::Sync {
                seq: 3,
                revision: 9,
                snapshot: capture(3)
            }
        );
        assert_eq!(received.len(), 2);
    }

    /// CP-M6-3 G5-1: the chunks of a snapshot join within the reader's limit; one past it is
    /// malformed (a stream that is not kokeWM's), however short each line.
    #[test]
    fn a_snapshot_past_the_readers_limit_is_malformed() {
        let snapshot = capture(3);
        let text = serde_json::to_string(&snapshot).unwrap();
        let lines = chunks(1, 9, &snapshot, 7);
        let read_within = |limit| {
            let mut stream = EventStream::with_snapshot_limit(limit);
            let mut received = Vec::new();
            for line in &lines {
                received.extend(stream.push(line.clone())?);
            }
            Ok::<_, StreamError>(received)
        };
        assert_eq!(
            read_within(text.len()).unwrap(),
            [Received::Sync {
                seq: 2,
                revision: 9,
                snapshot
            }]
        );
        assert!(
            matches!(read_within(text.len() - 1), Err(StreamError::Malformed(_))),
            "a byte past the limit"
        );
        assert!(
            matches!(read_within(6), Err(StreamError::Malformed(_))),
            "the first chunk past the limit"
        );
    }

    /// CP-M6-4's H5-C1 (J-4650): what the reader holds of a snapshot it joins stays within its
    /// limit, however the chunks are cut (a doubling growth would hold twice the limit).
    #[test]
    fn the_joined_text_holds_no_more_room_than_the_limit() {
        let snapshot = capture(3);
        let text = serde_json::to_string(&snapshot).unwrap();
        for cut in [1, 7, text.len() / 2, text.len() - 2] {
            let mut stream = EventStream::with_snapshot_limit(text.len());
            for line in chunks(1, 9, &snapshot, cut) {
                stream.push(line).unwrap();
            }
            let joined = stream.take_joined().expect("the joined text");
            assert_eq!(joined, text);
            assert!(
                joined.capacity() <= text.len(),
                "cut at {cut}: room for {} bytes, the limit {}",
                joined.capacity(),
                text.len()
            );
        }
    }

    /// The text a snapshot's chunks joined is handed once, after its last chunk (G5-1: a
    /// reader that prints it holds no copy of its own while it joins).
    #[test]
    fn the_joined_text_is_handed_once_after_the_last_chunk() {
        let snapshot = capture(3);
        let text = serde_json::to_string(&snapshot).unwrap();
        let mut stream = EventStream::default();
        let lines = chunks(1, 9, &snapshot, 7);
        stream.push(lines[0].clone()).unwrap();
        assert_eq!(stream.take_joined(), None, "before the last chunk");
        stream.push(lines[1].clone()).unwrap();
        assert_eq!(stream.take_joined(), Some(text));
        assert_eq!(stream.take_joined(), None, "once");
        stream
            .push(json!({"seq": 3, "event": "capture", "active": true, "sessions": 1}))
            .unwrap();
        assert_eq!(stream.take_joined(), None);
        stream
            .push(json!({"seq": 4, "event": "sync", "revision": 10}))
            .unwrap();
        assert_eq!(stream.take_joined(), None, "a snapshot on one line");
    }

    #[test]
    fn a_new_first_chunk_drops_the_snapshot_being_joined() {
        let mut lines = chunks(1, 9, &capture(3), 7);
        lines.truncate(1);
        lines.extend(chunks(2, 10, &capture(4), 5));
        let received = read(&lines).unwrap();
        assert_eq!(
            received,
            [Received::Sync {
                seq: 3,
                revision: 10,
                snapshot: capture(4)
            }]
        );
    }

    #[test]
    fn chunks_out_of_order_or_interleaved_are_refused() {
        let mut skipped = chunks(1, 9, &capture(3), 7);
        skipped[1]["index"] = json!(2);
        let mut other_revision = chunks(1, 9, &capture(3), 7);
        other_revision[1]["revision"] = json!(8);
        let mut no_first = chunks(1, 9, &capture(3), 7);
        no_first.remove(0);
        no_first[0]["seq"] = json!(1);
        let mut between = chunks(1, 9, &capture(3), 7);
        between.insert(
            1,
            json!({"seq": 2, "event": "capture", "active": true, "sessions": 1}),
        );
        between[2]["seq"] = json!(3);
        for lines in [skipped, other_revision, no_first, between] {
            assert!(
                matches!(read(&lines), Err(StreamError::Chunks(_))),
                "{lines:?}"
            );
        }
    }

    #[test]
    fn seq_rises_by_one_but_at_a_lag_by_its_count() {
        let sync = json!({"seq": 1, "event": "sync", "revision": 1});
        assert!(read(&[sync.clone(), json!({"seq": 5, "lagged": 3})]).is_ok());
        for (line, expected, got) in [
            (
                json!({"seq": 3, "event": "capture", "active": true, "sessions": 1}),
                2,
                3,
            ),
            (json!({"seq": 5, "lagged": 2}), 4, 5),
            (
                json!({"seq": 1, "event": "capture", "active": true, "sessions": 1}),
                2,
                1,
            ),
        ] {
            assert!(matches!(read(&[sync.clone(), line]),
                    Err(StreamError::Gap { expected: e, got: g }) if e == expected && g == got),);
        }
        assert!(matches!(
            read(&[json!({"seq": 2, "event": "sync", "revision": 1})]),
            Err(StreamError::Gap {
                expected: 1,
                got: 2
            })
        ));
    }

    #[test]
    fn an_unknown_event_is_told_by_name_and_a_malformed_one_refused() {
        let sync = json!({"seq": 1, "event": "sync", "revision": 1});
        assert_eq!(
            read(&[
                sync.clone(),
                json!({"seq": 2, "event": "weather", "rain": true})
            ])
            .unwrap()[1],
            Received::Unknown {
                seq: 2,
                event: "weather".into()
            }
        );
        for line in [
            json!({"seq": 2, "event": "capture", "active": "yes"}),
            json!({"seq": 2}),
            json!({"event": "capture", "active": true, "sessions": 1}),
            json!({"seq": 2, "event": "sync"}),
            json!({"seq": 2, "event": "sync", "revision": 1, "capture": 3}),
            json!([1, 2]),
        ] {
            assert!(
                matches!(
                    read(&[sync.clone(), line.clone()]),
                    Err(StreamError::Malformed(_))
                ),
                "{line}"
            );
        }
    }

    /// CP-M6-1 C2-03: a `seq` or a lag that would overflow is malformed, not a panic nor a
    /// wrap.
    #[test]
    fn a_seq_or_a_lag_past_u64_is_malformed() {
        let lagged = json!({"seq": 1, "lagged": u64::MAX});
        assert!(
            matches!(read(&[lagged]), Err(StreamError::Malformed(_))),
            "a lag past u64"
        );
        let last = json!({"seq": u64::MAX, "lagged": u64::MAX - 1});
        let after = json!({"seq": 0, "event": "capture", "active": true, "sessions": 1});
        assert!(
            matches!(read(&[last, after]), Err(StreamError::Malformed(_))),
            "a line after seq u64::MAX"
        );
    }

    #[test]
    fn a_refusal_is_told_as_such() {
        let refusal = json!({"error": {"code": "refused", "message": "16 subscribers"}});
        assert!(matches!(
            read(&[refusal]),
            Err(StreamError::Refused {
                code: ErrorCode::Refused,
                ..
            })
        ));
    }
}
