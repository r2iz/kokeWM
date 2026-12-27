// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer's cursor (m2-plan 3.29, 4.10): kokeWM draws it itself, in the cursor layer of
//! each output it touches (m2-plan B3), in both backends (the nested one hides the host's
//! cursor over its window).
//!
//! - What it shows: what the client under the pointer asked for with `wl_pointer.set_cursor`
//!   (a surface and its hotspot; the surface's offset moves the hotspot) or with
//!   cursor-shape-v1 (a shape of the theme), or nothing if the client hid it. Where no client
//!   is under the pointer (Smithay asks for the default shape when the pointer leaves a
//!   surface), or once the cursor surface is gone, the default shape. The compositor's own
//!   shape ([`State::override_cursor`]) wins while it is set, then that of a tablet's tool
//!   a client has ([`State::tool_cursor`]). While the session is locked,
//!   a cursor surface of any client but the lock's shows as the default shape.
//! - The theme and size: `[cursor]` of the configuration, else `XCURSOR_THEME` and
//!   `XCURSOR_SIZE` of kokeWM's environment, else `default` and 24. The clients kokeWM starts
//!   are told the same.
//! - The pixels: on each output, a theme's image of round(size × scale) pixels drawn one
//!   pixel per physical pixel; a client's surface at the output's scale (it draws at the
//!   largest scale of the outputs it touches, `app::pointer_surfaces`), its hotspot scaled
//!   with it. Either way the hotspot lands on the pointer's position snapped to the output's
//!   pixel grid.
//! - What the plane policy reads of it ([`facts::cursor_facts`], m5a-tables 2.2): a theme image's
//!   size, or a cursor surface tree's shape, buffer and sizes. Whether the cursor of an
//!   output's frame is offered to its cursor plane is the plane policy's (`output::planes`);
//!   the cursor's element offers it (`elements::cursor`).
//! - The policy's cursors (version 3, m6-plan 4.8; the bonus): which declared cursor shows
//!   where the pointer is ([`declared`]: a node's hover over a window's over everywhere), and
//!   on which outputs its image is ([`State::scene_cursor_decoration`]). One that replaces the
//!   plain cursor hides it from the outputs ([`State::scene_cursor`]); one that decorates it
//!   leaves it. None shows while the session is locked, off the outputs, or while the cursor
//!   is hidden; one that replaces the plain cursor not while kokeWM shows its own shape (its
//!   grabs' and its decorations' edges). The plane policy reads both
//!   ([`facts::scene_cursor_facts`]: `CursorFacts::Policy`, `FrameFacts::cursor_decoration`):
//!   one that replaces the plain cursor takes the cursor plane as a theme's image does, one
//!   that decorates it with it, as one picture (`elements::joined`).
//! - A live cursor of the policy's (version 5, m8-plan 3.2; [`live`]): its tree plays against
//!   the pointer and the buttons held anywhere as the input comes ([`State::cursor_moved`], the
//!   pointer's buttons, a cancel by the VT, the pointer leaving the outputs or the lock); it
//!   plays only while it is the cursor that shows ([`State::follow_live_cursors`]), and
//!   appears again when it shows again. Each output draws its scene at the frame's target time
//!   ([`State::scene_cursor_decoration_at`]), rasterized off the loop and shown from a later
//!   frame ([`pictures`], [`raster`]: J-8468); an output whose last frame drew it moving, or
//!   behind its scene, asks for its next frame ([`State::cursor_animating`]), one it is not
//!   on, or where it is still and current, does not. Its place follows the pointer as the
//!   plain cursor's; the picture alone may be a frame behind.
//! - What a capture whose consumer draws the cursor gets ([`State::cursor_capture`]: a cursor
//!   session's image, a cast's metadata): the plain cursor's own image at the capture's
//!   scale; under `[capture] policy_cursor = "image"` (judgment-log 140), while a cursor of
//!   the policy's shows, its picture stretched as its tile stretches it (one that decorates
//!   the plain cursor with it in front), a live one's as the outputs drew it last
//!   ([`drawn`]: a new picture there counts as a change of what the captures show).

pub(super) mod declared;
#[cfg(all(test, feature = "testkit"))]
mod decoration_tests;
mod drawn;
pub(super) mod encoded;
pub(super) mod facts;
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
pub(crate) mod live;
#[cfg(all(test, feature = "testkit"))]
mod live_frame_tests;
#[cfg(all(test, feature = "gpu-tests"))]
mod live_gpu_tests;
#[cfg(all(test, feature = "testkit"))]
mod live_tests;
#[cfg(all(test, feature = "testkit"))]
mod live_tile_tests;
pub(super) mod look;
#[cfg(all(test, feature = "testkit"))]
mod measure;
pub(crate) mod path;
pub(super) mod pictures;
#[cfg(all(test, feature = "testkit"))]
mod plane_tests;
#[cfg(all(test, feature = "testkit"))]
mod policy_plane_tests;
pub(super) mod raster;
#[cfg(all(test, feature = "testkit"))]
mod tests;
#[cfg(all(test, feature = "testkit"))]
mod tile_tests;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::sync::PoisonError;

use koke_geom::{GlobalLogical, OutputPhysical, Point, Rect, Scale120, Size};
use koke_policy::contract::WindowRole;
use koke_resource::census::Census;
use koke_time::{Clock, MonoTime};
use smithay::desktop::utils::bbox_from_surface_tree;
use smithay::input::pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point as SmithayPoint};
use smithay::wayland::compositor::{SurfaceAttributes, with_states};

use koke_policy::contract::CursorDecl;

use self::declared::{
    CursorDeclaration, CursorForm, CursorId, CursorRefused, DeclaredCursors, PointerOn,
};
use self::drawn::DrawnPictures;
use self::look::Picture;
use super::focus::{FocusTarget, Hit};
use super::policy::images::{ImageKey, ImagePins, UnknownImage};
use super::{State, pointer_surfaces};
use crate::config::{CursorConfig, PolicyCursorCapture, cursor_theme_name};
#[cfg(test)]
use crate::cursor::CursorImages;
use crate::cursor::{CursorCache, CursorSettings, XcursorTheme, pixel_size};
use crate::decor::Part;
use crate::elements::scene::{
    CaptureContent, OverlayKey, SceneCursor, SceneCursorDecoration, SceneImage, SceneSurface,
};
use crate::input::OutputId;

