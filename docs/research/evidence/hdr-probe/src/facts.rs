// SPDX-License-Identifier: GPL-3.0-or-later
//! What the probe knows of a KMS device: its connectors, CRTCs and planes, and each
//! object's properties (id, current value, enum names). Read from the device
//! (`device::read`) or from a recorded `drm_info -j` dump (`recorded`), so that every
//! decision can be made, printed and tested without opening a device.

pub(crate) mod recorded;

use std::fmt;

/// The KMS objects of one primary node, each list in resource order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct KmsFacts {
    pub(crate) driver: String,
    pub(crate) connectors: Vec<Connector>,
    /// A CRTC's index here is its bit in the `possible_crtcs` masks.
    pub(crate) crtcs: Vec<Crtc>,
    pub(crate) planes: Vec<Plane>,
}

impl KmsFacts {
    /// The bit of CRTC `id` in the `possible_crtcs` masks.
    pub(crate) fn crtc_bit(&self, id: u32) -> Option<u32> {
        self.crtcs.iter().position(|c| c.id == id).map(|i| 1 << i)
    }

    pub(crate) fn crtc(&self, id: u32) -> Option<&Crtc> {
        self.crtcs.iter().find(|c| c.id == id)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Connector {
    pub(crate) id: u32,
    /// The kernel's name, such as "DP-2".
    pub(crate) name: String,
    pub(crate) connected: bool,
    /// Bit i set: `crtcs[i]` can drive the connector (the union of its encoders' masks).
    pub(crate) possible_crtcs: u32,
    /// The CRTC the connector is on now.
    pub(crate) crtc: Option<u32>,
    pub(crate) modes: Vec<ModeFacts>,
    pub(crate) properties: Properties,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Crtc {
    pub(crate) id: u32,
    pub(crate) properties: Properties,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlaneKind {
    Overlay,
    Primary,
    Cursor,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plane {
    pub(crate) id: u32,
    pub(crate) kind: PlaneKind,
    /// Bit i set: the plane can be used on `crtcs[i]`.
    pub(crate) possible_crtcs: u32,
    /// The CRTC the plane is on now.
    pub(crate) crtc: Option<u32>,
    pub(crate) properties: Properties,
}

/// A display mode with the fields of the kernel's `drm_mode_modeinfo`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModeFacts {
    pub(crate) name: String,
    pub(crate) clock: u32,
    pub(crate) hdisplay: u16,
    pub(crate) hsync_start: u16,
    pub(crate) hsync_end: u16,
    pub(crate) htotal: u16,
    pub(crate) hskew: u16,
    pub(crate) vdisplay: u16,
    pub(crate) vsync_start: u16,
    pub(crate) vsync_end: u16,
    pub(crate) vtotal: u16,
    pub(crate) vscan: u16,
    pub(crate) vrefresh: u32,
    pub(crate) flags: u32,
    /// The kernel's `type` field (DRM_MODE_TYPE_*).
    pub(crate) kind: u32,
}

impl ModeFacts {
    const TYPE_PREFERRED: u32 = 1 << 3;
    const FLAG_INTERLACE: u32 = 1 << 4;
    const FLAG_DBLSCAN: u32 = 1 << 5;

    pub(crate) fn preferred(&self) -> bool {
        self.kind & Self::TYPE_PREFERRED != 0
    }

    /// The refresh rate in mHz, computed as Smithay's `Mode::from(drm::control::Mode)` does.
    pub(crate) fn refresh_mhz(&self) -> u32 {
        let htotal = u64::from(self.htotal);
        let vtotal = u64::from(self.vtotal);
        if htotal == 0 || vtotal == 0 {
            return 0;
        }
        let mut refresh = (u64::from(self.clock) * 1_000_000 / htotal + vtotal / 2) / vtotal;
        if self.flags & Self::FLAG_INTERLACE != 0 {
            refresh *= 2;
        }
        if self.flags & Self::FLAG_DBLSCAN != 0 {
            refresh /= 2;
        }
        u32::try_from(refresh).unwrap_or(u32::MAX)
    }

    pub(crate) fn area(&self) -> u32 {
        u32::from(self.hdisplay) * u32::from(self.vdisplay)
    }
}

impl fmt::Display for ModeFacts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mhz = self.refresh_mhz();
        write!(
            f,
            "{}x{}@{}.{:03}",
            self.hdisplay,
            self.vdisplay,
            mhz / 1000,
            mhz % 1000
        )
    }
}

/// The properties of one KMS object.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Properties(Vec<Property>);

impl Properties {
    pub(crate) fn new(properties: Vec<Property>) -> Self {
        Self(properties)
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Property> {
        self.0.iter().find(|p| p.name == name)
    }

    #[cfg(test)]
    pub(crate) fn get_mut(&mut self, name: &str) -> Option<&mut Property> {
        self.0.iter_mut().find(|p| p.name == name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Property {
    pub(crate) id: u32,
    pub(crate) name: String,
    /// The raw current value (a blob id for blob properties, 0 for none).
    pub(crate) value: u64,
    pub(crate) kind: PropertyKind,
    /// The blob's bytes, for the blob properties the reader fetched (EDID and
    /// HDR_OUTPUT_METADATA from a device; a recorded dump has none).
    pub(crate) blob: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PropertyKind {
    Range { min: u64, max: u64 },
    SignedRange { min: i64, max: i64 },
    Enum(Vec<(String, u64)>),
    Bitmask(Vec<(String, u64)>),
    Blob,
    Object,
    Unknown,
}

impl Property {
    /// The value of the enum entry `name`.
    pub(crate) fn enum_value(&self, name: &str) -> Option<u64> {
        match &self.kind {
            PropertyKind::Enum(entries) => entries.iter().find(|(n, _)| n == name).map(|(_, v)| *v),
            _ => None,
        }
    }

    /// The name of the enum entry with `value`.
    pub(crate) fn enum_name(&self, value: u64) -> Option<&str> {
        match &self.kind {
            PropertyKind::Enum(entries) => entries
                .iter()
                .find(|(_, v)| *v == value)
                .map(|(n, _)| n.as_str()),
            _ => None,
        }
    }

    /// The current value as it reads: the enum name, "none" for an empty blob, the number otherwise.
    pub(crate) fn shown(&self) -> String {
        match (&self.kind, self.enum_name(self.value)) {
            (_, Some(name)) => format!("{name} ({})", self.value),
            (PropertyKind::Blob, _) if self.value == 0 => "none".to_owned(),
            (PropertyKind::Blob, _) => format!("blob {}", self.value),
            _ => self.value.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(clock: u32, htotal: u16, vtotal: u16, flags: u32) -> ModeFacts {
        ModeFacts {
            name: "m".into(),
            clock,
            hdisplay: 3840,
            hsync_start: 0,
            hsync_end: 0,
            htotal,
            hskew: 0,
            vdisplay: 2160,
            vsync_start: 0,
            vsync_end: 0,
            vtotal,
            vscan: 0,
            vrefresh: 0,
            flags,
            kind: 0,
        }
    }

    #[test]
    fn refresh_follows_smithays_formula() {
        assert_eq!(mode(594_000, 4400, 2250, 0).refresh_mhz(), 60_000);
        assert_eq!(mode(1_281_580, 4000, 2225, 0).refresh_mhz(), 143_998);
        assert_eq!(
            mode(27_000, 858, 525, ModeFacts::FLAG_INTERLACE).refresh_mhz(),
            119_880
        );
        assert_eq!(
            mode(594_000, 4400, 2250, ModeFacts::FLAG_DBLSCAN).refresh_mhz(),
            30_000
        );
        assert_eq!(mode(594_000, 4400, 2250, 0).to_string(), "3840x2160@60.000");
    }

    #[test]
    fn enum_entries_are_looked_up_by_name_and_by_value() {
        let p = Property {
            id: 528,
            name: "Colorspace".into(),
            value: 0,
            kind: PropertyKind::Enum(vec![("Default".into(), 0), ("BT2020_RGB".into(), 9)]),
            blob: None,
        };
        assert_eq!(p.enum_value("BT2020_RGB"), Some(9));
        assert_eq!(p.enum_value("opRGB"), None);
        assert_eq!(p.enum_name(0), Some("Default"));
        assert_eq!(p.shown(), "Default (0)");
    }

    #[test]
    fn an_empty_blob_shows_as_none() {
        let mut p = Property {
            id: 8,
            name: "HDR_OUTPUT_METADATA".into(),
            value: 0,
            kind: PropertyKind::Blob,
            blob: None,
        };
        assert_eq!(p.shown(), "none");
        p.value = 77;
        assert_eq!(p.shown(), "blob 77");
    }
}
