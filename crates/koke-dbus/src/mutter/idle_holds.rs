// SPDX-License-Identifier: GPL-3.0-or-later
//! The programs that hold the session's idleness back over D-Bus (m3-plan P6b; judgment-log
//! 138, 145): one table of the cookies taken through either face that gives them
//! (`org.freedesktop.ScreenSaver` and `org.freedesktop.PowerManagement`'s `Inhibit`), and
//! whose they are. The compositor hears how many are held, on each change
//! ([`MutterBackend::idle_holds`]), and counts them as an idle inhibitor's visible surface
//! (`app::idle`); the faces hear whether any is held when that changes
//! (`HasInhibitChanged`, through the [`MutterHandle`] the service relays).
//!
//! - A cookie is never 0 and never one held. It is released by the connection that took it,
//!   through the face that gave it.
//! - A connection holds at most [`PER_CALLER`] cookies; all connections hold at most
//!   [`IN_ALL`], and at most [`IN_ALL`] connections are watched: an `Inhibit` past any of
//!   these bounds is refused (`LimitsExceeded`) and changes nothing.
//! - A program whose connection goes (it quit or crashed without releasing) releases its
//!   cookies: its unique name is watched from its first cookie on, once. The watch is placed
//!   before that first cookie is given: an `Inhibit` whose watch cannot be placed is refused
//!   (a WARN), and so is one whose caller has already gone.
//! - When the connection to the session bus closes, every cookie is released: nobody can
//!   release one any more.
//! - Each cookie taken and released, each program that went and the bus's closing are an
//!   INFO line naming the face by its bus name, the caller by its unique name, and the count
//!   held after it. The application and reason a caller gives (on the gtk portal's path, a
//!   sandboxed app's id) are only a DEBUG line, each cut to [`TEXT_LOGGED`] bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use zbus::message::Header;
use zbus::{Connection, fdo};

use super::{MutterBackend, MutterHandle};
use crate::Face;
use crate::caller::{Departure, NameWatch, sender_of};

/// The most cookies one connection holds at a time.
const PER_CALLER: usize = 64;
/// The most cookies all connections hold at a time, and the most connections watched (each
/// a match rule on the bus and a task here).
const IN_ALL: usize = 4096;
/// The most bytes of a caller's application or reason the log writes.
const TEXT_LOGGED: usize = 128;

/// The holds of the session's idleness, shared by the faces that give them.
pub(crate) struct IdleHolds {
    backend: Arc<dyn MutterBackend>,
    /// Told whether any is held, when that changes.
    notices: MutterHandle,
    table: Mutex<Table>,
}

/// A cookie its caller does not hold through that face.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("cookie {0} is not held by the caller through this face")]
struct NotHeld(u32);

/// A hold refused: as many are held as may be.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
enum Full {
    #[error("the caller holds {PER_CALLER} idle holds, the most one connection may")]
    Caller,
    #[error("programs hold {IN_ALL} idle holds or are watched for them, the most there may be")]
    All,
}

impl IdleHolds {
    /// The holds that tell `backend` how many there are and `notices` whether any is.
    pub(crate) fn new(backend: Arc<dyn MutterBackend>, notices: MutterHandle) -> Self {
        Self {
            backend,
            notices,
            table: Mutex::default(),
        }
    }

    /// Whether `sender` may take a cookie now, and whether its connection is first to be
    /// watched: it is marked watched from now on.
    fn admit(&self, sender: &str) -> Result<bool, Full> {
        let mut table = self.table();
        table.room_for(sender)?;
        Ok(table.watched.insert(sender.to_owned()))
    }

    /// A new cookie for `sender` through `face`, for `application`'s `reason`.
    fn take(&self, face: Face, sender: &str, application: &str, reason: &str) -> Result<u32, Full> {
        let (cookie, holds) = {
            let mut table = self.table();
            let cookie = table.add(sender, face)?;
            (cookie, table.held.len())
        };
        tracing::info!(
            face = face.bus_name(),
            cookie,
            sender,
            holds,
            "a program holds the idleness back"
        );
        tracing::debug!(
            face = face.bus_name(),
            cookie,
            application = logged(application),
            reason = logged(reason),
            "a program names its hold of the idleness"
        );
        self.tell(holds, holds == 1);
        Ok(cookie)
    }