/// The cursor theme without `[cursor] theme` nor `XCURSOR_THEME`.
const DEFAULT_THEME: &str = "default";
/// The cursor size without `[cursor] size` nor `XCURSOR_SIZE`.
const DEFAULT_SIZE: u32 = 24;
/// The overlay key of the pointer's cursor image (the debug scene's start at 1).
const POINTER_CURSOR: OverlayKey = OverlayKey(0);
/// The overlay key of the picture of a cursor of the policy's (past the debug scene's).
pub(crate) const POLICY_CURSOR: OverlayKey = OverlayKey(u64::MAX);

/// The cursor's own image, as a cursor session's frame draws it (ADR-010 decisions 7 and
/// 10): what the pointer shows, alone (no drag icon), at a source's scale; under `[capture]
/// policy_cursor = "image"` the picture of the cursor of the policy's that shows
/// (judgment-log 140).
#[derive(Clone, Debug)]
pub(crate) struct CursorCapture {
    /// The image, its top-left corner at the global origin (an offscreen's corner).
    pub(crate) content: CaptureContent,
    /// Its size in pixels.
    pub(crate) size: Size<i32, koke_geom::Buffer>,
    /// Where the pointer's position is in it, in pixels from its top-left corner.
    pub(crate) hotspot: Point<i32, koke_geom::Buffer>,
}

/// The plain cursor's own image at a scale ([`State::cursor_capture`] without the policy's
/// cursor): what shows, its corner at the origin, its size and its hotspot in pixels.
type PlainImage = (
    SceneCursor,
    Size<i32, koke_geom::Buffer>,
    Point<i32, koke_geom::Buffer>,
);

/// The pointer's cursor: what was asked for, and the theme's images.
pub(super) struct PointerCursor {
    /// What the client under the pointer asked for (Smithay asks for the default shape when
    /// the pointer leaves a surface).
    requested: CursorImageStatus,
    /// What the client that has the tool of a tablet asked for, shown instead while one has
    /// the tool that leads the pointer.
    tool: Option<CursorImageStatus>,
    /// The pointer is where a finger is, or left it: nothing shows there, kokeWM's own shape
    /// neither.
    touched: bool,
    /// The compositor's own shape, shown instead while set.
    overridden: Option<CursorIcon>,
    settings: CursorSettings,
    images: CursorCache,
    census: Census,
    /// The cursors the policy declared.
    declared: DeclaredCursors,
    /// The pins of the images of the cursors kept while the policy is handed over (the store
    /// keeps them for when it is handed back: `app::policy::images`).
    held_pins: Vec<ImagePins>,
    /// The outputs whose last frame drew a live cursor moving, or a picture behind its scene:
    /// they ask for their next frame.
    live_animating: BTreeSet<OutputId>,
    /// What the client under the pointer asked for changed: the live cursors follow which
    /// cursor shows at the next safe point ([`State::cursor_requested`]).
    live_follow: bool,
    /// The live cursors' pictures the outputs drew last, recorded under `[capture]
    /// policy_cursor = "image"` alone: the captures' image of the cursor.
    drawn: DrawnPictures,
    /// `(outputs.generation(), settings.size, capture.policy_cursor)` at the last
    /// [`State::retain_cursor_sizes`] call when no cursor sessions or casts were active.
    last_retained: Option<(u64, u32, PolicyCursorCapture)>,
    /// Whether any cursor sessions or casts were active at the last retain pass.
    had_capture_scales: bool,
}

impl PointerCursor {
    /// The default shape of the theme of kokeWM's environment, counted in `census`.
    pub(super) fn new(census: &Census) -> Self {
        let settings = settings(&CursorConfig::default(), |key| std::env::var_os(key));
        Self {
            requested: CursorImageStatus::default_named(),
            tool: None,
            touched: false,
            overridden: None,
            images: theme_images(&settings, census),
            settings,
            census: census.clone(),
            declared: DeclaredCursors::new(census),
            held_pins: Vec::new(),
            live_animating: BTreeSet::new(),
            live_follow: false,
            drawn: DrawnPictures::default(),
            last_retained: None,
            had_capture_scales: false,
        }
    }

    /// kokeWM's own shape, while it is set.
    #[cfg(test)]
    pub(crate) fn overridden(&self) -> Option<CursorIcon> {
        self.overridden
    }

    /// Whether the pointer is where a finger is, or left it.
    pub(super) fn is_touched(&self) -> bool {
        self.touched
    }

    /// What shows: the compositor's shape, else what was asked for (the default shape for a
    /// cursor surface that is gone).
    fn shown(&self) -> CursorImageStatus {
        if self.touched {
            return CursorImageStatus::Hidden;
        }
        match (&self.overridden, self.asked()) {
            (Some(shape), _) => CursorImageStatus::Named(*shape),
            (None, CursorImageStatus::Surface(surface)) if !surface.is_alive() => {
                CursorImageStatus::default_named()
            }
            (None, asked) => asked.clone(),
        }
    }

    /// What the client under the tool, else the one under the pointer, asked for; nothing
    /// under a finger.
    fn asked(&self) -> &CursorImageStatus {
        if self.touched {
            return &CursorImageStatus::Hidden;
        }
        self.tool.as_ref().unwrap_or(&self.requested)
    }
}

impl std::fmt::Debug for PointerCursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PointerCursor")
            .field("requested", &self.requested)
            .field("overridden", &self.overridden)
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// The images of the theme of `settings`, counted in `census`.
fn theme_images(settings: &CursorSettings, census: &Census) -> CursorCache {
    tracing::info!(theme = settings.theme, size = settings.size, "cursor theme");
    CursorCache::new(Box::new(XcursorTheme::load(&settings.theme)), census)
}

