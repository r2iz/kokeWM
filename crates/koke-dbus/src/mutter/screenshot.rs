// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.gnome.Shell.Screenshot` (m3-plan P6a, 3 の 46, 4.4; ADR-024): the screenshots
//! xdg-desktop-portal-gnome takes for the Screenshot portal, answered to the portal backend
//! only (`caller`).
//!
//! - `Screenshot`, `ScreenshotArea` and `ScreenshotWindow` take the desktop, an area of it
//!   or the focused window ([`ShotKind`]) and write a new PNG file whose name the caller
//!   gave: a bare file name only ([`ShotName`]); the compositor writes it under its
//!   screenshots' directory and answers the path it wrote. A shot that fails is the call's
//!   error (`Failed`), never `(false, "")`, which the portal would hand the application as
//!   a success without a file (X5, docs/research/evidence/m3-x5/README.md 3).
//! - `FlashArea` succeeds and does nothing, and the shots' `flash` is not drawn: kokeWM
//!   has no flash.
//! - `InteractiveScreenshot`, `SelectArea` and `PickColor` ask the compositor for a pick on
//!   its own UI ([`PickRequest`], m6-plan 4.6): the user picks a picture, an area or a color,
//!   or cancels. A pick has no deadline (the user takes their time); the caller going from
//!   the bus while it waits withdraws it ([`MutterBackend::pick_abandoned`]), and the
//!   compositor answers nobody then. The compositor answers a kind it cannot pick yet
//!   [`PickError::Unsupported`] (`NotSupported`), and a second pick while one is under way
//!   [`PickError::Busy`]. A cancelled `InteractiveScreenshot` is `(false, "")`; a cancelled
//!   `SelectArea` or `PickColor` is the call's error (their answers have no room for a
//!   failure).
//! - The errors of a pick are GNOME Shell's where it has one ([`PickFailure`]; m6-plan 4.6:
//!   "Mutter's answers"): a cancel and a busy pick are GIO's `G_IO_ERROR_CANCELLED` and
//!   `G_IO_ERROR_BUSY` as GDBus sends an error of a domain it has no D-Bus name for
//!   ([`PICK_CANCELLED`], [`PICK_BUSY`]); a pick that failed is `Failed`.
//!
//! The names and signatures are those of GNOME Shell's interface, read as a specification
//! (X5, README 1): `Screenshot(bbs) → (bs)`, `ScreenshotWindow(bbbs) → (bs)`,
//! `ScreenshotArea(iiiibs) → (bs)`, `FlashArea(iiii)`, `InteractiveScreenshot() → (bs)`,
//! `PickColor() → a{sv}`, `SelectArea() → (iiii)`.

use std::collections::HashMap;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use zbus::zvariant::OwnedValue;
use zbus::{Connection, fdo, message::Header};

use super::{MutterBackend, call_error};
use crate::caller::{name_gone, require_portal_backend};
use crate::deadline::first;

/// What to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotKind {
    /// The whole desktop.
    Screen,
    /// An area of the desktop.
    Area(ShotArea),
    /// The focused window: its frame (with the decoration kokeWM draws) if `include_frame`,
    /// else its geometry.
    Window {
        /// Whether the decoration kokeWM draws around the window is taken too.
        include_frame: bool,
    },
}

/// An area of the desktop, in its logical pixels; never empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShotArea {
    /// The left edge.
    pub x: i32,
    /// The top edge.
    pub y: i32,
    /// Its width, at least 1.
    pub width: u32,
    /// Its height, at least 1.
    pub height: u32,
}

/// The name a screenshot's file is made of: a bare file name, without the `.png` it is
/// written with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotName(String);

/// A name a screenshot cannot be written under.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ShotNameError {
    /// No name (GNOME Shell's "to the clipboard" is not offered).
    #[error("no file name is given")]
    Empty,
    /// A path, `.` or `..`: only a bare file name is written.
    #[error("{0:?} is not a bare file name")]
    NotBare(String),
}

impl ShotName {
    /// The name of `filename`, a bare file name (no `/`, not `.` or `..`) with or without
    /// `.png`; an absolute or any other relative path is refused (m3-plan 3 の 46).
    ///
    /// # Errors
    /// `filename` is empty or not a bare file name.
    pub fn parse(filename: &str) -> Result<Self, ShotNameError> {
        let stem = filename.strip_suffix(".png").unwrap_or(filename);
        if stem.is_empty() {
            return Err(ShotNameError::Empty);
        }
        if stem.contains('/') || stem == "." || stem == ".." {
            return Err(ShotNameError::NotBare(filename.to_owned()));
        }
        Ok(Self(stem.to_owned()))
    }

