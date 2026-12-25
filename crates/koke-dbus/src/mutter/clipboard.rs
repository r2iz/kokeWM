// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.gnome.Mutter.Clipboard` (ADR-042): what a remote desktop or an input capture session
//! does with the clipboard, on the session's own object. xdg-desktop-portal-gnome 51 calls
//! this interface when the user let the program have the clipboard; a remote desktop session
//! has the same calls and signals on `org.gnome.Mutter.RemoteDesktop.Session` under their
//! older names (`EnableClipboard`, …), and both signal every change.
//!
//! The session offers its own data with `SetSelection`: when a program pastes them, it is
//! asked with `SelectionTransfer(mime_type, serial)`, writes them to the fd of
//! `SelectionWrite(serial)` and says so with `SelectionWriteDone`. It hears of the
//! clipboard's owner with `SelectionOwnerChanged` and reads what that offers through the fd of
//! `SelectionRead`. Only its owner hears its signals: they tell what the clipboard holds.
//!
//! Everything but `Enable` is refused (`AccessDenied`) while the clipboard is not enabled, and
//! all of it unless the session runs (`Failed`): the backend enables a remote desktop's after
//! `Start`, and the compositor knows no session before.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedFd, Value};
use zbus::{Connection, fdo};

use super::remote_desktop::{RemoteSessionFace, caller, emitter_to};
use super::screen_cast::Props;
use super::{
    ClipboardNotice, ClipboardRequest, ClipboardUser, MutterBackend, call_error, input_capture,
    remote_desktop,
};
use crate::Reply;

/// How many types a session offers at most.
const MAX_MIME_TYPES: usize = 64;
/// How long the name of a type is at most, in bytes.
const MAX_MIME_TYPE_LEN: usize = 256;

/// A session's `Clipboard` interface.
pub(crate) struct ClipboardFace {
    user: ClipboardUser,
    clipboards: Arc<Clipboards>,
}

impl ClipboardFace {
    /// The clipboard of the session `user`, one of `clipboards`.
    pub(super) fn new(user: ClipboardUser, clipboards: Arc<Clipboards>) -> Self {
        Self { user, clipboards }
    }
}

// `spawn = false`: what the session offers last is what counts, so the calls stay in order.
#[zbus::interface(name = "org.gnome.Mutter.Clipboard", spawn = false)]
impl ClipboardFace {
    /// The session takes part in the clipboard from now on. With `mime-types` it offers its
    /// data in them at once, as `SetSelection` does.
    fn enable(&self, options: Props, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.clipboards.enable(self.user, caller(&header), &options)
    }

    /// It takes no part any more: what it offered goes.
    fn disable(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.clipboards.disable(self.user, caller(&header))
    }

    /// The session offers its data in the types of `mime-types`; without any it gives up what
    /// it offered. At most 64 types, each of at most 256 bytes.
    fn set_selection(&self, options: Props, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.clipboards.offer(self.user, caller(&header), &options)
    }