/// The cursor settings of `config`, with what it does not give from the environment `env`
/// (`XCURSOR_THEME`, `XCURSOR_SIZE`; ignored when they cannot name a theme or a size of
/// `[cursor]`), else the defaults.
fn settings(config: &CursorConfig, env: impl Fn(&str) -> Option<OsString>) -> CursorSettings {
    let env_theme = || {
        env("XCURSOR_THEME")
            .and_then(|theme| theme.into_string().ok())
            .and_then(|theme| cursor_theme_name(theme).ok())
    };
    let env_size = || {
        env("XCURSOR_SIZE")
            .and_then(|size| size.into_string().ok())
            .and_then(|size| size.parse().ok())
            .filter(|size| CursorConfig::SIZES.contains(size))
    };
    CursorSettings {
        theme: config
            .theme
            .clone()
            .or_else(env_theme)
            .unwrap_or_else(|| DEFAULT_THEME.into()),
        size: config.size.or_else(env_size).unwrap_or(DEFAULT_SIZE),
    }
}

impl State {
    /// The cursor settings: the theme and size drawn, and told to the clients kokeWM starts.
    pub(crate) fn cursor_settings(&self) -> &CursorSettings {
        &self.cursor.settings
    }

    /// What the cursor shows (`app::frame_loop`'s digest).
    #[cfg(all(test, feature = "testkit"))]
    pub(in crate::app) fn cursor_shown(&self) -> CursorImageStatus {
        self.cursor.shown()
    }

    /// The cursor to draw on output `id`: none unless the pointer is on an output and the
    /// cursor touches this one, nor while a cursor of the policy's replaces it.
    pub(crate) fn scene_cursor(&mut self, id: OutputId) -> Option<SceneCursor> {
        if !self.input.pointer_inside() {
            return None;
        }
        if self
            .policy_cursor_shown()
            .is_some_and(|c| c.form == CursorForm::Replace)
        {
            return None;
        }
        let frame = self.outputs.get(id)?.frame;
        let tip = frame.snap(self.pointer_location()).ok()?;
        // A client's hotspot may be anywhere in i32: one too far from the tip has no pixel.
        let corner = |hotspot: Point<i32, OutputPhysical>| {
            let x = tip.x().checked_sub(hotspot.x())?;
            let y = tip.y().checked_sub(hotspot.y())?;
            Some(Point::new(x, y))
        };
        let shown = match self.cursor.shown() {
            // `app::lock` resets the cursor at the lock, and Smithay lets only the lock client
            // set it after; this keeps another client's surface off the lock without either.
            CursorImageStatus::Surface(surface) if !self.drawn_over_lock(&surface) => {
                CursorImageStatus::default_named()
            }
            shown => shown,
        };
        match shown {
            CursorImageStatus::Hidden => None,
            CursorImageStatus::Named(shape) => {
                self.retain_cursor_sizes();
                let size = self.cursor.settings.size;
                let image = self
                    .cursor
                    .images
                    .get(shape, pixel_size(size, frame.scale()));
                let at = corner(Point::new(image.hotspot.x(), image.hotspot.y()))?;
                let drawn = Size::new(image.size.w(), image.size.h())
                    .ok()
                    .and_then(|size| Rect::new(at, size).ok())?;
                drawn
                    .intersects(&Rect::from_size(frame.physical_size()))
                    .then(|| {
                        SceneCursor::Image(SceneImage {
                            key: POINTER_CURSOR,
                            pixels: image.pixels,
                            size: image.size,
                            loc: frame.physical_to_global(at),
                        })
                    })
            }
            CursorImageStatus::Surface(surface) => {
                let bounds = self.cursor_surface_bounds(&surface)?;
                if !pointer_surfaces::touches(bounds, frame.logical_rect().to_f64()) {
                    return None;
                }
                let hotspot = hotspot_of(&surface);
                let scaled = |v: i32| frame.scale().logical_edge_to_physical(v).ok();
                let at = corner(Point::new(scaled(hotspot.x)?, scaled(hotspot.y)?))?;
                Some(SceneCursor::Surface(SceneSurface {
                    surface,
                    loc: frame.physical_to_global(at),
                }))
            }
        }
    }

    /// Whether the plain cursor is hidden by its client ([`Self::cursor_capture`] gives no
    /// image): a cast whose consumer holds the transparent image keeps it (judgment-log 140).
    pub(crate) fn plain_cursor_hidden(&self) -> bool {
        matches!(self.cursor.shown(), CursorImageStatus::Hidden)
    }

    /// The cursor's own image at `scale` (a cursor session's; ADR-010 decision 10): the
    /// theme's image of the shape shown at the size `scale` draws it, or the client's cursor
    /// surface tree at `scale`, its bounds' corner at the origin; the lock's rule holds as on
    /// the outputs. `None` while the cursor is hidden, a surface's tree has no pixel, or its
    /// hotspot is farther from the tree's corner than an `i32` reaches. Under `[capture]
    /// policy_cursor = "image"` (judgment-log 140), while a cursor of the policy's shows, its
    /// picture instead ([`Self::cursor_capture_within`]).
    pub(crate) fn cursor_capture(&mut self, scale: Scale120) -> Option<CursorCapture> {
        self.cursor_capture_within(scale, u32::MAX)
            .map(|(cursor, _)| cursor)
    }

    /// [`Self::cursor_capture`] for a consumer that takes images of at most `side` pixels a
    /// side (a screen cast's metadata), and the scale it is drawn at: a picture of the
    /// policy's that passes `side` at `scale` is drawn at the largest lower scale it fits in
    /// (judgment-log 140); the plain cursor is at `scale`, whatever its size.
    pub(crate) fn cursor_capture_within(
        &mut self,
        scale: Scale120,
        side: u32,
    ) -> Option<(CursorCapture, Scale120)> {
        // Captures may insert non-output cursor sizes or policy-cursor scales into the caches,
        // so ensure the next `retain_cursor_sizes()` pass prunes them even if the capture ends
        // before the next output frame draws.
        self.cursor.last_retained = None;
        if self.config().capture.policy_cursor == PolicyCursorCapture::Image
            && let Some(policy) = self.policy_cursor_capture(scale, side)
        {
            return Some(policy);
        }
        let (cursor, size, hotspot) = self.plain_cursor_capture(scale)?;
        let content = CaptureContent::Cursor(cursor);
        Some((
            CursorCapture {
                content,
                size,
                hotspot,
            },
            scale,
        ))
    }