    /// The name, without `.png`.
    pub fn stem(&self) -> &str {
        &self.0
    }
}

/// One screenshot to take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotRequest {
    /// What to take.
    pub kind: ShotKind,
    /// Whether the cursor is drawn into it.
    pub include_cursor: bool,
    /// The name of its new file.
    pub name: ShotName,
}

/// Why a screenshot was not taken or not written.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("the screenshot failed: {0}")]
pub struct ShotError(pub String);

/// What the compositor answers a screenshot with: the path of the file it wrote.
pub type ShotResult = Result<PathBuf, ShotError>;

/// What the user picks on the compositor's own UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickKind {
    /// An area, a window or the screen, written as a new picture (`InteractiveScreenshot`).
    Screenshot,
    /// An area of the desktop (`SelectArea`).
    Area,
    /// The color of one pixel (`PickColor`).
    Color,
}

/// One pick: never the same for two picks of one service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PickId(u64);

impl PickId {
    /// The id as a number (for logs).
    pub fn get(self) -> u64 {
        self.0
    }

    /// The pick numbered `n` (a test's).
    #[cfg(feature = "testing")]
    pub fn from_raw(n: u64) -> Self {
        Self(n)
    }
}

/// One pick to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickRequest {
    /// The pick (what [`MutterBackend::pick_abandoned`] names it by).
    pub id: PickId,
    /// What the user picks.
    pub kind: PickKind,
}

/// What the user picked, of the kind asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Picked {
    /// The new picture's file ([`PickKind::Screenshot`]).
    Screenshot(PathBuf),
    /// The area, in the desktop's logical pixels ([`PickKind::Area`]).
    Area(ShotArea),
    /// The color, each channel from 0 to 1 ([`PickKind::Color`]).
    Color([f64; 3]),
}

/// Why a pick has no [`Picked`].
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PickError {
    /// Another pick is under way: one at a time.
    #[error("another pick is under way")]
    Busy,
    /// The user cancelled it (Escape, a right click), or the compositor did before anything
    /// was made (the lock, leaving the VT, the device's rebuild, an output's going).
    #[error("the pick was cancelled")]
    Cancelled,
    /// The compositor cannot pick this kind yet.
    #[error("the compositor cannot pick this yet")]
    Unsupported,
    /// What was picked could not be made (the lock or the device's loss while the picture
    /// was made, a picture that cannot be written).
    #[error("the pick failed: {0}")]
    Failed(String),
}

/// What the compositor answers a pick with.
pub type PickResult = Result<Picked, PickError>;

/// The D-Bus name GDBus gives GIO's `G_IO_ERROR_CANCELLED` (19; its domain has no D-Bus
/// name of its own): GNOME Shell's answer to a cancelled `SelectArea` or `PickColor`.
pub const PICK_CANCELLED: &str =
    "org.gtk.GDBus.UnmappedGError.Quark._g_2dio_2derror_2dquark.Code19";
/// The D-Bus name GDBus gives GIO's `G_IO_ERROR_BUSY` (26): GNOME Shell's answer to a pick
/// while another is under way.
pub const PICK_BUSY: &str = "org.gtk.GDBus.UnmappedGError.Quark._g_2dio_2derror_2dquark.Code26";

/// The error of a pick's call on the wire: GNOME Shell's names for a cancel and a busy pick,
/// else the faces' own.
#[derive(Debug)]
enum PickFailure {
    /// [`PICK_CANCELLED`].
    Cancelled(String),
    /// [`PICK_BUSY`].
    Busy(String),
    /// One of the standard names.
    Fdo(fdo::Error),
}

impl From<fdo::Error> for PickFailure {
    fn from(e: fdo::Error) -> Self {
        Self::Fdo(e)
    }
}

impl zbus::DBusError for PickFailure {
    fn create_reply(&self, call: &Header<'_>) -> zbus::Result<zbus::Message> {
        match self {
            Self::Fdo(e) => e.create_reply(call),
            Self::Cancelled(why) | Self::Busy(why) => {
                zbus::Message::error(call, self.name())?.build(&(why,))
            }
        }
    }