    /// Releases `cookie`, which `sender` took through `face`.
    fn release(&self, face: Face, sender: &str, cookie: u32) -> Result<(), NotHeld> {
        let holds = {
            let mut table = self.table();
            table.remove(sender, face, cookie)?;
            table.held.len()
        };
        tracing::info!(
            face = face.bus_name(),
            cookie,
            sender,
            holds,
            "a program no longer holds the idleness back"
        );
        self.tell(holds, holds == 0);
        Ok(())
    }

    /// The call of `header` on `conn` takes a hold through `face`: its cookie. The caller's
    /// connection is watched from before its first hold on ([`Self::watch`]). Past the
    /// bounds the call is refused with `LimitsExceeded`.
    pub(crate) async fn take_by_call(
        self: &Arc<Self>,
        face: Face,
        conn: &Connection,
        header: &Header<'_>,
        application: &str,
        reason: &str,
    ) -> fdo::Result<u32> {
        let sender = sender_of(header)?;
        let refused = |full: Full| {
            tracing::debug!(%full, sender, "an idle hold is refused");
            fdo::Error::LimitsExceeded(full.to_string())
        };
        if self.admit(&sender).map_err(refused)? {
            self.watch(conn, &sender).await?;
        }
        self.take(face, &sender, application, reason)
            .map_err(refused)
    }

    /// The call of `header` releases `cookie` through `face`: `InvalidArgs` if its caller
    /// holds no such cookie through it.
    pub(crate) fn release_by_call(
        &self,
        face: Face,
        header: &Header<'_>,
        cookie: u32,
    ) -> fdo::Result<()> {
        let sender = sender_of(header)?;
        self.release(face, &sender, cookie)
            .map_err(|e| fdo::Error::InvalidArgs(e.to_string()))
    }

    /// Whether any program holds the idleness back.
    pub(crate) fn any(&self) -> bool {
        !self.table().held.is_empty()
    }

    /// `sender`'s connection went: its cookies are released, and it is watched again if it
    /// takes another (a new connection may get its name back only in theory). A caller that
    /// held none by then is not told.
    fn gone(&self, sender: &str) {
        let (released, holds) = {
            let mut table = self.table();
            (table.forget(sender), table.held.len())
        };
        if released.is_empty() {
            return;
        }
        let faces: BTreeSet<&str> = released.iter().map(|h| h.face.bus_name()).collect();
        let faces = faces.into_iter().collect::<Vec<_>>().join(" ");
        tracing::info!(
            sender,
            faces = faces.as_str(),
            released = released.len(),
            holds,
            "a program that held the idleness back went"
        );
        self.tell(holds, holds == 0);
    }

    /// `sender`'s connection cannot be watched (`e`): it is no longer marked watched, and the
    /// cookies it took meanwhile (other calls while the watch was being placed) are
    /// released, since nothing would release them once it goes.
    fn unwatchable(&self, sender: &str, e: &zbus::Error) {
        let (released, holds) = {
            let mut table = self.table();
            (table.forget(sender).len(), table.held.len())
        };
        tracing::warn!(
            %e,
            sender,
            released,
            holds,
            "cannot watch a program that would hold the idleness back: its Inhibit is refused"
        );
        if released > 0 {
            self.tell(holds, holds == 0);
        }
    }

    /// The connection to the session bus closed: every cookie is released, since nobody can
    /// release one any more, and no connection is watched. Each watch hears it: the first
    /// with cookies still held tells it.
    fn closed(&self) {
        let released = {
            let mut table = self.table();
            table.watched.clear();
            std::mem::take(&mut table.held).len()
        };
        if released == 0 {
            return;
        }
        tracing::info!(
            released,
            holds = 0,
            "the connection to the session bus closed: every idle hold is released"
        );
        self.tell(0, true);
    }