    /// The end of a pipe the data the clipboard offers in `mime_type` are read from.
    async fn selection_read(
        &self,
        mime_type: String,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedFd> {
        self.clipboards
            .read(self.user, caller(&header), mime_type)
            .await
    }

    /// Where the data `SelectionTransfer` asked for with `serial` are written.
    async fn selection_write(
        &self,
        serial: u32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedFd> {
        self.clipboards
            .write(self.user, caller(&header), serial)
            .await
    }

    /// The session wrote the data of `serial`, or could not.
    fn selection_write_done(
        &self,
        serial: u32,
        success: bool,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        self.clipboards
            .write_done(self.user, caller(&header), serial, success)
    }

    /// The clipboard has another owner: the types it offers (`mime-types`, `(as)`; without it
    /// the clipboard is empty) and whether that is the session itself (`session-is-owner`).
    #[zbus(signal)]
    async fn selection_owner_changed(
        emitter: &SignalEmitter<'_>,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    /// A program pastes what the session offers, in `mime_type`.
    #[zbus(signal)]
    async fn selection_transfer(
        emitter: &SignalEmitter<'_>,
        mime_type: &str,
        serial: u32,
    ) -> zbus::Result<()>;
}

/// The sessions that may take part in the clipboard, and what they do with it.
pub(crate) struct Clipboards {
    sessions: Mutex<BTreeMap<ClipboardUser, Session>>,
    backend: Arc<dyn MutterBackend>,
    deadline: Duration,
}

struct Session {
    /// The unique bus name that made it, the only one it answers and tells.
    owner: String,
    /// It takes part.
    enabled: bool,
}

/// Why a session may not do what it asks.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
enum Refusal {
    #[error("the session does not run")]
    Stopped,
    #[error("the session belongs to another caller")]
    Foreign,
    #[error("the clipboard is not enabled")]
    Disabled,
}

impl From<Refusal> for fdo::Error {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Stopped => Self::Failed(refusal.to_string()),
            Refusal::Foreign | Refusal::Disabled => Self::AccessDenied(refusal.to_string()),
        }
    }
}

impl Clipboards {
    /// The clipboard of `backend`, waiting `deadline` for each of its answers.
    pub(crate) fn new(backend: Arc<dyn MutterBackend>, deadline: Duration) -> Arc<Self> {
        Arc::new(Self {
            sessions: Mutex::default(),
            backend,
            deadline,
        })
    }

    /// The session `user` of `owner` runs from now on, and may take part.
    pub(super) fn admit(&self, user: ClipboardUser, owner: &str) {
        let session = Session {
            owner: owner.to_owned(),
            enabled: false,
        };
        self.sessions().insert(user, session);
    }

    /// The session `user` ended.
    pub(super) fn dismiss(&self, user: ClipboardUser) {
        self.sessions().remove(&user);
    }

    fn sessions(&self) -> MutexGuard<'_, BTreeMap<ClipboardUser, Session>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The session `user` of `caller` takes part from now on, or no more: whether it did.
    fn switch(&self, user: ClipboardUser, caller: Option<&str>, on: bool) -> Result<bool, Refusal> {
        let mut sessions = self.sessions();
        let session = sessions.get_mut(&user).ok_or(Refusal::Stopped)?;
        if caller != Some(session.owner.as_str()) {
            return Err(Refusal::Foreign);
        }
        Ok(std::mem::replace(&mut session.enabled, on))
    }

    /// Hands the compositor `request` of the session `user` of `caller`, which takes part.
    fn ask(
        &self,
        user: ClipboardUser,
        caller: Option<&str>,
        request: ClipboardRequest,
    ) -> Result<(), Refusal> {
        match self.sessions().get(&user) {
            None => return Err(Refusal::Stopped),
            Some(session) if caller != Some(session.owner.as_str()) => {
                return Err(Refusal::Foreign);
            }
            Some(session) if !session.enabled => return Err(Refusal::Disabled),
            Some(_) => {}
        }
        self.backend.clipboard(user, request);
        Ok(())
    }

    /// The fd the compositor answers `request` with, asked with where to answer.
    async fn fd(
        &self,
        user: ClipboardUser,
        caller: Option<&str>,
        request: impl FnOnce(crate::Answer<std::os::fd::OwnedFd>) -> ClipboardRequest,
    ) -> fdo::Result<OwnedFd> {
        let (answer, reply) = Reply::channel();
        self.ask(user, caller, request(answer))?;
        let fd = reply.wait(self.deadline).await.map_err(call_error)?;
        Ok(OwnedFd::from(fd))
    }

    /// Enabling twice is no error: what the second offers counts.
    pub(super) fn enable(
        &self,
        user: ClipboardUser,
        caller: Option<&str>,
        options: &Props,
    ) -> fdo::Result<()> {
        let offered = mime_types(options)?;
        if !self.switch(user, caller, true)? {
            self.ask(user, caller, ClipboardRequest::Enable)?;
        }
        match offered {
            Some(offered) => Ok(self.ask(user, caller, ClipboardRequest::Offer(offered))?),
            None => Ok(()),
        }
    }

