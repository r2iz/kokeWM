// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.gnome.Mutter.Clipboard` (ADR-042): what a remote desktop session does with the
//! clipboard, on the session's own object. xdg-desktop-portal-gnome 51 calls this interface
//! when the user let the program have the clipboard; the same calls and signals are on
//! `org.gnome.Mutter.RemoteDesktop.Session` under their older names (`EnableClipboard`, …),
//! and both signal every change.
//!
//! The session offers its own data with `SetSelection`: when a program pastes them, it is
//! asked with `SelectionTransfer(mime_type, serial)`, writes them to the fd of
//! `SelectionWrite(serial)` and says so with `SelectionWriteDone`. It hears of the
//! clipboard's owner with `SelectionOwnerChanged` and reads what that offers through the fd of
//! `SelectionRead`. Only its owner hears its signals: they tell what the clipboard holds.
//!
//! Everything but `Enable` is refused (`AccessDenied`) while the clipboard is not enabled,
//! and `Enable` before the session started (`Failed`): the backend enables it after `Start`,
//! and the compositor knows no session before.

use std::collections::HashMap;
use std::sync::Arc;

use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedFd, Value};
use zbus::{Connection, fdo};

use super::remote_desktop::{RemoteSessionFace, Remotes, caller, emitter_to, path_of, refused};
use super::screen_cast::Props;
use super::{ClipboardRequest, RemoteId, RemoteRequest};

/// How many types a session offers at most.
const MAX_MIME_TYPES: usize = 64;
/// How long the name of a type is at most, in bytes.
const MAX_MIME_TYPE_LEN: usize = 256;

/// A session's `Clipboard` interface.
pub(crate) struct ClipboardFace {
    id: RemoteId,
    remotes: Arc<Remotes>,
}

impl ClipboardFace {
    /// The clipboard of the session `id` of `remotes`.
    pub(super) fn new(id: RemoteId, remotes: Arc<Remotes>) -> Self {
        Self { id, remotes }
    }
}

// `spawn = false`: what the session offers last is what counts, so the calls stay in order.
#[zbus::interface(name = "org.gnome.Mutter.Clipboard", spawn = false)]
impl ClipboardFace {
    /// The session takes part in the clipboard from now on. With `mime-types` it offers its
    /// data in them at once, as `SetSelection` does.
    fn enable(&self, options: Props, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.remotes
            .enable_clipboard(self.id, caller(&header), &options)
    }

    /// It takes no part any more: what it offered goes.
    fn disable(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.remotes.disable_clipboard(self.id, caller(&header))
    }

    /// The session offers its data in the types of `mime-types`; without any it gives up what
    /// it offered. At most 64 types, each of at most 256 bytes.
    fn set_selection(&self, options: Props, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.remotes
            .set_selection(self.id, caller(&header), &options)
    }