    /// Places the watch of `sender`'s connection on `conn`'s bus, then waits on `conn`'s
    /// executor: once the connection goes, its cookies are released ([`Self::gone`]), and
    /// once the connection to the bus closes, every cookie is ([`Self::closed`]). A watch
    /// that cannot be placed refuses the call (`Failed`, [`Self::unwatchable`]), as does a
    /// caller that has already gone.
    async fn watch(self: &Arc<Self>, conn: &Connection, sender: &str) -> fdo::Result<()> {
        let watch = match NameWatch::place(conn, sender).await {
            Ok(Some(watch)) => watch,
            Ok(None) => {
                self.gone(sender);
                return Err(fdo::Error::Failed("the caller has left the bus".into()));
            }
            Err(e) => {
                self.unwatchable(sender, &e);
                return Err(fdo::Error::Failed(format!(
                    "the caller's connection cannot be watched: {e}"
                )));
            }
        };
        let holds = Arc::clone(self);
        let sender = sender.to_owned();
        let wait = async move {
            match watch.departure().await {
                Departure::Left => holds.gone(&sender),
                Departure::Closed => holds.closed(),
            }
        };
        conn.executor()
            .spawn(wait, "koke-dbus idle hold watch")
            .detach();
        Ok(())
    }

    /// Tells the compositor `holds`, and the faces whether any is held when that `changed`.
    fn tell(&self, holds: usize, changed: bool) {
        self.backend.idle_holds(holds);
        if changed {
            self.notices.idle_held(holds > 0);
        }
    }

    fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `text`, a caller's own, as the log writes it: its first [`TEXT_LOGGED`] bytes at most,
/// cut where a character starts.
fn logged(text: &str) -> &str {
    &text[..text.floor_char_boundary(TEXT_LOGGED)]
}

/// The cookies held, and the callers watched.
#[derive(Debug, Default)]
struct Table {
    /// The last cookie given.
    last: u32,
    held: BTreeMap<u32, Holder>,
    /// The callers whose connections are watched (or being watched): those that took a
    /// cookie, until their connections go.
    watched: BTreeSet<String>,
}

/// Who holds a cookie.
#[derive(Debug)]
struct Holder {
    /// The unique name of the connection that took it.
    sender: String,
    /// The face that gave it.
    face: Face,
}

impl Table {
    /// Whether `sender` may hold another cookie (and be watched, if it is not).
    fn room_for(&self, sender: &str) -> Result<(), Full> {
        let unwatched = !self.watched.contains(sender);
        if self.held.len() >= IN_ALL || (unwatched && self.watched.len() >= IN_ALL) {
            return Err(Full::All);
        }
        let own = self.held.values().filter(|h| h.sender == sender).count();
        if own >= PER_CALLER {
            return Err(Full::Caller);
        }
        Ok(())
    }

    /// A new cookie for `sender` through `face`: never 0, never one held.
    fn add(&mut self, sender: &str, face: Face) -> Result<u32, Full> {
        self.room_for(sender)?;
        let mut cookie = self.last;
        loop {
            cookie = cookie.wrapping_add(1);
            if cookie != 0 && !self.held.contains_key(&cookie) {
                break;
            }
        }
        self.last = cookie;
        self.held.insert(
            cookie,
            Holder {
                sender: sender.to_owned(),
                face,
            },
        );
        Ok(cookie)
    }

    /// Releases `cookie` of `sender` through `face`.
    fn remove(&mut self, sender: &str, face: Face, cookie: u32) -> Result<(), NotHeld> {
        match self.held.get(&cookie) {
            Some(holder) if holder.sender == sender && holder.face == face => {
                self.held.remove(&cookie);
                Ok(())
            }
            _ => Err(NotHeld(cookie)),
        }
    }