    pub(super) fn disable(&self, user: ClipboardUser, caller: Option<&str>) -> fdo::Result<()> {
        self.ask(user, caller, ClipboardRequest::Disable)?;
        self.switch(user, caller, false)?;
        Ok(())
    }

    pub(super) fn offer(
        &self,
        user: ClipboardUser,
        caller: Option<&str>,
        options: &Props,
    ) -> fdo::Result<()> {
        let offered = mime_types(options)?.unwrap_or_default();
        Ok(self.ask(user, caller, ClipboardRequest::Offer(offered))?)
    }

    pub(super) async fn read(
        &self,
        user: ClipboardUser,
        caller: Option<&str>,
        mime_type: String,
    ) -> fdo::Result<OwnedFd> {
        let read = |answer| ClipboardRequest::Read(mime_type, answer);
        self.fd(user, caller, read).await
    }

    pub(super) async fn write(
        &self,
        user: ClipboardUser,
        caller: Option<&str>,
        serial: u32,
    ) -> fdo::Result<OwnedFd> {
        let write = |answer| ClipboardRequest::Write(serial, answer);
        self.fd(user, caller, write).await
    }

    pub(super) fn write_done(
        &self,
        user: ClipboardUser,
        caller: Option<&str>,
        serial: u32,
        success: bool,
    ) -> fdo::Result<()> {
        Ok(self.ask(user, caller, ClipboardRequest::WriteDone(serial, success))?)
    }

