// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-042: what a remote desktop session and the clients copy reaches the other side,
//! through pipes, and a session's end takes back what it offered.

use std::io::{Read, Write};
use std::os::fd::OwnedFd;

use koke_dbus::Reply;
use koke_dbus::mutter::{ClipboardRequest, RemoteNotice, RemoteRequest};

use super::WAITING;
use crate::app::remote_desktop::tests::{Desk, LONG, session};

const TEXT: &str = "text/plain;charset=utf-8";
const COPIED: &str = "copied on the desktop";
const REMOTE: &str = "copied far away";

/// A window that can copy, and session 1 with the clipboard.
fn desk() -> Desk {
    let mut desk = Desk::new();
    desk.app.create_data_device().unwrap();
    desk.fixture.roundtrip(&mut desk.app).unwrap();
    desk.start(1);
    desk.clipboard(1, ClipboardRequest::Enable);
    desk
}

impl Desk {
    fn clipboard(&mut self, n: u64, request: ClipboardRequest) {
        self.ask(RemoteRequest::Clipboard(session(n), request));
    }

    fn offer(&mut self, n: u64) {
        self.clipboard(n, ClipboardRequest::Offer(vec![TEXT.into()]));
        self.fixture.roundtrip(&mut self.app).unwrap();
    }

    fn read(&mut self, n: u64, mime_type: &str) -> Option<OwnedFd> {
        let (answer, reply) = Reply::channel();
        self.clipboard(n, ClipboardRequest::Read(mime_type.into(), answer));
        reply.wait_blocking(LONG).ok()
    }

    fn write(&mut self, n: u64, serial: u32) -> Option<OwnedFd> {
        let (answer, reply) = Reply::channel();
        self.clipboard(n, ClipboardRequest::Write(serial, answer));
        reply.wait_blocking(LONG).ok()
    }

    /// The window copies [`COPIED`].
    fn copy(&mut self) {
        self.app.set_selection(TEXT, COPIED.as_bytes()).unwrap();
        self.fixture.roundtrip(&mut self.app).unwrap();
    }

    /// The window pastes: the serial session `n` is asked with, and where the data come.
    fn paste(&mut self, n: u64) -> (u32, OwnedFd) {
        self.notices.remotes();
        let into = self.app.receive_selection(TEXT).unwrap();
        self.fixture.roundtrip(&mut self.app).unwrap();
        let asked = self.notices.remotes();
        let [
            RemoteNotice::SelectionTransfer {
                id,
                mime_type,
                serial,
            },
        ] = &asked[..]
        else {
            panic!("the session is asked once: {asked:?}");
        };
        assert_eq!((*id, mime_type.as_str()), (session(n), TEXT));
        (*serial, into)
    }
}

fn owner(n: u64, types: &[&str], by_session: bool) -> RemoteNotice {
    RemoteNotice::SelectionOwner {
        id: session(n),
        mime_types: types.iter().map(|t| (*t).to_owned()).collect(),
        by_session,
    }
}

/// All that comes out of `fd` until its writers closed it.
fn all(fd: OwnedFd) -> String {
    let mut text = String::new();
    std::fs::File::from(fd).read_to_string(&mut text).unwrap();
    text
}

/// A session hears what the window copied and reads it, in a type that is offered.
#[test]
fn a_session_reads_what_a_client_copied() {
    let mut desk = desk();
    assert_eq!(desk.notices.remotes(), [], "nothing is on the clipboard");
    assert!(desk.read(1, TEXT).is_none());
    desk.copy();
    assert_eq!(desk.notices.remotes(), [owner(1, &[TEXT], false)]);
    assert!(desk.read(1, "image/png").is_none());

    let from = desk.read(1, TEXT).expect("a pipe");
    desk.fixture.roundtrip(&mut desk.app).unwrap();
    assert_eq!(all(from), COPIED);

    // One that comes later hears of it at once, and one without the clipboard does not.
    desk.start(2);
    desk.start(3);
    desk.clipboard(2, ClipboardRequest::Enable);
    assert_eq!(desk.notices.remotes(), [owner(2, &[TEXT], false)]);
    assert!(desk.read(3, TEXT).is_none());
}