    /// The end of a pipe the data the clipboard offers in `mime_type` are read from.
    async fn selection_read(
        &self,
        mime_type: String,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedFd> {
        self.remotes
            .selection_read(self.id, caller(&header), mime_type)
            .await
    }

    /// Where the data `SelectionTransfer` asked for with `serial` are written.
    async fn selection_write(
        &self,
        serial: u32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedFd> {
        self.remotes
            .selection_write(self.id, caller(&header), serial)
            .await
    }

    /// The session wrote the data of `serial`, or could not.
    fn selection_write_done(
        &self,
        serial: u32,
        success: bool,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        self.remotes
            .selection_write_done(self.id, caller(&header), serial, success)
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

/// What the calls and signals of both interfaces do.
impl Remotes {
    fn ask_clipboard(&self, id: RemoteId, request: ClipboardRequest) {
        self.ask(RemoteRequest::Clipboard(id, request));
    }

    /// Enabling twice is no error: what the second offers counts.
    pub(super) fn enable_clipboard(
        &self,
        id: RemoteId,
        caller: Option<&str>,
        options: &Props,
    ) -> fdo::Result<()> {
        self.table().check_started(id, caller).map_err(refused)?;
        let offered = mime_types(options)?;
        let enabled = self.table().set_clipboard(id, caller, true);
        if enabled.map_err(refused)? {
            self.ask_clipboard(id, ClipboardRequest::Enable);
        }
        if let Some(offered) = offered {
            self.ask_clipboard(id, ClipboardRequest::Offer(offered));
        }
        Ok(())
    }

    pub(super) fn disable_clipboard(&self, id: RemoteId, caller: Option<&str>) -> fdo::Result<()> {
        self.table().check_clipboard(id, caller).map_err(refused)?;
        let disabled = self.table().set_clipboard(id, caller, false);
        disabled.map_err(refused)?;
        self.ask_clipboard(id, ClipboardRequest::Disable);
        Ok(())
    }

    pub(super) fn set_selection(
        &self,
        id: RemoteId,
        caller: Option<&str>,
        options: &Props,
    ) -> fdo::Result<()> {
        self.table().check_clipboard(id, caller).map_err(refused)?;
        let offered = mime_types(options)?.unwrap_or_default();
        self.ask_clipboard(id, ClipboardRequest::Offer(offered));
        Ok(())
    }

    pub(super) async fn selection_read(
        &self,
        id: RemoteId,
        caller: Option<&str>,
        mime_type: String,
    ) -> fdo::Result<OwnedFd> {
        self.table().check_clipboard(id, caller).map_err(refused)?;
        let fd = self
            .answer(|answer| {
                RemoteRequest::Clipboard(id, ClipboardRequest::Read(mime_type, answer))
            })
            .await?;
        Ok(OwnedFd::from(fd))
    }

    pub(super) async fn selection_write(
        &self,
        id: RemoteId,
        caller: Option<&str>,
        serial: u32,
    ) -> fdo::Result<OwnedFd> {
        self.table().check_clipboard(id, caller).map_err(refused)?;
        let fd = self
            .answer(|answer| RemoteRequest::Clipboard(id, ClipboardRequest::Write(serial, answer)))
            .await?;
        Ok(OwnedFd::from(fd))
    }

    pub(super) fn selection_write_done(
        &self,
        id: RemoteId,
        caller: Option<&str>,
        serial: u32,
        success: bool,
    ) -> fdo::Result<()> {
        self.table().check_clipboard(id, caller).map_err(refused)?;
        self.ask_clipboard(id, ClipboardRequest::WriteDone(serial, success));
        Ok(())
    }

    /// Signals `SelectionOwnerChanged` to the session `id`, if it takes part.
    pub(super) async fn selection_owner_changed(
        &self,
        conn: &Connection,
        id: RemoteId,
        mime_types: Vec<String>,
        by_session: bool,
    ) {
        let Some(owner) = self.table().clipboard_owner(id) else {
            return;
        };
        let told = async {
            let emitter = emitter_to(conn, path_of(id), &owner)?;
            let options = || owner_options(&mime_types, by_session);
            ClipboardFace::selection_owner_changed(&emitter, options()).await?;
            RemoteSessionFace::selection_owner_changed(&emitter, options()).await
        };
        if let Err(e) = told.await {
            tracing::debug!(%e, "cannot tell a session of the clipboard's owner");
        }
    }

    /// Signals `SelectionTransfer` to the session `id`, if it takes part.
    pub(super) async fn selection_transfer(
        &self,
        conn: &Connection,
        id: RemoteId,
        mime_type: &str,
        serial: u32,
    ) {
        let Some(owner) = self.table().clipboard_owner(id) else {
            return;
        };
        let told = async {
            let emitter = emitter_to(conn, path_of(id), &owner)?;
            ClipboardFace::selection_transfer(&emitter, mime_type, serial).await?;
            RemoteSessionFace::selection_transfer(&emitter, mime_type, serial).await
        };
        if let Err(e) = told.await {
            tracing::debug!(%e, "cannot ask a session for its data");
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
    use std::time::Duration;

    use zbus::zvariant::OwnedValue;

    use super::*;
    use crate::mutter::screen_cast::Casts;
    use crate::mutter::{
        ClipboardAsked, DisplayState, FakeAnswers, FakeMutterBackend, MutterHandle, RemoteAsked,
    };

    const OWNER: Option<&str> = Some(":1.4");
    const TEXT: &str = "text/plain;charset=utf-8";

    fn desk() -> (Arc<Remotes>, Arc<FakeMutterBackend>, RemoteId) {
        let backend = Arc::new(FakeMutterBackend::new(
            DisplayState::default(),
            FakeAnswers::Answer,
        ));
        let (later, _) = MutterHandle::channel();
        let deadline = Duration::from_secs(5);
        let casts = Casts::new(Arc::clone(&backend) as _, deadline, later.clone());
        let remotes = Remotes::new(Arc::clone(&backend) as _, deadline, later, casts);
        let id = remotes.table().create(":1.4").unwrap();
        (remotes, backend, id)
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

    /// Nothing before `Enable` or after `Disable` reaches the compositor.
    #[test]
    fn the_clipboard_is_used_between_enable_and_disable() {
        let (remotes, backend, id) = desk();
        let none = Props::new();
        assert!(matches!(
            remotes.enable_clipboard(id, OWNER, &none),
            Err(fdo::Error::Failed(_))
        ));
        remotes.table().start(id);
        let all_refused = || {
            let denied = |r: fdo::Result<()>| matches!(r, Err(fdo::Error::AccessDenied(_)));
            let read = async_io::block_on(remotes.selection_read(id, OWNER, TEXT.into()));
            let write = async_io::block_on(remotes.selection_write(id, OWNER, 1));
            denied(remotes.set_selection(id, OWNER, &none))
                && denied(remotes.disable_clipboard(id, OWNER))
                && denied(remotes.selection_write_done(id, OWNER, 1, true))
                && denied(read.map(drop))
                && denied(write.map(drop))
        };
        assert!(all_refused());
        assert!(backend.remote_requests().is_empty());

        remotes.enable_clipboard(id, OWNER, &none).unwrap();
        let offered = offer("mime-types", &[TEXT]);
        remotes.enable_clipboard(id, OWNER, &offered).unwrap();
        remotes.set_selection(id, OWNER, &none).unwrap();
        remotes.selection_write_done(id, OWNER, 7, false).unwrap();
        remotes.disable_clipboard(id, OWNER).unwrap();
        assert_eq!(
            backend.remote_requests(),
            [
                ClipboardAsked::Enable,
                ClipboardAsked::Offer(vec![TEXT.into()]),
                ClipboardAsked::Offer(vec![]),
                ClipboardAsked::WriteDone(7, false),
                ClipboardAsked::Disable,
            ]
            .map(|asked| RemoteAsked::Clipboard(id, asked))
        );
        assert!(all_refused());
        assert!(matches!(
            remotes.enable_clipboard(id, Some(":1.5"), &none),
            Err(fdo::Error::AccessDenied(_))
        ));
    }

    /// The data are read from, and written to, the compositor's pipes.
    #[test]
    fn the_data_go_through_the_compositors_pipes() {
        let (remotes, backend, id) = desk();
        remotes.table().start(id);
        remotes.enable_clipboard(id, OWNER, &Props::new()).unwrap();

        let fd = async_io::block_on(remotes.selection_read(id, OWNER, TEXT.into())).unwrap();
        let (asked, end) = backend.take_clipboard_pipes().pop().expect("a pipe");
        assert_eq!(asked, ClipboardAsked::Read(TEXT.into()));
        std::fs::File::from(end).write_all(b"copied").unwrap();
        let mut got = String::new();
        std::fs::File::from(std::os::fd::OwnedFd::from(fd))
            .read_to_string(&mut got)
            .unwrap();
        assert_eq!(got, "copied");

        let fd = async_io::block_on(remotes.selection_write(id, OWNER, 9)).unwrap();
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
