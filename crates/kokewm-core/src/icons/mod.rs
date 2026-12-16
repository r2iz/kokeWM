// SPDX-License-Identifier: GPL-3.0-or-later
//! Application icon resolution and the compositor's off-thread lookup service.
//!
//! The worker tries the protocol name, the closest protocol raster, the desktop entry's
//! icon and the app ID, in that order. Named icons search the configured theme and its
//! parents, followed by hicolor and pixmaps. Disk icons can be PNG or SVG.

mod bitmap;
mod cache;
mod desktop;
mod files;
mod protocol_budget;
mod roots;
mod svg_render_budget;
mod svg_xml;
mod theme;
pub(crate) mod worker;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use koke_geom::Scale120;

use bitmap::{NamedIcon, load_named_icon, load_png, load_svg, rgba_len};
use cache::Cache;
use desktop::DesktopIndex;
pub(crate) use protocol_budget::{ProtocolIconBudget, ProtocolIconReservation};
use roots::IconRoots;
use theme::ThemeLookup;

/// The maximum raster width and height accepted for UI images.
pub(crate) const MAX_ICON_DIM: u32 = 256;
const MAX_COMPONENT_BYTES: usize = 255;

/// A top-to-bottom premultiplied RGBA8 raster, with transparent pixels set to zero.
#[derive(Debug)]
pub(crate) struct IconBitmap {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
    _reservation: Option<ProtocolIconReservation>,
}

impl IconBitmap {
    /// Takes ownership of the premultiplied RGBA8 pixels.
    pub(crate) fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self {
            width,
            height,
            rgba,
            _reservation: None,
        }
    }

    pub(crate) fn from_protocol(
        edge: u32,
        rgba: Vec<u8>,
        reservation: ProtocolIconReservation,
    ) -> Self {
        Self {
            width: edge,
            height: edge,
            rgba,
            _reservation: Some(reservation),
        }
    }
}

#[cfg(test)]
impl PartialEq for IconBitmap {
    fn eq(&self, other: &Self) -> bool {
        (self.width, self.height, &self.rgba) == (other.width, other.height, &other.rgba)
    }
}

/// A validated protocol raster in physical pixels and its declared buffer scale.
#[derive(Clone, Debug)]
pub(crate) struct ProtocolIconBuffer {
    pub(crate) scale: u32,
    pub(crate) bitmap: Arc<IconBitmap>,
}

/// The owned name and rasters from a client's committed toplevel icon.
#[derive(Debug)]
pub(crate) struct ProtocolIcon {
    pub(crate) name: Option<String>,
    pub(crate) buffers: Vec<ProtocolIconBuffer>,
    _name_reservation: Option<ProtocolIconReservation>,
}

impl ProtocolIcon {
    pub(crate) fn new(
        name: Option<(String, ProtocolIconReservation)>,
        buffers: Vec<ProtocolIconBuffer>,
    ) -> Self {
        let (name, reservation) = name.unzip();
        Self {
            name,
            buffers,
            _name_reservation: reservation,
        }
    }
}

/// The sources available for a single icon lookup at the requested display size.
#[derive(Clone, Debug, Default)]
pub(crate) struct IconRequest {
    pub(crate) protocol_name: Option<String>,
    pub(crate) protocol_buffers: Vec<ProtocolIconBuffer>,
    pub(crate) app_id: Option<String>,
    pub(crate) size: IconSize,
}

/// An icon request's logical size, output scale and rounded physical size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct IconSize {
    logical: u32,
    scale120: u32,
    physical: u32,
}

impl Default for IconSize {
    fn default() -> Self {
        Self::new(1.0, Scale120::ONE)
    }
}

impl IconSize {
    /// The lower bound when ordering all supported sizes.
    pub(crate) const MIN: Self = Self {
        logical: 1,
        scale120: 1,
        physical: 1,
    };

    /// Rounds the logical and physical dimensions independently.
    pub(crate) fn new(logical: f64, scale: Scale120) -> Self {
        let rounded = |px: f64| (px.round() as u32).clamp(1, MAX_ICON_DIM);
        Self {
            logical: rounded(logical),
            scale120: scale.wire().get(),
            physical: rounded(scale.logical_to_physical_f64(logical)),
        }
    }

    pub(crate) fn physical(self) -> u32 {
        self.physical
    }
}

/// Picks the valid protocol raster with the closest long edge in physical pixels.
/// Equal distances preserve the client's buffer order.
pub(crate) fn select_protocol_buffer(
    buffers: &[ProtocolIconBuffer],
    target_px: u32,
) -> Option<&ProtocolIconBuffer> {
    let target_px = target_px.clamp(1, MAX_ICON_DIM);
    buffers
        .iter()
        .filter(|buffer| {
            let IconBitmap {
                width,
                height,
                rgba,
                ..
            } = buffer.bitmap.as_ref();
            buffer.scale > 0 && rgba_len(*width, *height) == Some(rgba.len())
        })
        .min_by_key(|buffer| {
            buffer
                .bitmap
                .width
                .max(buffer.bitmap.height)
                .abs_diff(target_px)
        })
}