    fn name(&self) -> zbus::names::ErrorName<'_> {
        match self {
            Self::Cancelled(_) => zbus::names::ErrorName::from_static_str_unchecked(PICK_CANCELLED),
            Self::Busy(_) => zbus::names::ErrorName::from_static_str_unchecked(PICK_BUSY),
            Self::Fdo(e) => e.name(),
        }
    }

    fn description(&self) -> Option<&str> {
        match self {
            Self::Cancelled(why) | Self::Busy(why) => Some(why),
            Self::Fdo(e) => e.description(),
        }
    }
}

/// The `Screenshot` face's object.
pub(crate) struct ScreenshotFace {
    backend: Arc<dyn MutterBackend>,
    deadline: Duration,
    /// The id of the next pick.
    picks: AtomicU64,
}

impl ScreenshotFace {
    /// The face of `backend`'s screenshots, waiting `deadline` for each (a pick waits for
    /// as long as its caller is on the bus).
    pub(crate) fn new(backend: Arc<dyn MutterBackend>, deadline: Duration) -> Self {
        Self {
            backend,
            deadline,
            picks: AtomicU64::new(1),
        }
    }

    /// Asks the compositor for a pick of `kind` and waits for its answer for as long as
    /// `caller` (a unique name, if the call has one) is on `conn`'s bus (see
    /// [`Self::pick_until`]).
    async fn pick(
        &self,
        kind: PickKind,
        conn: &Connection,
        caller: Option<&str>,
    ) -> fdo::Result<PickResult> {
        self.pick_until(kind, caller_gone(conn, caller)).await
    }

    /// Asks the compositor for a pick of `kind` and waits for its answer, past any deadline
    /// (the user takes their time), until `gone` (its caller left): a caller that goes first
    /// withdraws the pick (the compositor is told) and gets no answer: the call's error, as is
    /// a compositor that drops the question.
    async fn pick_until(
        &self,
        kind: PickKind,
        gone: impl Future<Output = ()>,
    ) -> fdo::Result<PickResult> {
        let id = PickId(self.picks.fetch_add(1, Ordering::Relaxed));
        let reply = self.backend.pick(PickRequest { id, kind });
        let answered = async { Some(reply.wait_unbounded().await) };
        let gone = async {
            gone.await;
            None
        };
        match first(answered, gone).await {
            Some(Ok(answer)) => Ok(answer),
            Some(Err(e)) => Err(call_error(e)),
            None => {
                tracing::info!(
                    id = id.get(),
                    ?kind,
                    "the caller of a pick went: it is withdrawn"
                );
                self.backend.pick_abandoned(id);
                Err(fdo::Error::Failed("the caller went".into()))
            }
        }
    }

    /// Takes the shot of `kind` into a new file of `filename`: `(true, path)`.
    async fn shoot(
        &self,
        kind: ShotKind,
        include_cursor: bool,
        filename: &str,
    ) -> fdo::Result<(bool, String)> {
        let name = ShotName::parse(filename).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
        let request = ShotRequest {
            kind,
            include_cursor,
            name,
        };
        let written = self
            .backend
            .screenshot(request)
            .wait(self.deadline)
            .await
            .map_err(call_error)?
            .map_err(|e| fdo::Error::Failed(e.to_string()))?;
        let path = written.into_os_string().into_string().map_err(|path| {
            fdo::Error::Failed(format!("the screenshot's path is not UTF-8: {path:?}"))
        })?;
        Ok((true, path))
    }
}

/// Returns once `caller` has left `conn`'s bus; never without a caller, or when its watch
/// cannot be set up (a WARN: the pick then waits for its answer alone).
async fn caller_gone(conn: &Connection, caller: Option<&str>) {
    if let Some(caller) = caller {
        match name_gone(conn, caller).await {
            Ok(()) => return,
            Err(e) => tracing::warn!(%e, caller, "cannot watch the caller of a pick"),
        }
    }
    std::future::pending::<()>().await;
}

/// The D-Bus error of a pick that has no [`Picked`] (a cancelled `InteractiveScreenshot`
/// is no error: `(false, "")`): GNOME Shell's for a cancel and a busy pick.
fn pick_error(e: PickError) -> PickFailure {
    match e {
        PickError::Unsupported => fdo::Error::NotSupported(e.to_string()).into(),
        PickError::Busy => PickFailure::Busy(e.to_string()),
        PickError::Cancelled => PickFailure::Cancelled(e.to_string()),
        PickError::Failed(_) => fdo::Error::Failed(e.to_string()).into(),
    }
}