/// A client pastes what a session offers: the session writes it into the client's pipe.
#[test]
fn a_client_pastes_what_a_session_offers() {
    let mut desk = desk();
    desk.offer(1);
    assert_eq!(desk.notices.remotes(), [owner(1, &[TEXT], true)]);
    let offered = desk.app.selection_mime_types().unwrap();
    assert_eq!(offered, [TEXT.to_owned()]);
    assert!(desk.read(1, TEXT).is_none(), "its own is no news to it");

    let deadline = |desk: &Desk| desk.fixture.state().input_deadline();
    assert_eq!(deadline(&desk), None);
    let (serial, from) = desk.paste(1);
    assert!(deadline(&desk).is_some(), "it does not wait for ever");
    assert!(desk.write(1, serial + 1).is_none(), "nobody waits for that");
    let into = desk.write(1, serial).expect("the client's pipe");
    assert_eq!(deadline(&desk), None);
    assert!(desk.write(1, serial).is_none(), "it is given once");
    std::fs::File::from(into)
        .write_all(REMOTE.as_bytes())
        .unwrap();
    desk.clipboard(1, ClipboardRequest::WriteDone(serial, true));
    assert_eq!(all(from), REMOTE);

    // The window copies: the session does not own the clipboard any more.
    desk.copy();
    assert_eq!(desk.notices.remotes(), [owner(1, &[TEXT], false)]);
}

/// One session reads what another offers, asked as a client's paste asks it.
#[test]
fn a_session_reads_what_another_offers() {
    let mut desk = desk();
    desk.start(2);
    desk.clipboard(2, ClipboardRequest::Enable);
    desk.offer(1);
    let told = [owner(1, &[TEXT], true), owner(2, &[TEXT], false)];
    assert_eq!(desk.notices.remotes(), told);
    let from = desk.read(2, TEXT).expect("a pipe");
    let asked = desk.notices.remotes();
    let [RemoteNotice::SelectionTransfer { id, serial, .. }] = asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!(id, session(1));
    assert!(desk.write(2, serial).is_none(), "it is asked of the other");
    let into = desk.write(1, serial).expect("the pipe");
    std::fs::File::from(into)
        .write_all(REMOTE.as_bytes())
        .unwrap();
    assert_eq!(all(from), REMOTE);
}

/// A paste its session does not answer comes to nothing: with a refusal, the end of the
/// session's part, of the session itself, or of too many others.
#[test]
fn a_paste_does_not_outlive_its_session() {
    for end in 0..4 {
        let mut desk = desk();
        desk.offer(1);
        let (serial, from) = desk.paste(1);
        match end {
            0 => desk.clipboard(1, ClipboardRequest::WriteDone(serial, false)),
            1 => desk.clipboard(1, ClipboardRequest::Disable),
            2 => desk.ask(RemoteRequest::Stop(session(1))),
            _ => {
                let more: Vec<_> = (0..WAITING).map(|_| desk.paste(1)).collect();
                assert!(desk.write(1, more[0].0).is_some(), "the newest are kept");
            }
        }
        assert_eq!(all(from), "", "end {end}");
        desk.fixture.roundtrip(&mut desk.app).unwrap();
        let offered = desk.app.selection_mime_types().is_some();
        assert_eq!(offered, end == 0 || end == 3, "end {end}");
    }
}

/// A session that gives its offer up leaves the others' alone.
#[test]
fn an_empty_offer_takes_back_the_sessions_own() {
    let mut desk = desk();
    desk.copy();
    desk.notices.remotes();
    desk.clipboard(1, ClipboardRequest::Offer(Vec::new()));
    assert_eq!(desk.notices.remotes(), [], "the client's stays");
    desk.offer(1);
    desk.clipboard(1, ClipboardRequest::Offer(Vec::new()));
    let told = [owner(1, &[TEXT], true), owner(1, &[], false)];
    assert_eq!(desk.notices.remotes(), told);
    desk.fixture.roundtrip(&mut desk.app).unwrap();
    assert!(desk.app.selection_mime_types().is_none());
}