    /// The picture of the cursor of the policy's that shows, as the captures' image at
    /// `scale` (judgment-log 140): [`policy_capture`] of a live cursor's picture the outputs
    /// drew last (at `scale` if one drew it there, else at another), or a still look's own at
    /// `scale`; one that decorates the plain cursor with the plain cursor's image at the same
    /// scale. Past `side` pixels a side, at the largest lower scale it fits in. `None` without
    /// a cursor of the policy's shown, or a live one no output drew yet.
    fn policy_cursor_capture(
        &mut self,
        scale: Scale120,
        side: u32,
    ) -> Option<(CursorCapture, Scale120)> {
        let (id, hotspot, form, brightness) = self
            .policy_cursor_shown()
            .map(|c| (c.id, c.hotspot, c.form, c.brightness))?;
        let picture = match self.cursor.declared.live_size(id) {
            Some(_) => self.cursor.drawn.picture(id, scale)?,
            None => self
                .cursor
                .declared
                .picture(id, scale, self.policy.images())?,
        };
        let decorates = form == CursorForm::Decorate;
        let mut at = scale;
        loop {
            let plain = decorates.then(|| self.plain_cursor_capture(at)).flatten();
            let capture = policy_capture(
                &picture,
                (hotspot.x, hotspot.y),
                !decorates,
                brightness,
                plain,
                at,
            )?;
            let longest = capture.size.w().max(capture.size.h()).unsigned_abs();
            let wire = at.wire().get();
            if longest <= side || wire == 1 {
                return Some((capture, at));
            }
            let fit = u64::from(wire) * u64::from(side) / u64::from(longest);
            let lower = u32::try_from(fit).unwrap_or(1).clamp(1, wire - 1);
            at = Scale120::from_wire(lower).ok()?;
        }
    }

    /// The plain cursor's own image at `scale` ([`Self::cursor_capture`] without the policy's
    /// cursor).
    fn plain_cursor_capture(&mut self, scale: Scale120) -> Option<PlainImage> {
        let shown = match self.cursor.shown() {
            CursorImageStatus::Surface(surface) if !self.drawn_over_lock(&surface) => {
                CursorImageStatus::default_named()
            }
            shown => shown,
        };
        match shown {
            CursorImageStatus::Hidden => None,
            CursorImageStatus::Named(shape) => {
                let px = pixel_size(self.cursor.settings.size, scale);
                let image = self.cursor.images.get(shape, px);
                let cursor = SceneCursor::Image(SceneImage {
                    key: POINTER_CURSOR,
                    pixels: image.pixels,
                    size: image.size,
                    loc: Point::new(0.0, 0.0),
                });
                Some((cursor, image.size, image.hotspot))
            }
            CursorImageStatus::Surface(surface) => {
                let bounds = bbox_from_surface_tree(&surface, (0, 0));
                let hotspot = hotspot_of(&surface);
                let px = |v: i32| scale.logical_edge_to_physical(v).ok();
                let size = Size::new(px(bounds.size.w)?, px(bounds.size.h)?).ok()?;
                (!size.is_empty()).then_some(())?;
                let rx = hotspot.x.checked_sub(bounds.loc.x)?;
                let ry = hotspot.y.checked_sub(bounds.loc.y)?;
                let cursor = SceneCursor::Surface(SceneSurface {
                    surface,
                    loc: Point::new(-f64::from(bounds.loc.x), -f64::from(bounds.loc.y)),
                });
                Some((cursor, size, Point::new(px(rx)?, px(ry)?)))
            }
        }
    }

    /// The cursor of the policy's to draw on output `id` for its frame of target time `target`
    /// (m6-plan 4.8): the one that shows where the pointer is, if its picture at the output's
    /// scale touches this output (its picture made now if the output is the first to draw it
    /// at that scale). A live one's picture is its scene at `target` (m8-plan 3.2: each output
    /// at its own time, in any order), or, while that is rasterized, its recent one; the output
    /// asks for its next frame while the tree moves at `target` or the picture is behind.
    pub(crate) fn scene_cursor_decoration_at(
        &mut self,
        id: OutputId,
        target: MonoTime,
    ) -> Option<SceneCursorDecoration> {
        self.cursor.live_animating.remove(&id);
        self.settle_live_cursors();
        let (cursor, hotspot, form, brightness) = self
            .policy_cursor_shown()
            .map(|c| (c.id, c.hotspot, c.form, c.brightness))?;
        let frame = self.outputs.get(id)?.frame;
        // On the output's pixel grid as the plain cursor is ([`Self::scene_cursor`]): the two are
        // the same pixels apart wherever the pointer is.
        let tip = frame.snap(self.pointer_location()).ok()?;
        let px = |logical: f64| frame.scale().logical_to_physical_f64(logical).round() as i32;
        let corner = Point::new(
            tip.x().checked_sub(px(hotspot.x))?,
            tip.y().checked_sub(px(hotspot.y))?,
        );
        // By the pixels it covers: the output's logical size may end before its last pixel.
        let shows = |size| {
            SceneCursorDecoration::size_on(frame.scale(), size)
                .and_then(|size| Rect::new(corner, size))
                .is_ok_and(|drawn| drawn.intersects(&Rect::from_size(frame.physical_size())))
        };
        let (picture, animating) = match self.cursor.declared.live_size(cursor) {
            Some((w, h)) => {
                // Off this output it asks for no picture and no frame.
                let size = Size::new(f64::from(w), f64::from(h)).ok()?;
                if !shows(size) {
                    return None;
                }
                let live = self.cursor.declared.live_picture(
                    cursor,
                    frame.scale(),
                    target,
                    self.policy.images(),
                )?;
                // A new picture (the tree plays) is the captures' new image under `image`,
                // with no input to say so (judgment-log 140).
                if self.config().capture.policy_cursor == PolicyCursorCapture::Image
                    && self
                        .cursor
                        .drawn
                        .record(frame.scale(), cursor, &live.shown.picture)
                {
                    self.capture_changed();
                }
                (live.shown.picture, live.moves || !live.shown.current)
            }
            None => (
                self.cursor
                    .declared
                    .picture(cursor, frame.scale(), self.policy.images())?,
                false,
            ),
        };
        let (w, h) = picture.logical_size();
        let size = Size::new(w, h).ok()?;
        let pixels = Size::new(
            i32::try_from(picture.width).ok()?,
            i32::try_from(picture.height).ok()?,
        )
        .ok()?;
        let drawn = shows(size).then(|| SceneCursorDecoration {
            size,
            replaces: form == CursorForm::Replace,
            brightness,
            picture: SceneImage {
                key: POLICY_CURSOR,
                size: pixels,
                pixels: picture.pixels,
                loc: frame.physical_to_global(corner),
            },
        });
        if drawn.is_some() && animating {
            self.cursor.live_animating.insert(id);
        }
        drawn
    }