pub(crate) fn valid_theme_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_COMPONENT_BYTES
        && name != "."
        && !name.contains(['\0', '/', '\\'])
        && !name.contains("..")
}

pub(crate) fn valid_icon_name(name: &str) -> bool {
    name.len() <= MAX_COMPONENT_BYTES - ".png".len() && valid_theme_name(name)
}

struct Lookup {
    protocol_name: Option<String>,
    protocol_bitmap: Option<Arc<IconBitmap>>,
    app_id: Option<String>,
    size: IconSize,
}

impl From<IconRequest> for Lookup {
    fn from(request: IconRequest) -> Self {
        let IconRequest {
            protocol_name,
            protocol_buffers,
            app_id,
            size,
        } = request;
        let protocol_bitmap = select_protocol_buffer(&protocol_buffers, size.physical())
            .map(|buffer| buffer.bitmap.clone());
        Self {
            protocol_name: protocol_name.filter(|name| valid_icon_name(name)),
            protocol_bitmap,
            app_id: app_id.filter(|id| {
                !id.is_empty() && id.len() <= MAX_COMPONENT_BYTES && !id.contains('\0')
            }),
            size,
        }
    }
}

const CACHE_BYTES: usize = 8 * 1024 * 1024;
const CACHE_ENTRIES: usize = 256;
const MAX_ABSOLUTE_PATH_BYTES: usize = 4095;

#[derive(PartialEq, Eq)]
enum DiskIcon {
    Name(String, IconSize),
    PngPath(PathBuf),
    SvgPath(PathBuf, u32),
}

struct Resolver {
    roots: IconRoots,
    desktop: Option<DesktopIndex>,
    themes: Option<ThemeLookup>,
    theme: Option<String>,
    cache: Cache<DiskIcon>,
}

impl Resolver {
    fn new(roots: IconRoots) -> Self {
        Self {
            roots,
            desktop: None,
            themes: None,
            theme: None,
            cache: Cache::new(CACHE_BYTES, CACHE_ENTRIES),
        }
    }

    fn set_theme(&mut self, theme: Option<&str>) {
        self.theme = theme.map(str::to_owned);
        self.themes = None;
        self.desktop = None;
        self.cache.clear();
    }

    fn resolve(&mut self, request: Lookup) -> Option<Arc<IconBitmap>> {
        let Lookup {
            protocol_name,
            protocol_bitmap,
            app_id,
            size,
        } = request;
        if let Some(bitmap) = protocol_name.and_then(|name| self.named_icon(name, size)) {
            return Some(bitmap);
        }
        if let Some(bitmap) = protocol_bitmap {
            return Some(bitmap);
        }
        let app_id = app_id?;
        let index = self
            .desktop
            .get_or_insert_with(|| DesktopIndex::scan(&self.roots.applications));
        if let Some(icon) = index.icon(&app_id).map(str::to_owned) {
            let path = Path::new(&icon);
            let bitmap = if path.is_absolute() && icon.len() <= MAX_ABSOLUTE_PATH_BYTES {
                self.absolute_icon(path, size.physical())
            } else {
                self.named_icon(icon, size)
            };
            if bitmap.is_some() {
                return bitmap;
            }
        }
        self.named_icon(app_id, size)
    }

    fn named_icon(&mut self, name: String, size: IconSize) -> Option<Arc<IconBitmap>> {
        if !valid_icon_name(&name) {
            return None;
        }
        self.disk_icon(DiskIcon::Name(name, size))
    }

    fn absolute_icon(&mut self, path: &Path, target_px: u32) -> Option<Arc<IconBitmap>> {
        let png = || DiskIcon::PngPath(path.to_owned());
        let svg = || DiskIcon::SvgPath(path.to_owned(), target_px);
        match path.extension() {
            Some(ext) if ext.eq_ignore_ascii_case("svg") => self.disk_icon(svg()),
            Some(ext) if ext.eq_ignore_ascii_case("png") => self.disk_icon(png()),
            _ => self.disk_icon(png()).or_else(|| self.disk_icon(svg())),
        }
    }

    fn disk_icon(&mut self, key: DiskIcon) -> Option<Arc<IconBitmap>> {
        self.cache.get_or_load(key, |key| match key {
            DiskIcon::PngPath(path) => load_png(path),
            DiskIcon::SvgPath(path, target_px) => load_svg(path, *target_px),
            DiskIcon::Name(name, size) => {
                let themes = self.themes.get_or_insert_with(|| {
                    ThemeLookup::load(&self.roots.themes, self.theme.as_deref())
                });
                themes.icon(name, *size).or_else(|| {
                    load_named_icon(&self.roots.pixmaps, name, size.physical())
                        .map(NamedIcon::into_bitmap)
                })
            }
        })
    }
}