/// An answer of another kind than the pick's: the compositor's mistake.
fn wrong_kind(picked: &Picked) -> PickFailure {
    fdo::Error::Failed(format!("the compositor answered another kind: {picked:?}")).into()
}

/// `path` as a `file://` URI: each byte but the unreserved ones and `/` percent-encoded.
fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// `InteractiveScreenshot`'s answer of `picked`: `(true, uri)` of the picture written,
/// `(false, "")` when it was cancelled.
fn picture_answer(picked: PickResult) -> Result<(bool, String), PickFailure> {
    match picked {
        Ok(Picked::Screenshot(path)) => Ok((true, file_uri(&path))),
        Ok(other) => Err(wrong_kind(&other)),
        Err(PickError::Cancelled) => Ok((false, String::new())),
        Err(e) => Err(pick_error(e)),
    }
}

/// `SelectArea`'s answer of `picked`: the area's `(x, y, width, height)`.
fn area_answer(picked: PickResult) -> Result<(i32, i32, i32, i32), PickFailure> {
    match picked.map_err(pick_error)? {
        Picked::Area(area) => Ok((
            area.x,
            area.y,
            i32::try_from(area.width).unwrap_or(i32::MAX),
            i32::try_from(area.height).unwrap_or(i32::MAX),
        )),
        other => Err(wrong_kind(&other)),
    }
}

/// `PickColor`'s answer of `picked`: `{"color": (r, g, b)}`.
fn color_answer(picked: PickResult) -> Result<HashMap<String, OwnedValue>, PickFailure> {
    match picked.map_err(pick_error)? {
        Picked::Color([r, g, b]) => {
            let color = OwnedValue::try_from(zbus::zvariant::Value::from((r, g, b)))
                .map_err(|e| PickFailure::from(fdo::Error::Failed(e.to_string())))?;
            Ok(HashMap::from([("color".to_owned(), color)]))
        }
        other => Err(wrong_kind(&other)),
    }
}