    /// [`Self::scene_cursor_decoration_at`] for a frame now.
    #[cfg(test)]
    pub(crate) fn scene_cursor_decoration(
        &mut self,
        id: OutputId,
    ) -> Option<SceneCursorDecoration> {
        let now = self.clock.now();
        self.scene_cursor_decoration_at(id, now)
    }

    /// Whether output `id`'s last frame drew a live cursor of the policy's moving, or a picture
    /// of it behind its scene: it asks for its next frame (none for a cursor still and current,
    /// hidden, or off the output).
    pub(crate) fn cursor_animating(&self, id: OutputId) -> bool {
        self.cursor.live_animating.contains(&id)
    }

    /// What the live cursors' rasters did (`kokectl debug ui`).
    pub(crate) fn cursor_raster_counts(&self) -> pictures::RasterCounts {
        self.cursor.declared.raster_counts()
    }

    /// The cursor of the policy's that shows now (m6-plan 4.8): where the pointer is on the
    /// outputs, while the session is not locked and the cursor not hidden; one that replaces
    /// the plain cursor not while kokeWM shows a shape of its own for an act (a grab's, a
    /// decoration edge's resize arrow: J-4597; its arrow on a title bar is none). Its scopes
    /// and the guard read what is under the pointer now (CP-M6-4 H3-1, H3-2).
    fn policy_cursor_shown(&self) -> Option<&CursorDeclaration> {
        self.policy_cursor_shown_with(None)
    }

    fn policy_cursor_shown_with(
        &self,
        precomputed_hit: Option<Option<&Hit<WlSurface>>>,
    ) -> Option<&CursorDeclaration> {
        if self.cursor.declared.is_empty()
            || !self.input.pointer_inside()
            || self.session_locked()
            || matches!(self.cursor.shown(), CursorImageStatus::Hidden)
        {
            return None;
        }
        let at = self.pointer_location();
        let computed;
        let hit = match precomputed_hit {
            Some(hit) => hit,
            None => {
                computed = self.hit(at);
                computed.as_ref()
            }
        };
        let window = match hit {
            Some(Hit::Surface {
                target: FocusTarget::Window(id),
                ..
            })
            | Some(Hit::Decoration(id, _)) => self.windows.facts(*id),
            _ => None,
        };
        let nodes = match hit {
            Some(Hit::Decoration(id, _)) => self.policy_nodes_hovered_at(*id, at),
            _ => None,
        };
        let on = PointerOn {
            nodes: nodes.as_ref().map(|(slot, path)| (*slot, path.as_slice())),
            window: window.map(|facts| {
                let role = if facts.parent.is_some() {
                    WindowRole::Dialog
                } else {
                    WindowRole::Normal
                };
                (facts.app_id.as_str(), role)
            }),
        };
        // kokeWM's shape follows the decoration under a still pointer too (J-4838), so what
        // is under it now says whether that shape shows (J-4839's guard on it went).
        let own_shape = self.interactive.cursor().is_some()
            || matches!(hit, Some(Hit::Decoration(_, Part::Edge(_))));
        self.cursor
            .declared
            .shown(&on)
            .filter(|c| c.form == CursorForm::Decorate || !own_shape)
    }

    /// The policy declared `cursor` (m6-plan 4.8): it shows where its scope says from now on,
    /// in the place of the cursor of its id, its images pinned while it is declared. Refused
    /// when it is a new id past [`declared::MAX_CURSORS`] (nothing is pinned), or when the
    /// policy's store does not hold an image it names (`UNKNOWN_IMAGE`).
    pub(crate) fn declare_policy_cursor(
        &mut self,
        cursor: CursorDeclaration,
    ) -> Result<(), CursorRefused> {
        if !self.cursor.declared.admits(cursor.id) {
            return Err(CursorRefused::TooMany);
        }
        let keys = cursor.look.images();
        let pins = match self.pin_policy_images(keys.iter().map(ImageKey::as_bytes)) {
            Some(pins) => pins,
            None => {
                let held = self.policy.images();
                let missing = keys
                    .iter()
                    .find(|key| held.image(key.as_bytes()).is_none())
                    .or(keys.first())
                    .map(|key| key.as_bytes().to_vec())
                    .unwrap_or_default();
                return Err(UnknownImage(missing).into());
            }
        };
        let id = cursor.id;
        if self.cursor.declared.declare(cursor, pins)? {
            self.cursor.drawn.outdate(id);
            self.follow_live_cursors();
            self.redraw_scene();
        }
        Ok(())
    }

    /// The policy forgot its cursor `id` (a declaration without a look).
    pub(crate) fn forget_policy_cursor(&mut self, id: CursorId) {
        if self.cursor.declared.forget(id) {
            self.cursor.drawn.forget(id);
            self.follow_live_cursors();
            self.redraw_scene();
        }
    }