    /// Releases every cookie of `sender` and stops watching it: the holders released.
    fn forget(&mut self, sender: &str) -> Vec<Holder> {
        self.watched.remove(sender);
        let (released, kept) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|(_, holder)| holder.sender == sender);
        self.held = kept;
        released.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log_capture::{Logged, capture};
    use crate::mutter::{DisplayState, FakeAnswers, FakeMutterBackend, Notice};

    fn holds() -> (
        IdleHolds,
        Arc<FakeMutterBackend>,
        async_channel::Receiver<Notice>,
    ) {
        let backend = Arc::new(FakeMutterBackend::new(
            DisplayState::default(),
            FakeAnswers::Answer,
        ));
        let (handle, notices) = MutterHandle::channel();
        let holds = IdleHolds::new(Arc::clone(&backend) as _, handle);
        (holds, backend, notices)
    }

    fn told(notices: &async_channel::Receiver<Notice>) -> Vec<Notice> {
        std::iter::from_fn(|| notices.try_recv().ok()).collect()
    }

    /// m3-plan P6b, judgment-log 138: the cookies of both faces are one count, told on each
    /// change; the faces hear only when none or some come to be held.
    #[test]
    fn both_faces_cookies_are_one_count() {
        let (holds, backend, notices) = holds();
        let saver = holds
            .take(Face::ScreenSaver, ":1.4", "firefox", "Playing video")
            .expect("a cookie");
        let power = holds
            .take(Face::PowerManagement, ":1.5", "chromium", "Playing audio")
            .expect("a cookie");
        assert!(saver != 0 && power != 0 && saver != power);
        assert!(holds.any());
        assert_eq!(holds.release(Face::ScreenSaver, ":1.4", saver), Ok(()));
        assert_eq!(holds.release(Face::PowerManagement, ":1.5", power), Ok(()));
        assert!(!holds.any());
        assert_eq!(backend.idle_holds_told(), [1, 2, 1, 0]);
        assert_eq!(
            told(&notices),
            [Notice::IdleHeld(true), Notice::IdleHeld(false)]
        );
    }

    /// A cookie is released by its own caller through its own face only, once.
    #[test]
    fn a_cookie_is_released_by_its_caller_through_its_face_once() {
        let (holds, backend, _) = holds();
        let cookie = holds
            .take(Face::PowerManagement, ":1.4", "firefox", "video")
            .expect("a cookie");
        assert_eq!(
            holds.release(Face::PowerManagement, ":1.9", cookie),
            Err(NotHeld(cookie))
        );
        assert_eq!(
            holds.release(Face::ScreenSaver, ":1.4", cookie),
            Err(NotHeld(cookie))
        );
        assert_eq!(
            holds.release(Face::PowerManagement, ":1.4", cookie + 1),
            Err(NotHeld(cookie + 1))
        );
        assert_eq!(holds.release(Face::PowerManagement, ":1.4", cookie), Ok(()));
        assert_eq!(
            holds.release(Face::PowerManagement, ":1.4", cookie),
            Err(NotHeld(cookie))
        );
        assert_eq!(
            backend.idle_holds_told(),
            [1, 0],
            "nothing told of a refusal"
        );
    }

    /// A caller whose connection went releases all its cookies, through either face; the
    /// others keep theirs.
    #[test]
    fn a_caller_that_went_releases_its_cookies() {
        let (holds, backend, notices) = holds();
        let take = |face, sender| holds.take(face, sender, "app", "video").expect("a cookie");
        take(Face::ScreenSaver, ":1.4");
        take(Face::PowerManagement, ":1.4");
        let mpv = take(Face::ScreenSaver, ":1.5");
        holds.gone(":1.4");
        assert!(holds.any(), "mpv still holds one");
        holds.gone(":1.4");
        assert_eq!(holds.release(Face::ScreenSaver, ":1.5", mpv), Ok(()));
        take(Face::ScreenSaver, ":1.6");
        holds.gone(":1.6");
        assert!(!holds.any());
        assert_eq!(backend.idle_holds_told(), [1, 2, 3, 1, 0, 1, 0]);
        assert_eq!(
            told(&notices),
            [
                Notice::IdleHeld(true),
                Notice::IdleHeld(false),
                Notice::IdleHeld(true),
                Notice::IdleHeld(false)
            ]
        );
    }

