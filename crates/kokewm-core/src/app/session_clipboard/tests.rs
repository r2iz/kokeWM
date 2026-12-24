// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-042: what a remote desktop or an input capture session and the clients copy reaches the
//! other side, through pipes, and a session's end takes back what it offered.

use std::io::Write;
use std::os::fd::OwnedFd;

use koke_dbus::Reply;
use koke_dbus::mutter::{
    CaptureId, CaptureRequest, ClipboardNotice, ClipboardRequest, ClipboardUser, DeviceKinds,
    RemoteRequest,
};

use super::WAITING;
use crate::app::remote_desktop::tests::{Desk, LONG, session};
use crate::testkit::pipe::read_all;

const TEXT: &str = "text/plain;charset=utf-8";
const COPIED: &str = "copied on the desktop";
const REMOTE: &str = "copied far away";

const CAPTURE: CaptureId = CaptureId::from_raw(1);

/// Remote desktop session `n`.
fn remote(n: u64) -> ClipboardUser {
    ClipboardUser::Remote(session(n))
}

/// The input capture session of a [`desk`].
fn capture() -> ClipboardUser {
    ClipboardUser::Capture(CAPTURE)
}

/// A window that can copy, an input capture session, and remote desktop session 1; `user`,
/// one of them, with the clipboard.
fn desk(user: ClipboardUser) -> Desk {
    let mut desk = Desk::new();
    desk.app.create_data_device().unwrap();
    desk.fixture.roundtrip(&mut desk.app).unwrap();
    desk.start(1);
    let open = CaptureRequest::Open(CAPTURE, DeviceKinds::ALL);
    desk.fixture.state_mut().input_capture(open);
    desk.clipboard(user, ClipboardRequest::Enable);
    desk
}

impl Desk {
    fn clipboard(&mut self, user: ClipboardUser, request: ClipboardRequest) {
        self.fixture.state_mut().session_clipboard(user, request);
    }

    fn offer(&mut self, user: ClipboardUser) {
        self.clipboard(user, ClipboardRequest::Offer(vec![TEXT.into()]));
        self.fixture.roundtrip(&mut self.app).unwrap();
    }

    fn read(&mut self, user: ClipboardUser, mime_type: &str) -> Option<OwnedFd> {
        let (answer, reply) = Reply::channel();
        self.clipboard(user, ClipboardRequest::Read(mime_type.into(), answer));
        reply.wait_blocking(LONG).ok()
    }

    fn write(&mut self, user: ClipboardUser, serial: u32) -> Option<OwnedFd> {
        let (answer, reply) = Reply::channel();
        self.clipboard(user, ClipboardRequest::Write(serial, answer));
        reply.wait_blocking(LONG).ok()
    }

    /// The window copies [`COPIED`].
    fn copy(&mut self) {
        self.app.set_selection(TEXT, COPIED.as_bytes()).unwrap();
        self.fixture.roundtrip(&mut self.app).unwrap();
    }

    /// The window pastes: the serial `user` is asked with, and where the data come.
    fn paste(&mut self, user: ClipboardUser) -> (u32, OwnedFd) {
        self.notices.clipboards();
        let into = self.app.receive_selection(TEXT).unwrap();
        self.fixture.roundtrip(&mut self.app).unwrap();
        let asked = self.notices.clipboards();
        let [(of, ClipboardNotice::Transfer { mime_type, serial })] = &asked[..] else {
            panic!("the session is asked once: {asked:?}");
        };
        assert_eq!((*of, mime_type.as_str()), (user, TEXT));
        (*serial, into)
    }
}

fn owner(
    user: ClipboardUser,
    types: &[&str],
    by_session: bool,
) -> (ClipboardUser, ClipboardNotice) {
    let mime_types = types.iter().map(|t| (*t).to_owned()).collect();
    let owner = ClipboardNotice::Owner {
        mime_types,
        by_session,
    };
    (user, owner)
}

/// All that comes out of `fd` until its writers closed it.
fn all(fd: OwnedFd) -> String {
    read_all(fd, LONG)
}

/// A session hears what the window copied and reads it, in a type that is offered.
#[test]
fn a_session_reads_what_a_client_copied() {
    for user in [remote(1), capture()] {
        reads_what_a_client_copied(user);
    }
}

fn reads_what_a_client_copied(user: ClipboardUser) {
    let mut desk = desk(user);
    assert_eq!(desk.notices.clipboards(), [], "nothing is on the clipboard");
    assert!(desk.read(user, TEXT).is_none());
    desk.copy();
    assert_eq!(desk.notices.clipboards(), [owner(user, &[TEXT], false)]);
    assert!(desk.read(user, "image/png").is_none());

    let from = desk.read(user, TEXT).expect("a pipe");
    desk.fixture.roundtrip(&mut desk.app).unwrap();
    assert_eq!(all(from), COPIED);

    // One that comes later hears of it at once, and one without the clipboard does not.
    desk.start(2);
    desk.start(3);
    desk.clipboard(remote(2), ClipboardRequest::Enable);
    assert_eq!(
        desk.notices.clipboards(),
        [owner(remote(2), &[TEXT], false)]
    );
    assert!(desk.read(remote(3), TEXT).is_none());
}

/// A client pastes what a session offers: the session writes it into the client's pipe.
#[test]
fn a_client_pastes_what_a_session_offers() {
    for user in [remote(1), capture()] {
        pastes_what_a_session_offers(user);
    }
}