    /// The plain cursor again: no cursor of the policy's.
    #[cfg(test)]
    pub(crate) fn forget_policy_cursors(&mut self) {
        if self.cursor.declared.clear() {
            self.cursor.drawn.clear();
            self.redraw_scene();
        }
    }

    /// The cursors drawn are the policy's declarations' (`app::policy::declarations`, as
    /// the scenes of ADR-022 decision 15 leave them: none after a reset, GiveUp, a handover
    /// or the Welcome of a host without version 3; the host's again when it is handed back),
    /// in the order of that set (J-4653): the ones gone are forgotten, the others declared
    /// again (a declaration unchanged keeps its pictures). A declaration whose look cannot be
    /// made or whose image went is left out, told in the debug log (the contract's checks
    /// refused the others already: `koke_policy::cursor`).
    pub(crate) fn follow_policy_cursors(&mut self) {
        let held_pins = self.pin_held_policy_cursors();
        let wanted: Vec<(CursorId, CursorDecl)> = self
            .policy
            .declarations()
            .cursors()
            .cursors()
            .map(|(id, decl)| (id, decl.clone()))
            .collect();
        let gone: Vec<CursorId> = self
            .cursor
            .declared
            .ids()
            .filter(|id| !wanted.iter().any(|(w, _)| w == id))
            .collect();
        for id in gone {
            self.forget_policy_cursor(id);
        }
        let order: Vec<CursorId> = wanted.iter().map(|(id, _)| *id).collect();
        for (id, decl) in wanted {
            let declared = CursorDeclaration::of(id, &decl)
                .map_err(|e| e.to_string())
                .and_then(|cursor| {
                    self.declare_policy_cursor(cursor)
                        .map_err(|e| e.to_string())
                });
            if let Err(e) = declared {
                tracing::debug!(id = id.0, %e, "leaving out a cursor of the policy's");
                self.forget_policy_cursor(id);
            }
        }
        if self.cursor.declared.reorder(&order) {
            self.follow_live_cursors();
            self.redraw_scene();
        }
        self.cursor.held_pins = held_pins;
    }

    /// The cursors kept while the policy is handed over changed (a batch the host sent
    /// meanwhile): their images are pinned as they are now.
    pub(crate) fn follow_held_policy_cursors(&mut self) {
        self.cursor.held_pins = self.pin_held_policy_cursors();
    }

    /// The pins of the images of the cursors kept while the policy is handed over, each
    /// cursor's apart (one whose look cannot be made, or whose image went, pins nothing).
    fn pin_held_policy_cursors(&mut self) -> Vec<ImagePins> {
        let held: Vec<(CursorId, CursorDecl)> = self
            .policy
            .declarations()
            .held_cursors()
            .map(|held| {
                held.cursors()
                    .map(|(id, decl)| (id, decl.clone()))
                    .collect()
            })
            .unwrap_or_default();
        held.iter()
            .filter_map(|(id, decl)| CursorDeclaration::of(*id, decl).ok())
            .filter_map(|cursor| {
                let keys = cursor.look.images();
                self.pin_policy_images(keys.iter().map(ImageKey::as_bytes))
            })
            .collect()
    }

    /// Forgets the theme's images of the sizes no output draws the cursor at, nor a cursor
    /// session (design 6.8), and the policy's trees' pictures of the scales no output draws
    /// at (under `[capture] policy_cursor = "image"`, nor a cursor session or a cast that
    /// tells the cursor: judgment-log 140): as the cursor is drawn, and as the outputs' scales
    /// change.
    pub(super) fn retain_cursor_sizes(&mut self) {
        let size = self.cursor.settings.size;
        let policy_cursor = self.config().capture.policy_cursor;
        let has_capture_scales = self.has_cursor_sessions() || self.has_cast_cursor_scales();
        let key = (self.outputs.generation(), size, policy_cursor);
        if self.cursor.last_retained == Some(key)
            && !has_capture_scales
            && !self.cursor.had_capture_scales
        {
            return;
        }
        self.cursor.last_retained = Some(key);
        self.cursor.had_capture_scales = has_capture_scales;
        let outputs: Vec<Scale120> = self
            .outputs
            .iter()
            .map(|(_, entry)| entry.frame.scale())
            .collect();
        let sizes: Vec<u32> = outputs
            .iter()
            .copied()
            .chain(self.cursor_session_scales())
            .map(|scale| pixel_size(size, scale))
            .collect();
        self.cursor.images.retain_sizes(&sizes);
        let mut scales = outputs.clone();
        if policy_cursor == PolicyCursorCapture::Image {
            scales.extend(self.cursor_session_scales());
            scales.extend(self.cast_cursor_scales());
        }
        self.cursor.declared.retain_scales(&scales);
        self.cursor.drawn.retain_scales(&outputs);
        let drawn: Vec<OutputId> = self.outputs.iter().map(|(id, _)| id).collect();
        self.cursor.live_animating.retain(|id| drawn.contains(id));
    }

    /// Where the cursor surface `surface` is on the desktop: the bounds of its tree, its
    /// hotspot on the pointer.
    pub(super) fn cursor_surface_bounds(
        &self,
        surface: &WlSurface,
    ) -> Option<Rect<f64, GlobalLogical>> {
        let hotspot = hotspot_of(surface);
        let pointer = self.pointer_location();
        pointer_surfaces::tree_bounds(
            surface,
            Point::new(
                pointer.x() - f64::from(hotspot.x),
                pointer.y() - f64::from(hotspot.y),
            ),
        )
    }

    /// Shows `shape` instead of what the client asked for, or stops (`None`): the
    /// compositor's own cursor, for its grabs and its decorations.
    pub(crate) fn override_cursor(&mut self, shape: Option<CursorIcon>) {
        if self.cursor.overridden != shape {
            self.cursor.overridden = shape;
            self.follow_live_cursors();
            self.redraw_scene();
        }
    }