    /// W4's review (M6): a caller that went holding no cookie (it released them all, or went
    /// before its first) is not told as one that held the idleness back, nor to the
    /// compositor.
    #[test]
    fn a_caller_that_went_holding_nothing_is_not_told() {
        let (holds, backend, _) = holds();
        let cookie = holds
            .take(Face::ScreenSaver, ":1.4", "mpv", "video")
            .expect("a cookie");
        holds
            .release(Face::ScreenSaver, ":1.4", cookie)
            .expect("released");
        let ((), log) = capture(|| {
            holds.gone(":1.4");
            holds.gone(":1.9");
        });
        assert_eq!(
            line(&log, "a program that held the idleness back went").len(),
            0,
            "{log:?}"
        );
        assert_eq!(backend.idle_holds_told(), [1, 0]);
    }

    /// A caller's connection is watched once, from before its first cookie, however often
    /// it takes and releases cookies, and again once it went.
    #[test]
    fn a_callers_connection_is_watched_once() {
        let (holds, _, _) = holds();
        assert_eq!(holds.admit(":1.4"), Ok(true), "watched first");
        let first = holds
            .take(Face::ScreenSaver, ":1.4", "firefox", "video")
            .expect("a cookie");
        assert_eq!(holds.release(Face::ScreenSaver, ":1.4", first), Ok(()));
        assert_eq!(
            holds.admit(":1.4"),
            Ok(false),
            "still watched, through the other face too"
        );
        holds.gone(":1.4");
        assert_eq!(holds.admit(":1.4"), Ok(true));
    }

    /// judgment-log 145 (C7-1): a caller holds at most 64 cookies, and all callers at most
    /// 4096. A take past either is refused and changes nothing: not the table, not what the
    /// compositor and the faces are told, not the callers watched. A release, or a caller's
    /// going, makes room again.
    #[test]
    fn a_caller_past_its_holds_is_refused_and_nothing_changes() {
        let (holds, backend, notices) = holds();
        let take = |sender: &str| holds.take(Face::ScreenSaver, sender, "mpv", "video");
        let first: Vec<u32> = (0..64).map(|_| take(":1.0").expect("a cookie")).collect();
        assert_eq!(take(":1.0"), Err(Full::Caller));
        assert_eq!(holds.admit(":1.0"), Err(Full::Caller));
        assert_eq!(holds.release(Face::ScreenSaver, ":1.0", first[0]), Ok(()));
        assert!(take(":1.0").is_ok(), "room again");
        for caller in 1..64 {
            let sender = format!(":1.{caller}");
            for _ in 0..64 {
                take(&sender).expect("a cookie");
            }
        }
        let held = || holds.table().held.len();
        assert_eq!(held(), 4096);
        let told_before = backend.idle_holds_told();
        let _ = told(&notices);

        assert_eq!(take(":1.99"), Err(Full::All));
        assert_eq!(holds.admit(":1.99"), Err(Full::All));
        assert_eq!(held(), 4096);
        assert!(
            !holds.table().watched.contains(":1.99"),
            "not watched for a refused call"
        );
        assert_eq!(backend.idle_holds_told(), told_before, "nothing told");
        assert_eq!(told(&notices), []);

        holds.gone(":1.5");
        assert!(take(":1.99").is_ok(), "room again");
    }

    /// judgment-log 145 (C7-1): at most 4096 connections are watched, held or not (a caller
    /// that released its cookies is watched until it goes): a new caller past them is
    /// refused, one watched is not, and one's going makes room.
    #[test]
    fn a_new_caller_past_the_connections_watched_is_refused() {
        let (holds, _, _) = holds();
        for caller in 0..4096 {
            assert_eq!(holds.admit(&format!(":2.{caller}")), Ok(true));
        }
        assert_eq!(holds.admit(":3.0"), Err(Full::All));
        assert_eq!(holds.admit(":2.7"), Ok(false), "already watched");
        assert!(
            holds
                .take(Face::ScreenSaver, ":2.7", "mpv", "video")
                .is_ok()
        );
        holds.gone(":2.9");
        assert_eq!(holds.admit(":3.0"), Ok(true), "room again");
    }