fn pastes_what_a_session_offers(user: ClipboardUser) {
    let mut desk = desk(user);
    desk.offer(user);
    assert_eq!(desk.notices.clipboards(), [owner(user, &[TEXT], true)]);
    let offered = desk.app.selection_mime_types().unwrap();
    assert_eq!(offered, [TEXT.to_owned()]);
    assert!(desk.read(user, TEXT).is_none(), "its own is no news to it");

    let deadline = |desk: &Desk| desk.fixture.state().input_deadline();
    assert_eq!(deadline(&desk), None);
    let (serial, from) = desk.paste(user);
    assert!(deadline(&desk).is_some(), "it does not wait for ever");
    assert!(
        desk.write(user, serial + 1).is_none(),
        "nobody waits for that"
    );
    let into = desk.write(user, serial).expect("the client's pipe");
    assert_eq!(deadline(&desk), None);
    assert!(desk.write(user, serial).is_none(), "it is given once");
    std::fs::File::from(into)
        .write_all(REMOTE.as_bytes())
        .unwrap();
    desk.clipboard(user, ClipboardRequest::WriteDone(serial, true));
    assert_eq!(all(from), REMOTE);

    // The window copies: the session does not own the clipboard any more.
    desk.copy();
    assert_eq!(desk.notices.clipboards(), [owner(user, &[TEXT], false)]);
}

/// One session reads what another offers, asked as a client's paste asks it.
#[test]
fn a_session_reads_what_another_offers() {
    let mut desk = desk(remote(1));
    desk.clipboard(capture(), ClipboardRequest::Enable);
    desk.offer(remote(1));
    let told = [
        owner(remote(1), &[TEXT], true),
        owner(capture(), &[TEXT], false),
    ];
    assert_eq!(desk.notices.clipboards(), told);
    let from = desk.read(capture(), TEXT).expect("a pipe");
    let asked = desk.notices.clipboards();
    let [(of, ClipboardNotice::Transfer { serial, .. })] = asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!(of, remote(1));
    assert!(
        desk.write(capture(), serial).is_none(),
        "it is asked of the other"
    );
    let into = desk.write(remote(1), serial).expect("the pipe");
    std::fs::File::from(into)
        .write_all(REMOTE.as_bytes())
        .unwrap();
    assert_eq!(all(from), REMOTE);
}

/// A paste its session does not answer comes to nothing: with a refusal, the end of the
/// session's part, of the session itself, of its patience, or of too many others.
#[test]
fn a_paste_does_not_outlive_its_session() {
    for (user, end) in [remote(1), capture()]
        .into_iter()
        .flat_map(|user| (0..5).map(move |end| (user, end)))
    {
        let mut desk = desk(user);
        desk.offer(user);
        let (serial, from) = desk.paste(user);
        match end {
            0 => desk.clipboard(user, ClipboardRequest::WriteDone(serial, false)),
            1 => desk.clipboard(user, ClipboardRequest::Disable),
            2 => {
                let state = desk.fixture.state_mut();
                match user {
                    ClipboardUser::Remote(id) => state.remote_desktop(RemoteRequest::Stop(id)),
                    ClipboardUser::Capture(id) => state.input_capture(CaptureRequest::Close(id)),
                }
            }
            3 => {
                let state = desk.fixture.state_mut();
                let due = state.input_deadline().expect("it does not wait for ever");
                let now = koke_time::Clock::now(&state.clock);
                state.expire_pastes(now);
                assert_eq!(state.input_deadline(), Some(due));
                state.expire_pastes(due);
                assert_eq!(state.input_deadline(), None);
            }
            _ => {
                let more: Vec<_> = (0..WAITING).map(|_| desk.paste(user)).collect();
                assert!(desk.write(user, more[0].0).is_some(), "the newest are kept");
            }
        }
        assert_eq!(all(from), "", "{user:?}, end {end}");
        desk.fixture.roundtrip(&mut desk.app).unwrap();
        let offered = desk.app.selection_mime_types().is_some();
        assert_eq!(offered, !matches!(end, 1 | 2), "{user:?}, end {end}");
    }
}

/// A session that is not there, or not any more, has no clipboard.
#[test]
fn a_session_that_does_not_run_takes_no_part() {
    let mut desk = desk(remote(1));
    let gone = ClipboardUser::Capture(CaptureId::from_raw(7));
    for user in [remote(7), gone] {
        desk.clipboard(user, ClipboardRequest::Enable);
        desk.offer(user);
    }
    assert_eq!(desk.notices.clipboards(), []);
    assert!(desk.app.selection_mime_types().is_none());
}

/// A session that gives its offer up leaves the others' alone.
#[test]
fn an_empty_offer_takes_back_the_sessions_own() {
    let mut desk = desk(remote(1));
    desk.copy();
    desk.notices.clipboards();
    desk.clipboard(remote(1), ClipboardRequest::Offer(Vec::new()));
    assert_eq!(desk.notices.clipboards(), [], "the client's stays");
    desk.offer(remote(1));
    desk.clipboard(remote(1), ClipboardRequest::Offer(Vec::new()));
    let told = [
        owner(remote(1), &[TEXT], true),
        owner(remote(1), &[], false),
    ];
    assert_eq!(desk.notices.clipboards(), told);
    desk.fixture.roundtrip(&mut desk.app).unwrap();
    assert!(desk.app.selection_mime_types().is_none());
}