    /// The live cursors follow which cursor of the policy's shows now (m8-plan 3.2): the one
    /// that starts to show appears where the pointer is, from the buttons held then; one that
    /// stops showing (another's scope, the lock, the pointer off the outputs, the plain cursor
    /// hidden by its client, a replacement under kokeWM's own shape) hides and plays nothing.
    pub(crate) fn follow_live_cursors(&mut self) {
        self.follow_live_cursors_inner(None);
    }

    pub(crate) fn follow_live_cursors_with_hit(&mut self, hit: Option<&Hit<WlSurface>>) {
        self.follow_live_cursors_inner(Some(hit));
    }

    fn follow_live_cursors_inner(&mut self, precomputed_hit: Option<Option<&Hit<WlSurface>>>) {
        self.cursor.live_follow = false;
        if !self.cursor.declared.has_live() {
            return;
        }
        let shown = self.policy_cursor_shown_with(precomputed_hit).map(|c| c.id);
        let at = self.pointer_location();
        let now = self.clock.now();
        let held = self.input.buttons().to_vec();
        for (id, live) in self.cursor.declared.live_cursors() {
            match (Some(id) == shown, live.shows()) {
                (true, false) => live.appear([at.x(), at.y()], &held, now),
                (false, true) => live.hide(),
                _ => {}
            }
        }
        self.cursor.declared.follow_hidden();
    }

    /// The live cursors follow which cursor shows, if the client's request changed it since
    /// they last did ([`Self::cursor_requested`]). Called where Smithay holds neither the
    /// pointer nor the keyboard (after the input, after the clients' requests, at a frame).
    pub(crate) fn settle_live_cursors(&mut self) {
        if self.cursor.live_follow {
            self.follow_live_cursors();
        }
    }

    /// The pointer's buttons went from `before` to those down now (a press or a release
    /// anywhere: m8-plan 3.2): each live cursor's press follows.
    pub(crate) fn live_cursors_buttons(&mut self, before: &[u32]) {
        if !self.cursor.declared.has_live() {
            return;
        }
        self.settle_live_cursors();
        let now = self.clock.now();
        let after = self.input.buttons().to_vec();
        let mut shown = false;
        for (_, live) in self.cursor.declared.live_cursors() {
            live.buttons(before, &after, now);
            shown |= live.shows();
        }
        if shown {
            self.redraw_cursor();
        }
    }

    /// The press is cancelled (the VT left, the pointer off the outputs, the lock): the live
    /// cursors release, with no click, and their bindings go back still.
    pub(crate) fn live_cursors_cancelled(&mut self) {
        let now = self.clock.now();
        let mut shown = false;
        for (_, live) in self.cursor.declared.live_cursors() {
            live.cancelled(now);
            shown |= live.shows();
        }
        if shown {
            self.redraw_cursor();
        }
    }

    /// The client under the pointer asked for `image` (`SeatHandler::cursor_image`). A cursor
    /// surface it no longer shows leaves the outputs. The live cursors follow which cursor
    /// shows later (the pointer's next move, button or refresh, or the next frame): Smithay
    /// asks for the default shape from inside the pointer's own lock (a leave, a grab's
    /// start), where reading the pointer's place would wait on that lock for ever.
    ///
    /// While a client has the tablet's tool that leads the pointer, no client has the pointer:
    /// it has the default shape, and the tool's cursor is not looked at here.
    pub(super) fn cursor_requested(&mut self, image: CursorImageStatus) {
        let tool = self.cursor.tool.is_some();
        let image = if tool {
            CursorImageStatus::default_named()
        } else {
            image
        };
        if let CursorImageStatus::Surface(old) = &self.cursor.requested
            && image != self.cursor.requested
        {
            self.hide_pointer_surface(old);
        }
        self.cursor.requested = image;
        self.cursor.live_follow = true;
        if !tool {
            self.show_pointer_surfaces();
        }
        self.redraw_scene();
    }

    /// Shows `image`, which the client that has a tablet's tool asked for, instead of what
    /// the client under the pointer did, or stops (`None`: no client has the tool that leads
    /// the pointer).
    pub(super) fn tool_cursor(&mut self, image: Option<CursorImageStatus>) {
        if self.cursor.tool != image {
            self.change_cursor(|cursor| cursor.tool = image);
        }
    }

    /// Hides the cursor, as the pointer is where a finger is (`touched`), or shows it again.
    pub(super) fn touch_cursor(&mut self, touched: bool) {
        if self.cursor.touched != touched {
            self.change_cursor(|cursor| cursor.touched = touched);
        }
    }

    /// Changes whose cursor shows: a surface that no longer does leaves the outputs.
    fn change_cursor(&mut self, change: impl FnOnce(&mut PointerCursor)) {
        let before = self.cursor_surface();
        change(&mut self.cursor);
        if let Some((old, _)) = before
            && self.cursor_surface().is_none_or(|(now, _)| now != old)
        {
            self.hide_pointer_surface(&old);
        }
        self.cursor.live_follow = true;
        self.show_pointer_surfaces();
        self.redraw_scene();
    }

    /// The pointer moved, or left the outputs: the cursor (and the drag's icon) is on the
    /// outputs it touches now, and drawn again; the live cursor that shows follows it, and the
    /// live cursors follow which cursor shows there.
    pub(super) fn cursor_moved(&mut self) {
        self.cursor_moved_inner(None);
    }

    pub(super) fn cursor_moved_with_hit(&mut self, hit: Option<&Hit<WlSurface>>) {
        self.cursor_moved_inner(Some(hit));
    }

    fn cursor_moved_inner(&mut self, precomputed_hit: Option<Option<&Hit<WlSurface>>>) {
        if self.cursor.declared.has_live() {
            let at = self.pointer_location();
            let now = self.clock.now();
            for (_, live) in self.cursor.declared.live_cursors() {
                live.moved([at.x(), at.y()], now);
            }
            self.follow_live_cursors_inner(precomputed_hit);
        }
        self.show_pointer_surfaces();
        if self.drag_icon_surface().is_some() {
            self.redraw_scene();
        } else {
            self.redraw_cursor();
        }
    }