#[zbus::interface(name = "org.gnome.Shell.Screenshot")]
impl ScreenshotFace {
    /// The whole desktop into a new file of `filename`; the portal backend's only.
    async fn screenshot(
        &self,
        include_cursor: bool,
        _flash: bool,
        filename: String,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<(bool, String)> {
        require_portal_backend(conn, &header).await?;
        self.shoot(ShotKind::Screen, include_cursor, &filename)
            .await
    }

    /// The focused window into a new file of `filename`; the portal backend's only.
    async fn screenshot_window(
        &self,
        include_frame: bool,
        include_cursor: bool,
        _flash: bool,
        filename: String,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<(bool, String)> {
        require_portal_backend(conn, &header).await?;
        self.shoot(
            ShotKind::Window { include_frame },
            include_cursor,
            &filename,
        )
        .await
    }

    /// The area at `(x, y)` of `width` by `height` logical pixels into a new file of
    /// `filename`; the portal backend's only.
    #[expect(
        clippy::too_many_arguments,
        reason = "GNOME Shell's signature, and the call's connection and header"
    )]
    async fn screenshot_area(
        &self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        _flash: bool,
        filename: String,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<(bool, String)> {
        require_portal_backend(conn, &header).await?;
        let area = shot_area(x, y, width, height)?;
        self.shoot(ShotKind::Area(area), false, &filename).await
    }

    /// Does nothing: kokeWM has no flash.
    async fn flash_area(
        &self,
        _x: i32,
        _y: i32,
        _width: i32,
        _height: i32,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        require_portal_backend(conn, &header).await
    }

    /// A picture the user picks on the compositor's UI: `(true, uri)` of its new file, or
    /// `(false, "")` when cancelled; the portal backend's only.
    async fn interactive_screenshot(
        &self,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(bool, String), PickFailure> {
        require_portal_backend(conn, &header).await?;
        let caller = header.sender().map(|name| name.as_str());
        picture_answer(self.pick(PickKind::Screenshot, conn, caller).await?)
    }

    /// The color of the pixel the user picks; the portal backend's only.
    async fn pick_color(
        &self,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<HashMap<String, OwnedValue>, PickFailure> {
        require_portal_backend(conn, &header).await?;
        let caller = header.sender().map(|name| name.as_str());
        color_answer(self.pick(PickKind::Color, conn, caller).await?)
    }

    /// The area the user picks; the portal backend's only.
    async fn select_area(
        &self,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(i32, i32, i32, i32), PickFailure> {
        require_portal_backend(conn, &header).await?;
        let caller = header.sender().map(|name| name.as_str());
        area_answer(self.pick(PickKind::Area, conn, caller).await?)
    }
}

/// The area of `ScreenshotArea`'s arguments: refused unless it has a width and a height.
fn shot_area(x: i32, y: i32, width: i32, height: i32) -> fdo::Result<ShotArea> {
    match (u32::try_from(width), u32::try_from(height)) {
        (Ok(width), Ok(height)) if width > 0 && height > 0 => Ok(ShotArea {
            x,
            y,
            width,
            height,
        }),
        _ => Err(fdo::Error::InvalidArgs(format!(
            "an area of {width}x{height} is empty"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reply;
    use crate::mutter::{DisplayState, FakeAnswers, FakeMutterBackend};

    fn name(stem: &str) -> ShotName {
        ShotName(stem.into())
    }

    /// m3-plan 3 の 46: a bare file name, `.png` or not, is taken; xdg-desktop-portal-gnome
    /// sends `"Screenshot"` (X5).
    #[test]
    fn a_bare_file_name_is_a_shot_name_with_or_without_png() {
        assert_eq!(ShotName::parse("Screenshot"), Ok(name("Screenshot")));
        assert_eq!(ShotName::parse("Screenshot.png"), Ok(name("Screenshot")));
        assert_eq!(ShotName::parse("shot.jpg"), Ok(name("shot.jpg")));
        assert_eq!(ShotName::parse(".hidden"), Ok(name(".hidden")));
        assert_eq!(ShotName::parse("a.png.png"), Ok(name("a.png")));
        assert_eq!(
            ShotName::parse("Screenshot from 2026-10-10 12-00-00"),
            Ok(name("Screenshot from 2026-10-10 12-00-00"))
        );
    }

    /// m3-plan 3 の 46: an absolute path, any other relative path, `.` and `..` (with or
    /// without `.png`), and no name are refused.
    #[test]
    fn a_path_or_no_name_is_refused() {
        assert_eq!(ShotName::parse(""), Err(ShotNameError::Empty));
        assert_eq!(ShotName::parse(".png"), Err(ShotNameError::Empty));
        for path in [
            "/tmp/shot.png",
            "/home/u/Pictures/a",
            "Pictures/a.png",
            "../a",
            "a/",
            ".",
            "..",
            "..png",
            "...png",
        ] {
            assert!(
                matches!(ShotName::parse(path), Err(ShotNameError::NotBare(_))),
                "{path:?}"
            );
        }
        assert_eq!(
            ShotName::parse("..a"),
            Ok(name("..a")),
            "only . and .. alone"
        );
    }

    #[test]
    fn an_area_needs_a_width_and_a_height() {
        assert_eq!(
            shot_area(-10, 20, 30, 40).ok(),
            Some(ShotArea {
                x: -10,
                y: 20,
                width: 30,
                height: 40
            })
        );
        for (w, h) in [(0, 1), (1, 0), (-1, 5), (5, -1)] {
            assert!(
                matches!(shot_area(0, 0, w, h), Err(fdo::Error::InvalidArgs(_))),
                "{w}x{h}"
            );
        }
    }

    fn face(answers: FakeAnswers) -> (ScreenshotFace, Arc<FakeMutterBackend>) {
        let backend = Arc::new(FakeMutterBackend::new(DisplayState::default(), answers));
        let face = ScreenshotFace::new(
            Arc::clone(&backend) as Arc<dyn MutterBackend>,
            Duration::from_millis(200),
        );
        (face, backend)
    }

    /// A shot asks the compositor for what, with the cursor or not, under which name, and
    /// answers the path it wrote.
    #[test]
    fn a_shot_is_asked_of_the_compositor_and_answers_the_path_it_wrote() {
        let (face, backend) = face(FakeAnswers::Answer);
        backend.set_shot_result(Ok(PathBuf::from("/home/u/Pictures/Screenshot.png")));
        let answer = async_io::block_on(face.shoot(ShotKind::Screen, true, "Screenshot"));
        assert_eq!(
            answer.ok(),
            Some((true, "/home/u/Pictures/Screenshot.png".to_owned()))
        );
        assert_eq!(
            backend.shots(),
            [ShotRequest {
                kind: ShotKind::Screen,
                include_cursor: true,
                name: name("Screenshot"),
            }]
        );
    }

    /// A name that is not bare is refused before the compositor is asked.
    #[test]
    fn a_path_is_refused_before_the_compositor_is_asked() {
        let (face, backend) = face(FakeAnswers::Answer);
        let answer = async_io::block_on(face.shoot(ShotKind::Screen, false, "/tmp/x.png"));
        assert!(
            matches!(answer, Err(fdo::Error::InvalidArgs(_))),
            "{answer:?}"
        );
        assert!(backend.shots().is_empty());
    }

    /// A shot the compositor fails, drops or does not answer in time is the call's error:
    /// never `(false, "")`, which the portal would pass on as a success (X5).
    #[test]
    fn a_failed_shot_is_the_calls_error() {
        let (face, backend) = face(FakeAnswers::Answer);
        backend.set_shot_result(Err(ShotError("no output".into())));
        let failed = async_io::block_on(face.shoot(ShotKind::Screen, false, "a"));
        assert!(matches!(failed, Err(fdo::Error::Failed(_))), "{failed:?}");

        let (face, _) = face_dropping();
        let dropped = async_io::block_on(face.shoot(ShotKind::Screen, false, "a"));
        assert!(matches!(dropped, Err(fdo::Error::Failed(_))), "{dropped:?}");

        let (face, _) = self::face(FakeAnswers::Never);
        let late = async_io::block_on(face.shoot(ShotKind::Screen, false, "a"));
        assert!(matches!(late, Err(fdo::Error::TimedOut(_))), "{late:?}");
    }

    fn face_dropping() -> (ScreenshotFace, Arc<FakeMutterBackend>) {
        face(FakeAnswers::Drop)
    }

    /// m6-plan 4.6's table on the wire: `InteractiveScreenshot` answers the picture's URI,
    /// `(false, "")` when cancelled, and an error otherwise (never `(false, "")` for a
    /// failure, which the portal would pass on as a cancel).
    #[test]
    fn a_picture_pick_answers_its_uri_or_false_when_cancelled() {
        let path = PathBuf::from("/home/u/Pictures/Screenshot.png");
        assert_eq!(
            picture_answer(Ok(Picked::Screenshot(path))).ok(),
            Some((true, "file:///home/u/Pictures/Screenshot.png".to_owned()))
        );
        assert_eq!(
            picture_answer(Err(PickError::Cancelled)).ok(),
            Some((false, String::new()))
        );
        for (e, name) in [
            (PickError::Busy, PICK_BUSY),
            (
                PickError::Failed("lock".into()),
                "org.freedesktop.DBus.Error.Failed",
            ),
            (
                PickError::Unsupported,
                "org.freedesktop.DBus.Error.NotSupported",
            ),
        ] {
            assert_eq!(error_name(picture_answer(Err(e.clone()))), name, "{e:?}");
        }
        assert_eq!(
            error_name(picture_answer(Ok(Picked::Color([0.0; 3])))),
            "org.freedesktop.DBus.Error.Failed"
        );
    }

    /// `SelectArea` and `PickColor` have no room for a failure in their answers: a cancel is
    /// the call's error.
    #[test]
    fn an_area_or_a_color_pick_answers_its_value_and_a_cancel_is_an_error() {
        let area = ShotArea {
            x: -10,
            y: 20,
            width: 30,
            height: 40,
        };
        assert_eq!(
            area_answer(Ok(Picked::Area(area))).ok(),
            Some((-10, 20, 30, 40))
        );
        assert_eq!(
            error_name(area_answer(Err(PickError::Cancelled))),
            PICK_CANCELLED
        );
        assert_eq!(error_name(area_answer(Err(PickError::Busy))), PICK_BUSY);
        assert_eq!(
            error_name(area_answer(Err(PickError::Unsupported))),
            "org.freedesktop.DBus.Error.NotSupported"
        );
        assert_eq!(
            error_name(area_answer(Err(PickError::Failed("lock".into())))),
            "org.freedesktop.DBus.Error.Failed"
        );
        let color = color_answer(Ok(Picked::Color([0.25, 0.5, 1.0]))).expect("a color");
        let (r, g, b): (f64, f64, f64) = color["color"].clone().try_into().expect("(ddd)");
        assert_eq!((r, g, b), (0.25, 0.5, 1.0));
        assert_eq!(
            error_name(color_answer(Err(PickError::Cancelled))),
            PICK_CANCELLED
        );
    }

    /// The name of `answer`'s error, as the wire carries it.
    fn error_name<T: std::fmt::Debug>(answer: Result<T, PickFailure>) -> String {
        use zbus::DBusError as _;
        answer.expect_err("an error").name().to_string()
    }

    /// m6-plan 4.6 ("Mutter's answers"): GNOME Shell answers a cancel and a busy pick with
    /// GIO's errors, which GDBus names after their domain's quark and their code when the
    /// domain has no D-Bus name (`g-io-error-quark`, its `-` escaped as `_2d`;
    /// `G_IO_ERROR_CANCELLED` is 19 and `G_IO_ERROR_BUSY` 26).
    #[test]
    fn a_cancel_and_a_busy_pick_carry_gnome_shells_names() {
        let unmapped = |quark: &str, code: u32| {
            let escaped: String = quark
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_string()
                    } else {
                        format!("_{:02x}", u32::from(c))
                    }
                })
                .collect();
            format!("org.gtk.GDBus.UnmappedGError.Quark._{escaped}.Code{code}")
        };
        assert_eq!(PICK_CANCELLED, unmapped("g-io-error-quark", 19));
        assert_eq!(PICK_BUSY, unmapped("g-io-error-quark", 26));
        assert!(zbus::names::ErrorName::try_from(PICK_CANCELLED).is_ok());
        assert!(zbus::names::ErrorName::try_from(PICK_BUSY).is_ok());
    }

    /// The URI of a path percent-encodes each byte but the unreserved ones and `/`.
    #[test]
    fn a_file_uri_encodes_what_is_not_unreserved() {
        assert_eq!(
            file_uri(Path::new("/home/u/Screenshot from 2026-10-29 12:00:00.png")),
            "file:///home/u/Screenshot%20from%202026-10-29%2012%3A00%3A00.png"
        );
        assert_eq!(
            file_uri(Path::new("/tmp/画像~a_b.png")),
            "file:///tmp/%E7%94%BB%E5%83%8F~a_b.png"
        );
    }

    /// The fake compositor keeps each pick for the test to answer, and records the picks
    /// withdrawn.
    #[test]
    fn the_fake_keeps_picks_and_their_withdrawals() {
        let (face, backend) = face(FakeAnswers::Answer);
        let reply = face.backend.pick(PickRequest {
            id: PickId(3),
            kind: PickKind::Area,
        });
        let [(request, answer)] = &mut backend.take_picks()[..] else {
            panic!("one pick");
        };
        assert_eq!(request.kind, PickKind::Area);
        let answer = std::mem::replace(answer, Reply::channel().0);
        assert!(answer.send(Err(PickError::Cancelled)));
        assert_eq!(
            reply.wait_blocking(Duration::from_secs(1)),
            Ok(Err(PickError::Cancelled))
        );
        face.backend.pick_abandoned(PickId(3));
        assert_eq!(backend.abandoned_picks(), [PickId(3)]);
    }

    /// m6-plan 4.6 (X1; wave 4a audit): a pick waits for its answer past the face's answer
    /// deadline (the user takes their time, as long as the caller is there): answered three
    /// deadlines later, the picture is the call's answer, not `TimedOut`.
    #[test]
    fn a_pick_waits_past_the_answer_deadline() {
        let (face, backend) = face(FakeAnswers::Answer);
        let path = PathBuf::from("/home/u/Pictures/Screenshot.png");
        let picked = Picked::Screenshot(path.clone());
        let later = async {
            async_io::Timer::after(face.deadline * 3).await;
            let [(request, answer)] = &mut backend.take_picks()[..] else {
                panic!("one pick");
            };
            assert_eq!(request.kind, PickKind::Screenshot);
            let answer = std::mem::replace(answer, Reply::channel().0);
            assert!(answer.send(Ok(picked.clone())));
            std::future::pending().await
        };
        let answered = async_io::block_on(crate::deadline::first(
            face.pick_until(PickKind::Screenshot, std::future::pending()),
            later,
        ));
        assert_eq!(answered.ok(), Some(Ok(Picked::Screenshot(path))));
        assert_eq!(backend.abandoned_picks(), [], "nothing withdrawn");
    }
}