    /// judgment-log 145 (C7-1): the application and reason a caller gives are written cut to
    /// their first 128 bytes, where a character starts; shorter ones whole. Nothing else a
    /// line writes is longer.
    #[test]
    fn a_long_application_and_reason_are_cut() {
        let (holds, _, _) = holds();
        let application = "あ".repeat(100);
        let reason = "x".repeat(4096);
        let ((), log) = capture(|| {
            holds
                .take(Face::ScreenSaver, ":1.4", &application, &reason)
                .expect("a cookie");
            holds
                .take(Face::ScreenSaver, ":1.4", "mpv", "video")
                .expect("a cookie");
        });
        let named = line(&log, "a program names its hold of the idleness");
        let cut = "あ".repeat(42);
        let written: Vec<_> = named
            .iter()
            .map(|e| (e.field("application"), e.field("reason")))
            .collect();
        assert_eq!(
            written,
            [
                (Some(cut.as_str()), Some(&reason[..128])),
                (Some("mpv"), Some("video"))
            ]
        );
        for event in &log {
            for (name, value) in &event.fields {
                assert!(value.len() <= 128, "{name}: {} bytes", value.len());
            }
        }
    }

    /// judgment-log 145 (C7-2): when the connection to the session bus closes, every cookie
    /// is released and nobody is watched any more; it is told once (each watch hears the
    /// close), with an INFO line.
    #[test]
    fn every_cookie_is_released_when_the_bus_closes() {
        let (holds, backend, notices) = holds();
        for sender in [":1.4", ":1.5"] {
            assert_eq!(holds.admit(sender), Ok(true));
            holds
                .take(Face::ScreenSaver, sender, "mpv", "video")
                .expect("a cookie");
        }
        let ((), log) = capture(|| {
            holds.closed();
            holds.closed();
        });
        assert!(!holds.any());
        assert_eq!(backend.idle_holds_told(), [1, 2, 0]);
        assert_eq!(
            told(&notices),
            [Notice::IdleHeld(true), Notice::IdleHeld(false)]
        );
        let closed = line(
            &log,
            "the connection to the session bus closed: every idle hold is released",
        );
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].level, tracing::Level::INFO);
        assert_eq!(closed[0].field("released"), Some("2"));
        assert_eq!(holds.admit(":1.4"), Ok(true), "watched again");
    }

    /// judgment-log 145 (C7-2): a caller whose connection cannot be watched is no longer
    /// marked watched, and what it took while the watch was being placed (another call of
    /// its) is released, with a WARN.
    #[test]
    fn a_caller_that_cannot_be_watched_keeps_nothing() {
        let (holds, backend, notices) = holds();
        assert_eq!(holds.admit(":1.4"), Ok(true));
        holds
            .take(Face::PowerManagement, ":1.4", "mpv", "video")
            .expect("a cookie meanwhile");
        let refused = zbus::Error::Failure("refused".into());
        let ((), log) = capture(|| holds.unwatchable(":1.4", &refused));
        assert!(!holds.any());
        assert_eq!(backend.idle_holds_told(), [1, 0]);
        assert_eq!(
            told(&notices),
            [Notice::IdleHeld(true), Notice::IdleHeld(false)]
        );
        let warned: Vec<_> = log
            .iter()
            .filter(|e| e.level == tracing::Level::WARN)
            .collect();
        assert_eq!(warned.len(), 1);
        assert_eq!(warned[0].field("released"), Some("1"));
        assert_eq!(
            holds.admit(":1.4"),
            Ok(true),
            "watched again at its next call"
        );
    }

    /// The cookies wrap around without giving 0 or one that is held.
    #[test]
    fn cookies_skip_0_and_those_held_when_they_wrap() {
        let mut table = Table {
            last: u32::MAX - 1,
            ..Table::default()
        };
        assert_eq!(table.add(":1.4", Face::ScreenSaver), Ok(u32::MAX));
        table.last = 0;
        assert_eq!(table.add(":1.4", Face::ScreenSaver), Ok(1));
        table.last = u32::MAX - 1;
        assert_eq!(
            table.add(":1.4", Face::PowerManagement),
            Ok(2),
            "past MAX and 1, which are held, and never 0"
        );
    }

    fn line<'a>(log: &'a [Logged], message: &str) -> Vec<&'a Logged> {
        log.iter().filter(|e| e.message == message).collect()
    }

    /// judgment-log 138, revised in 145 (C7-3): each cookie taken and released, and each
    /// caller that went, is an INFO line naming the face by its bus name, the caller's
    /// unique name and the count held after it, and nothing the caller wrote: the
    /// application and reason it gives (an app id on the gtk portal's path) are a DEBUG
    /// line of their own. The went line's faces are one string, which kokewm's log format
    /// quotes.
    #[test]
    fn each_hold_is_an_info_line_naming_its_face() {
        let (holds, _, _) = holds();
        let ((), log) = capture(|| {
            let take = |face, sender, application, reason| {
                holds
                    .take(face, sender, application, reason)
                    .expect("a cookie")
            };
            take(Face::ScreenSaver, ":1.5", "mpv", "video");
            let power = take(Face::PowerManagement, ":1.4", "firefox", "Playing video");
            take(Face::ScreenSaver, ":1.4", "firefox", "Playing audio");
            holds
                .release(Face::PowerManagement, ":1.4", power)
                .expect("released");
            holds.gone(":1.4");
        });
        for info in log.iter().filter(|e| e.level == tracing::Level::INFO) {
            for written in ["application", "reason", "still"] {
                assert_eq!(info.field(written), None, "{written} at INFO: {info:?}");
            }
        }
        let taken = line(&log, "a program holds the idleness back");
        let faces: Vec<_> = taken.iter().skip(1).map(|e| e.field("face")).collect();
        assert_eq!(
            faces,
            [
                Some("org.freedesktop.PowerManagement"),
                Some("org.freedesktop.ScreenSaver")
            ]
        );
        assert!(taken.iter().all(|e| e.level == tracing::Level::INFO));
        assert_eq!(taken[1].field("sender"), Some(":1.4"));
        assert_eq!(taken[2].field("holds"), Some("3"));
        let named = line(&log, "a program names its hold of the idleness");
        assert!(named.iter().all(|e| e.level == tracing::Level::DEBUG));
        let names: Vec<_> = named
            .iter()
            .map(|e| (e.field("cookie"), e.field("application"), e.field("reason")))
            .collect();
        let cookies: Vec<_> = taken.iter().map(|e| e.field("cookie")).collect();
        assert_eq!(
            names,
            [
                (cookies[0], Some("mpv"), Some("video")),
                (cookies[1], Some("firefox"), Some("Playing video")),
                (cookies[2], Some("firefox"), Some("Playing audio")),
            ]
        );
        let released = line(&log, "a program no longer holds the idleness back");
        assert_eq!(released.len(), 1);
        assert_eq!(
            released[0].field("face"),
            Some("org.freedesktop.PowerManagement")
        );
        assert_eq!(released[0].field("holds"), Some("2"));
        let went = line(&log, "a program that held the idleness back went");
        assert_eq!(went.len(), 1);
        assert_eq!(went[0].field("sender"), Some(":1.4"));
        assert_eq!(went[0].field("faces"), Some("org.freedesktop.ScreenSaver"));
        assert_eq!(
            went[0].written("faces"),
            Some("\"org.freedesktop.ScreenSaver\"")
        );
        assert_eq!(went[0].field("released"), Some("1"));
        assert_eq!(went[0].field("holds"), Some("1"), "mpv's is still held");
    }
}