    /// `surface` committed: if it is a cursor surface, its offset moves its hotspot; if it is
    /// the cursor's, it is on the outputs it touches now.
    pub(super) fn cursor_committed(&mut self, surface: &WlSurface) {
        move_hotspot(surface);
        if self
            .cursor_surface()
            .is_some_and(|(cursor, _)| cursor == *surface)
        {
            self.show_pointer_surfaces();
        }
    }

    /// The cursor surface a client asked for, while it lives, and whether it is drawn (the
    /// compositor's own shape hides it): for its frame callbacks.
    pub(super) fn cursor_surface(&self) -> Option<(WlSurface, bool)> {
        let CursorImageStatus::Surface(surface) = self.cursor.asked() else {
            return None;
        };
        surface
            .is_alive()
            .then(|| (surface.clone(), self.cursor.overridden.is_none()))
    }

    /// The configuration's `[capture] policy_cursor` changed (judgment-log 140): the live
    /// cursors' pictures recorded for `image` are forgotten (recorded again as the outputs
    /// draw them, under `image`), and the casts that tell the cursor ask for its image anew,
    /// never telling one asked for under the old value (G2-1).
    pub(super) fn policy_cursor_capture_changed(&mut self) {
        self.cursor.drawn.clear();
        self.casts_forget_cursor_images();
    }

    /// The configuration's `[cursor]` changed: the theme and size follow it.
    pub(super) fn cursor_config_changed(&mut self) {
        let settings = settings(&self.config().cursor, |key| std::env::var_os(key));
        if settings != self.cursor.settings {
            self.cursor.images = theme_images(&settings, &self.cursor.census);
            self.cursor.settings = settings;
            self.cursor.last_retained = None;
            self.redraw_scene();
        }
    }

    /// Draws the images of `images` at `size` logical pixels from now on (the theme of a
    /// test).
    #[cfg(test)]
    pub(crate) fn use_cursor_images(&mut self, images: Box<dyn CursorImages>, size: u32) {
        self.cursor.images = CursorCache::new(images, &self.cursor.census);
        self.cursor.settings.size = size;
        self.cursor.last_retained = None;
    }
}

/// The captures' image at `scale` of a cursor of the policy's (judgment-log 140): its picture
/// `picture`, its hotspot `hotspot` (the look's logical px), replacing the plain cursor if
/// `replaces`, else with the plain cursor's image `plain` (at `scale`: what shows, its size
/// and hotspot) in front of it. The picture is stretched over round(its logical size × scale)
/// pixels a side (at least one) as the cursor tile stretches it, its hotspot at round(hotspot
/// × scale); with the plain cursor, the image is the box that holds both, the pointer where
/// their hotspots meet. `None` if the box cannot be made.
fn policy_capture(
    picture: &Picture,
    hotspot: (f64, f64),
    replaces: bool,
    brightness: f64,
    plain: Option<PlainImage>,
    scale: Scale120,
) -> Option<CursorCapture> {
    let s = scale.as_f64();
    let px = |v: f64| (v * s).round() as i32;
    let (w, h) = picture.logical_size();
    let size = (px(w).max(1), px(h).max(1));
    let spot = (px(hotspot.0), px(hotspot.1));
    // The box about the pointer: the picture's from -spot, the plain cursor's from -its hotspot.
    let (mut lo, mut hi) = ((-spot.0, -spot.1), (size.0 - spot.0, size.1 - spot.1));
    if let Some((_, size, hotspot)) = &plain {
        let (x, y) = (hotspot.x().checked_neg()?, hotspot.y().checked_neg()?);
        lo = (lo.0.min(x), lo.1.min(y));
        hi = (
            hi.0.max(x.checked_add(size.w())?),
            hi.1.max(y.checked_add(size.h())?),
        );
    }
    let box_size = Size::new(hi.0.checked_sub(lo.0)?, hi.1.checked_sub(lo.1)?).ok()?;
    // The corner of what starts `at` pixels about the pointer, in the box's logical space.
    let corner = |at: (i32, i32)| {
        let axis = |v: i32, lo: i32| f64::from(v - lo) / s;
        Point::new(axis(at.0, lo.0), axis(at.1, lo.1))
    };
    let loc = corner((-spot.0, -spot.1));
    let pixels = Size::new(
        i32::try_from(picture.width).ok()?,
        i32::try_from(picture.height).ok()?,
    )
    .ok()?;
    let decoration = SceneCursorDecoration {
        size: Size::new(w, h).ok()?,
        replaces,
        brightness,
        picture: SceneImage {
            key: POLICY_CURSOR,
            pixels: picture.pixels.clone(),
            size: pixels,
            loc,
        },
    };
    let plain =
        plain.map(|(cursor, _, hotspot)| cursor.moved(corner((-hotspot.x(), -hotspot.y()))));
    Some(CursorCapture {
        content: CaptureContent::PolicyCursor {
            picture: decoration,
            plain,
        },
        size: box_size,
        hotspot: Point::new(-lo.0, -lo.1),
    })
}

/// The hotspot of the cursor surface `surface`, in its logical coordinates.
fn hotspot_of(surface: &WlSurface) -> SmithayPoint<i32, Logical> {
    with_states(surface, |states| {
        states
            .data_map
            .get::<CursorImageSurfaceData>()
            .map(|attributes| {
                attributes
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .hotspot
            })
            .unwrap_or_default()
    })
}

/// Moves the hotspot of `surface`, if it is a cursor surface, by the offset its commit
/// carries.
fn move_hotspot(surface: &WlSurface) {
    with_states(surface, |states| {
        let Some(attributes) = states.data_map.get::<CursorImageSurfaceData>() else {
            return;
        };
        let offset = states
            .cached_state
            .get::<SurfaceAttributes>()
            .current()
            .buffer_delta
            .take();
        if let Some(offset) = offset {
            attributes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hotspot -= offset;
        }
    });
}
