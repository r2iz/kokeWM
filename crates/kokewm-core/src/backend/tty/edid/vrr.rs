// SPDX-License-Identifier: GPL-3.0-or-later
//! The refresh range a sink's EDID states for variable refresh (m5a-plan 3 の 13, ADR-028
//! 決定 14), read only where its source is one kokeWM trusts:
//!
//! - [`VrrRangeSource::Edid14Range`]: a display range limits descriptor (0xFD) of the
//!   "range limits only" kind in an EDID 1.4 whose base block states continuous frequency,
//!   with the descriptor's +255 Hz offsets; the descriptors of the base block and of the CTA
//!   extensions' detailed timing area count. These are the kernel's conditions
//!   (`drm_get_monitor_range` and `get_monitor_range`, drm_edid.c, read in Linux 6.17.9), and
//!   i915 drives VRR in that range and in no other (`intel_vrr_is_capable`).
//! - [`VrrRangeSource::HdmiForum`]: explicit VRR limits in a CTA HDMI Forum VSDB.
//! - [`VrrRangeSource::DisplayIdAdaptiveSync`]: the native panel range of an Adaptive-Sync
//!   data block (tag 0x2B, VESA DisplayID 2.1) in a DisplayID 1.3 or 2.x extension. The
//!   kernel reads none (amdgpu reads DisplayID's dynamic video timing range block, which
//!   kokeWM does not); it is read to catch a sink that states two ranges.
//!
//! An EDID whose blocks are fewer than its base block announces, a DisplayID section or
//! block that runs past where it ends, an Adaptive-Sync block whose length is no whole
//! number of descriptors, a range that is empty or inverted, and two ranges that disagree
//! are refused ([`VrrRangeError`]): the caller then drives no VRR. The blocks' checksums
//! are not checked (as in the rest of this module: the kernel drops a broken block), except
//! a DisplayID section's own, which the kernel checks before it reads the section
//! (`validate_displayid`, drm_displayid.c); a section that fails it is not read.

use std::fmt;

/// Where a [`VrrRange`] was read from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum VrrRangeSource {
    /// An EDID 1.4 display range limits descriptor (0xFD).
    Edid14Range,
    /// A DisplayID Adaptive-Sync data block's native panel range.
    DisplayIdAdaptiveSync,
    /// HDMI Forum vendor-specific data block.
    HdmiForum,
}

/// The refresh rates, in whole hertz as the EDID states them, between which a sink can
/// vary its refresh.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct VrrRange {
    pub(crate) min_hz: u16,
    pub(crate) max_hz: u16,
    pub(crate) source: VrrRangeSource,
}

/// Why an EDID's VRR range is refused.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum VrrRangeError {
    /// The EDID has no base block (too short, or no EDID header).
    #[error("the EDID has no base block")]
    NoBaseBlock,
    /// The EDID is no whole number of blocks, or has fewer than its base block announces.
    #[error(
        "the EDID has {len} bytes, not the {announced} extension blocks its base block announces"
    )]
    Length { len: usize, announced: u8 },
    /// A DisplayID section or one of its blocks runs past where it ends, the section ends in
    /// a block header cut short, or an Adaptive-Sync block holds no whole number of
    /// descriptors, in extension block `block` (1 is the first extension).
    #[error("the DisplayID section of extension block {block} is broken")]
    BrokenDisplayId { block: usize },
    /// A range is empty or inverted (its minimum is 0 or not below its maximum).
    #[error("the range {0} is empty or inverted")]
    Inverted(VrrRange),
    /// Two ranges of the EDID disagree.
    #[error("the ranges {first} and {second} disagree")]
    Conflict { first: VrrRange, second: VrrRange },
    /// A mode's refresh lies outside the range.
    #[error("the mode's refresh of {refresh_mhz} mHz lies outside the range {range}")]
    OutsideMode { range: VrrRange, refresh_mhz: u32 },
}