    /// The compositor tells the session `user` of the clipboard: it is signalled so, if it
    /// takes part.
    pub(crate) async fn told(
        &self,
        conn: &Connection,
        user: ClipboardUser,
        notice: ClipboardNotice,
    ) {
        let owner = match self.sessions().get(&user) {
            Some(session) if session.enabled => session.owner.clone(),
            _ => return,
        };
        let path = match user {
            ClipboardUser::Remote(id) => remote_desktop::path_of(id),
            ClipboardUser::Capture(id) => input_capture::path_of(id),
        };
        let older_names = matches!(user, ClipboardUser::Remote(_));
        let told = async {
            let to = emitter_to(conn, path, &owner)?;
            match &notice {
                ClipboardNotice::Owner {
                    mime_types,
                    by_session,
                } => {
                    let options = || owner_options(mime_types, *by_session);
                    ClipboardFace::selection_owner_changed(&to, options()).await?;
                    if older_names {
                        RemoteSessionFace::selection_owner_changed(&to, options()).await?;
                    }
                }
                ClipboardNotice::Transfer { mime_type, serial } => {
                    ClipboardFace::selection_transfer(&to, mime_type, *serial).await?;
                    if older_names {
                        RemoteSessionFace::selection_transfer(&to, mime_type, *serial).await?;
                    }
                }
            }
            zbus::Result::Ok(())
        };
        if let Err(e) = told.await {
            tracing::debug!(%e, "cannot tell a session of the clipboard");
        }
    }
}

/// The options of `SelectionOwnerChanged`.
fn owner_options(mime_types: &[String], by_session: bool) -> HashMap<&'static str, Value<'_>> {
    let mut options = HashMap::from([("session-is-owner", Value::from(by_session))]);
    if !mime_types.is_empty() {
        let types: Vec<&str> = mime_types.iter().map(String::as_str).collect();
        options.insert("mime-types", Value::from((types,)));
    }
    options
}

/// The types `options` offer (`mime-types`, also spelled `mime_types`: `as` or `(as)`), if
/// they name any: at most [`MAX_MIME_TYPES`], none empty or longer than
/// [`MAX_MIME_TYPE_LEN`].
fn mime_types(options: &Props) -> fdo::Result<Option<Vec<String>>> {
    let invalid = |why: &str| fdo::Error::InvalidArgs(format!("mime-types: {why}"));
    let named = options
        .get("mime-types")
        .or_else(|| options.get("mime_types"));
    let Some(value) = named else {
        return Ok(None);
    };
    let list = match &**value {
        Value::Structure(wrapped) => match wrapped.fields() {
            [list] => list,
            _ => return Err(invalid("not a list")),
        },
        list => list,
    };
    let types = list
        .try_clone()
        .and_then(Vec::<String>::try_from)
        .map_err(|_| invalid("not a list of strings"))?;
    if types.len() > MAX_MIME_TYPES {
        return Err(invalid("too many"));
    }
    if types
        .iter()
        .any(|t| t.is_empty() || t.len() > MAX_MIME_TYPE_LEN)
    {
        return Err(invalid("one is empty or too long"));
    }
    Ok(Some(types))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use zbus::zvariant::OwnedValue;

    use super::*;
    use crate::mutter::{
        CaptureId, ClipboardAsked, DisplayState, FakeAnswers, FakeMutterBackend, RemoteId,
    };

    const OWNER: Option<&str> = Some(":1.4");
    const TEXT: &str = "text/plain;charset=utf-8";

    /// A remote desktop session that started, and an input capture session.
    const USERS: [ClipboardUser; 2] = [
        ClipboardUser::Remote(RemoteId(3)),
        ClipboardUser::Capture(CaptureId(3)),
    ];

    fn desk() -> (Arc<Clipboards>, Arc<FakeMutterBackend>) {
        let backend = Arc::new(FakeMutterBackend::new(
            DisplayState::default(),
            FakeAnswers::Answer,
        ));
        let clipboards = Clipboards::new(Arc::clone(&backend) as _, Duration::from_secs(5));
        (clipboards, backend)
    }

    fn owned(value: Value<'_>) -> OwnedValue {
        OwnedValue::try_from(value).unwrap()
    }

    fn offer(key: &str, types: &[&str]) -> Props {
        [(key.to_owned(), owned(Value::from(types.to_vec())))].into()
    }

    /// The backend sends `as`; `(as)`, how the owner's types are told, and the portal's
    /// spelling of the key are taken too.
    #[test]
    fn the_types_offered_are_read_in_every_shape() {
        let types = Some(vec![TEXT.to_owned(), "image/png".to_owned()]);
        let list = [TEXT, "image/png"];
        assert_eq!(mime_types(&offer("mime-types", &list)), Ok(types.clone()));
        assert_eq!(mime_types(&offer("mime_types", &list)), Ok(types.clone()));
        let wrapped: Props = [(
            "mime-types".to_owned(),
            owned(Value::from((list.to_vec(),))),
        )]
        .into();
        assert_eq!(mime_types(&wrapped), Ok(types));
        assert_eq!(mime_types(&offer("mime-types", &[])), Ok(Some(vec![])));
        assert_eq!(mime_types(&Props::new()), Ok(None));
    }

    #[test]
    fn the_types_offered_are_bounded() {
        let many = vec!["a/b"; MAX_MIME_TYPES];
        assert!(mime_types(&offer("mime-types", &many)).is_ok());
        let too_many = vec!["a/b"; MAX_MIME_TYPES + 1];
        let long = "a".repeat(MAX_MIME_TYPE_LEN);
        assert!(mime_types(&offer("mime-types", &[&long])).is_ok());
        let too_long = "a".repeat(MAX_MIME_TYPE_LEN + 1);
        for refused in [
            offer("mime-types", &too_many),
            offer("mime-types", &[&too_long]),
            offer("mime-types", &[""]),
            [("mime-types".to_owned(), OwnedValue::from(1u32))].into(),
            [("mime-types".to_owned(), owned(Value::from((1u32, 2u32))))].into(),
        ] {
            assert!(
                matches!(mime_types(&refused), Err(fdo::Error::InvalidArgs(_))),
                "{refused:?}"
            );
        }
    }

    /// The owner's types are told as `(as)`, and an empty clipboard without them.
    #[test]
    fn the_owner_is_told_with_its_types() {
        let types = [TEXT.to_owned()];
        let options = owner_options(&types, true);
        assert_eq!(options["mime-types"].value_signature().to_string(), "(as)");
        assert_eq!(options["session-is-owner"], Value::from(true));
        let empty = owner_options(&[], false);
        assert_eq!(empty["session-is-owner"], Value::from(false));
        assert!(!empty.contains_key("mime-types"));
    }

    /// Nothing before `Enable` or after `Disable` reaches the compositor, and nothing at all
    /// unless the session runs.
    #[test]
    fn the_clipboard_is_used_between_enable_and_disable() {
        for user in USERS {
            let (clipboards, backend) = desk();
            let none = Props::new();
            assert!(matches!(
                clipboards.enable(user, OWNER, &none),
                Err(fdo::Error::Failed(_))
            ));
            clipboards.admit(user, ":1.4");
            let all_refused = || {
                let denied = |r: fdo::Result<()>| matches!(r, Err(fdo::Error::AccessDenied(_)));
                let read = async_io::block_on(clipboards.read(user, OWNER, TEXT.into()));
                let write = async_io::block_on(clipboards.write(user, OWNER, 1));
                denied(clipboards.offer(user, OWNER, &none))
                    && denied(clipboards.disable(user, OWNER))
                    && denied(clipboards.write_done(user, OWNER, 1, true))
                    && denied(read.map(drop))
                    && denied(write.map(drop))
            };
            assert!(all_refused());
            assert!(backend.clipboard_requests().is_empty());

            clipboards.enable(user, OWNER, &none).unwrap();
            let offered = offer("mime-types", &[TEXT]);
            clipboards.enable(user, OWNER, &offered).unwrap();
            clipboards.offer(user, OWNER, &none).unwrap();
            clipboards.write_done(user, OWNER, 7, false).unwrap();
            clipboards.disable(user, OWNER).unwrap();
            assert_eq!(
                backend.clipboard_requests(),
                [
                    ClipboardAsked::Enable,
                    ClipboardAsked::Offer(vec![TEXT.into()]),
                    ClipboardAsked::Offer(vec![]),
                    ClipboardAsked::WriteDone(7, false),
                    ClipboardAsked::Disable,
                ]
                .map(|asked| (user, asked))
            );
            assert!(all_refused());
            for stranger in [Some(":1.5"), None] {
                assert!(matches!(
                    clipboards.enable(user, stranger, &none),
                    Err(fdo::Error::AccessDenied(_))
                ));
            }
            clipboards.dismiss(user);
            assert!(clipboards.enable(user, OWNER, &none).is_err());
        }
    }

    /// The data are read from, and written to, the compositor's pipes.
    #[test]
    fn the_data_go_through_the_compositors_pipes() {
        let (clipboards, backend) = desk();
        let user = USERS[1];
        clipboards.admit(user, ":1.4");
        clipboards.enable(user, OWNER, &Props::new()).unwrap();

        let fd = async_io::block_on(clipboards.read(user, OWNER, TEXT.into())).unwrap();
        let (asked, end) = backend.take_clipboard_pipes().pop().expect("a pipe");
        assert_eq!(asked, ClipboardAsked::Read(TEXT.into()));
        std::fs::File::from(end).write_all(b"copied").unwrap();
        let mut got = String::new();
        std::fs::File::from(std::os::fd::OwnedFd::from(fd))
            .read_to_string(&mut got)
            .unwrap();
        assert_eq!(got, "copied");

        let fd = async_io::block_on(clipboards.write(user, OWNER, 9)).unwrap();
        let (asked, end) = backend.take_clipboard_pipes().pop().expect("a pipe");
        assert_eq!(asked, ClipboardAsked::Write(9));
        std::fs::File::from(std::os::fd::OwnedFd::from(fd))
            .write_all(b"pasted")
            .unwrap();
        got.clear();
        std::fs::File::from(end).read_to_string(&mut got).unwrap();
        assert_eq!(got, "pasted");
    }
}