/// The VRR range `edid` states (see the module documentation): `None` where it states
/// none from a source kokeWM reads, an error where what it states is refused.
pub(crate) fn vrr_range(edid: &[u8]) -> Result<Option<VrrRange>, VrrRangeError> {
    let base = edid
        .get(..BLOCK)
        .filter(|base| base[..8] == HEADER)
        .ok_or(VrrRangeError::NoBaseBlock)?;
    let announced = base[126];
    let blocks = 1 + usize::from(announced);
    if !edid.len().is_multiple_of(BLOCK) || edid.len() < BLOCK * blocks {
        return Err(VrrRangeError::Length {
            len: edid.len(),
            announced,
        });
    }
    let extensions = (1..blocks).map(|i| (i, &edid[BLOCK * i..BLOCK * (i + 1)]));
    let mut ranges = edid14_ranges(base, extensions.clone());
    for (_, ext) in extensions
        .clone()
        .filter(|(_, ext)| ext[0] == CTA_EXTENSION)
    {
        ranges.extend(hdmi_forum_ranges(ext));
    }
    for (i, ext) in extensions.filter(|(_, ext)| ext[0] == DISPLAYID_EXTENSION) {
        ranges.extend(
            displayid_ranges(ext).map_err(|()| VrrRangeError::BrokenDisplayId { block: i })?,
        );
    }
    if let Some(&inverted) = ranges
        .iter()
        .find(|r| r.min_hz == 0 || r.min_hz >= r.max_hz)
    {
        return Err(VrrRangeError::Inverted(inverted));
    }
    let Some(&first) = ranges.first() else {
        return Ok(None);
    };
    match ranges
        .iter()
        .find(|r| (r.min_hz, r.max_hz) != (first.min_hz, first.max_hz))
    {
        Some(&second) => Err(VrrRangeError::Conflict { first, second }),
        None => Ok(Some(first)),
    }
}

/// Walk only the CTA data block collection, never timing descriptors or the checksum.
/// A missing VRR field (both limits zero) does not claim a range.
fn hdmi_forum_ranges(ext: &[u8]) -> Vec<VrrRange> {
    let end = usize::from(ext[2]);
    if ext[1] < 3 || !(4..=127).contains(&end) {
        return Vec::new();
    }
    let mut data = &ext[4..end];
    let mut ranges = Vec::new();
    while let Some((&header, rest)) = data.split_first() {
        let Some((payload, next)) = rest.split_at_checked(usize::from(header & 31)) else {
            return Vec::new();
        };
        data = next;
        if header >> 5 != 3 || payload.len() < 10 || !payload.starts_with(&[0xd8, 0x5d, 0xc4, 1]) {
            continue;
        }
        let min_hz = u16::from(payload[8] & 0x3f);
        let max_hz = (u16::from(payload[8] >> 6) << 8) | u16::from(payload[9]);
        if min_hz != 0 || max_hz != 0 {
            ranges.push(VrrRange {
                min_hz,
                max_hz,
                source: VrrRangeSource::HdmiForum,
            });
        }
    }
    ranges
}

const BLOCK: usize = 128;
const HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
const CTA_EXTENSION: u8 = 0x02;
const DISPLAYID_EXTENSION: u8 = 0x70;
/// The base block's features bit of continuous frequency (EDID 1.4 3.6.4).
const CONTINUOUS_FREQUENCY: u8 = 0x01;
const RANGE_LIMITS: u8 = 0xfd;
/// The range limits only kind (byte 10 of the descriptor), the one kind the kernel reads.
const RANGE_LIMITS_ONLY: u8 = 0x01;
const ADAPTIVE_SYNC: u8 = 0x2b;
const DESCRIPTOR: usize = 18;

/// The ranges of the range limits only descriptors of an EDID 1.4 or later that states
/// continuous frequency: in the base block's four descriptor slots, then in each CTA
/// extension's detailed timing area (`cea_for_each_detailed_block`), with the offsets.
fn edid14_ranges<'a>(
    base: &[u8],
    extensions: impl Iterator<Item = (usize, &'a [u8])>,
) -> Vec<VrrRange> {
    if base[0x12] != 1 || base[0x13] < 4 || base[0x18] & CONTINUOUS_FREQUENCY == 0 {
        return Vec::new();
    }
    let in_base = (0..4).map(|slot| &base[54 + DESCRIPTOR * slot..72 + DESCRIPTOR * slot]);
    let in_ctas = extensions
        .filter(|(_, ext)| ext[0] == CTA_EXTENSION)
        .flat_map(|(_, ext)| {
            let start = usize::from(ext[2]);
            let count = if (4..=127).contains(&start) {
                (127 - start) / DESCRIPTOR
            } else {
                0
            };
            (0..count).map(move |i| &ext[start + DESCRIPTOR * i..start + DESCRIPTOR * (i + 1)])
        });
    in_base
        .chain(in_ctas)
        .filter(|d| d[..3] == [0, 0, 0] && d[3] == RANGE_LIMITS && d[10] == RANGE_LIMITS_ONLY)
        .map(|d| {
            let offset = |bit: u8| if d[4] & bit != 0 { 255 } else { 0 };
            VrrRange {
                min_hz: u16::from(d[5]) + offset(0b01),
                max_hz: u16::from(d[6]) + offset(0b10),
                source: VrrRangeSource::Edid14Range,
            }
        })
        .collect()
}

/// The native panel ranges of the Adaptive-Sync blocks of the DisplayID section in `ext`,
/// a DisplayID extension block: none for a section of another version than 1.3 or 2.x, or
/// whose checksum fails; `Err` for a section, block or descriptor that runs past its end,
/// and for a section that ends in a block header cut short (bytes left that are not zeros).
fn displayid_ranges(ext: &[u8]) -> Result<Vec<VrrRange>, ()> {
    let (version, len) = (ext[1], usize::from(ext[2]));
    // The header (version, bytes, product type, extension count), the blocks and the
    // section's checksum, within the extension block before its own checksum.
    let end = 5 + len;
    if end + 1 > BLOCK - 1 {
        return Err(());
    }
    let read = version == 0x13 || version >> 4 == 2;
    let sum = ext[1..=end].iter().fold(0u8, |sum, &b| sum.wrapping_add(b));
    if !read || sum != 0 {
        return Ok(Vec::new());
    }
    let mut ranges = Vec::new();
    let mut at = 5;
    while at + 3 <= end {
        let (tag, revision, len) = (ext[at], ext[at + 1], usize::from(ext[at + 2]));
        let payload = ext
            .get(at + 3..at + 3 + len)
            .filter(|_| at + 3 + len <= end)
            .ok_or(())?;
        if tag == ADAPTIVE_SYNC {
            let size = 6 + usize::from((revision >> 4) & 0x07);
            if payload.is_empty() || !payload.len().is_multiple_of(size) {
                return Err(());
            }
            ranges.extend(
                payload
                    .chunks(size)
                    .filter(|d| d[0] & 0x01 != 0)
                    .map(|d| VrrRange {
                        min_hz: u16::from(d[2]),
                        max_hz: 1 + u16::from(d[3]) + (u16::from(d[4] & 0x03) << 8),
                        source: VrrRangeSource::DisplayIdAdaptiveSync,
                    }),
            );
        }
        at += 3 + len;
    }
    // One or two bytes left are a block cut short, unless they are zeros: padding, as
    // edid-decode reads them (a real monitor's section may end in some).
    if ext[at..end].iter().any(|&b| b != 0) {
        return Err(());
    }
    Ok(ranges)
}

impl VrrRange {
    /// The fastest refresh VRR reaches in a mode of `refresh_mhz`, in millihertz: the lower
    /// of the range's maximum and the mode's refresh. Refused where the mode's refresh,
    /// rounded to whole hertz as the kernel rounds it (`drm_mode_vrefresh`), lies outside
    /// the range, as i915 then drives no VRR in it (`intel_vrr_is_in_range`).
    pub(crate) fn effective_max_mhz(&self, refresh_mhz: u32) -> Result<u32, VrrRangeError> {
        let refresh_hz = refresh_mhz.saturating_add(500) / 1000;
        if refresh_hz < u32::from(self.min_hz) || refresh_hz > u32::from(self.max_hz) {
            return Err(VrrRangeError::OutsideMode {
                range: *self,
                refresh_mhz,
            });
        }
        Ok(refresh_mhz.min(u32::from(self.max_hz) * 1000))
    }
}

/// A range as `48-160 Hz from edid-1.4` (the form of `kokectl output status`, m5a-plan 4.6).
impl fmt::Display for VrrRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let source = match self.source {
            VrrRangeSource::Edid14Range => "edid-1.4",
            VrrRangeSource::HdmiForum => "hdmi-forum",
            VrrRangeSource::DisplayIdAdaptiveSync => "displayid",
        };
        write!(f, "{}-{} Hz from {source}", self.min_hz, self.max_hz)
    }
}

#[cfg(test)]
mod tests;
