// SPDX-License-Identifier: GPL-3.0-or-later
//! HDR_OUTPUT_METADATA's blob: the kernel's `struct hdr_output_metadata`, HDMI static
//! metadata type 1 (CTA-861-G). Ported from hdr-probe (`hdr_metadata.rs`, M1a stage 4).
//!
//! The field order is the kernel's (primaries red, green, blue). Units follow CTA-861-G:
//! chromaticity in 0.00002, the maximum mastering luminance, MaxCLL and MaxFALL in cd/m²,
//! the minimum mastering luminance in 0.0001 cd/m² (wlroots 0.20 scales the minimum by
//! 0.0001 once more; that is not copied).

use std::fmt;

/// `sizeof(struct hdr_output_metadata)`: the kernel takes a blob of exactly this size.
pub(crate) const BLOB_SIZE: usize = 32;

/// HDMI static metadata type 1, as HDR_OUTPUT_METADATA carries it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct HdrStaticMetadata {
    /// The infoframe's EOTF (CTA-861-G table 85): 2 is SMPTE ST 2084 (PQ).
    pub(crate) eotf: u8,
    /// Red, green and blue (x, y), in units of 0.00002.
    pub(crate) primaries: [(u16, u16); 3],
    /// In units of 0.00002.
    pub(crate) white_point: (u16, u16),
    /// In cd/m².
    pub(crate) max_mastering_luminance: u16,
    /// In 0.0001 cd/m².
    pub(crate) min_mastering_luminance: u16,
    /// In cd/m².
    pub(crate) max_cll: u16,
    /// In cd/m².
    pub(crate) max_fall: u16,
}

/// A blob that is no HDMI static metadata type 1.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only tests read a metadata blob back; the device's read-back compares blob ids"
    )
)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum MetadataBlobError {
    #[error("an hdr_output_metadata blob has {BLOB_SIZE} bytes, not {0}")]
    Size(usize),
    #[error("metadata type {0} is not HDMI static metadata type 1")]
    Type(u32),
}

impl HdrStaticMetadata {
    /// SMPTE ST 2084 (PQ).
    pub(crate) const EOTF_ST2084: u8 = 2;

    /// PQ over BT.2020 primaries and a D65 white, for a display whose luminance is `peak`
    /// (the maximum mastering luminance and MaxCLL), `max_frame_average` (MaxFALL) and `min`
    /// (the minimum mastering luminance), all in cd/m². Each value is rounded to its unit
    /// and saturates at the field's range; NaN is 0.
    pub(crate) fn bt2020_pq(peak: f64, max_frame_average: f64, min: f64) -> Self {
        let xy = |x: f64, y: f64| (chromaticity(x), chromaticity(y));
        Self {
            eotf: Self::EOTF_ST2084,
            primaries: [xy(0.708, 0.292), xy(0.170, 0.797), xy(0.131, 0.046)],
            white_point: xy(0.3127, 0.3290),
            max_mastering_luminance: in_units(peak, 1.0),
            min_mastering_luminance: in_units(min, 0.0001),
            max_cll: in_units(peak, 1.0),
            max_fall: in_units(max_frame_average, 1.0),
        }
    }

    /// The blob for HDR_OUTPUT_METADATA.
    pub(crate) fn to_blob(self) -> [u8; BLOB_SIZE] {
        let mut blob = [0u8; BLOB_SIZE];
        blob[4] = self.eotf;
        let words = self
            .primaries
            .iter()
            .chain([&self.white_point])
            .flat_map(|&(x, y)| [x, y])
            .chain([
                self.max_mastering_luminance,
                self.min_mastering_luminance,
                self.max_cll,
                self.max_fall,
            ]);
        for (i, word) in words.enumerate() {
            blob[FIRST_WORD + 2 * i..FIRST_WORD + 2 * i + 2].copy_from_slice(&word.to_ne_bytes());
        }
        blob
    }

    /// Reads a blob of HDR_OUTPUT_METADATA.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "only tests read a metadata blob back; the device's read-back compares blob ids"
        )
    )]
    pub(crate) fn from_blob(blob: &[u8]) -> Result<Self, MetadataBlobError> {
        let blob: &[u8; BLOB_SIZE] = blob
            .try_into()
            .map_err(|_| MetadataBlobError::Size(blob.len()))?;
        let kind = u32::from_ne_bytes([blob[0], blob[1], blob[2], blob[3]]);
        if kind != 0 || blob[5] != 0 {
            return Err(MetadataBlobError::Type(if kind != 0 {
                kind
            } else {
                u32::from(blob[5])
            }));
        }
        let word =
            |i: usize| u16::from_ne_bytes([blob[FIRST_WORD + 2 * i], blob[FIRST_WORD + 2 * i + 1]]);
        Ok(Self {
            eotf: blob[4],
            primaries: [(word(0), word(1)), (word(2), word(3)), (word(4), word(5))],
            white_point: (word(6), word(7)),
            max_mastering_luminance: word(8),
            min_mastering_luminance: word(9),
            max_cll: word(10),
            max_fall: word(11),
        })
    }
}

/// The offset of `display_primaries`: after the u32 metadata_type and the infoframe's
/// eotf and metadata_type bytes.
const FIRST_WORD: usize = 6;

/// A CIE 1931 coordinate in units of 0.00002.
fn chromaticity(v: f64) -> u16 {
    in_units(v.clamp(0.0, 1.0), 0.00002)
}

/// `value` in multiples of `unit`, rounded; saturating, NaN as 0 (`as` casts so).
fn in_units(value: f64, unit: f64) -> u16 {
    (value / unit).round() as u16
}

impl fmt::Display for HdrStaticMetadata {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let eotf = match self.eotf {
            0 => "SDR",
            1 => "HDR-gamma",
            Self::EOTF_ST2084 => "ST2084",
            3 => "HLG",
            _ => "unknown",
        };
        let xy = |(x, y): (u16, u16)| {
            format!(
                "({:.5},{:.5})",
                f64::from(x) / 50_000.0,
                f64::from(y) / 50_000.0
            )
        };
        let [r, g, b] = self.primaries;
        write!(
            f,
            "eotf={eotf} primaries=R{} G{} B{} white={} mastering={}/{:.4} max_cll={} max_fall={}",
            xy(r),
            xy(g),
            xy(b),
            xy(self.white_point),
            self.max_mastering_luminance,
            f64::from(self.min_mastering_luminance) / 10_000.0,
            self.max_cll,
            self.max_fall
        )
    }
}

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use drm_ffi::{hdr_metadata_infoframe, hdr_output_metadata};

    use super::*;

    fn u16_at(blob: &[u8], at: usize) -> u16 {
        u16::from_ne_bytes([blob[at], blob[at + 1]])
    }

    /// The plan's fallback when the EDID states no luminance (M1b 3), which is hdr-probe's
    /// metadata.
    fn fallback() -> HdrStaticMetadata {
        HdrStaticMetadata::bt2020_pq(1000.0, 400.0, 0.005)
    }

    #[test]
    fn the_blob_has_the_kernels_layout() {
        assert_eq!(size_of::<hdr_output_metadata>(), BLOB_SIZE);
        let frame = offset_of!(hdr_output_metadata, __bindgen_anon_1);
        let m = HdrStaticMetadata {
            max_cll: 1107,
            max_fall: 972,
            min_mastering_luminance: 1064,
            ..fallback()
        };
        let blob = m.to_blob();
        assert_eq!(u32::from_ne_bytes(blob[0..4].try_into().unwrap()), 0);
        assert_eq!(
            blob[frame + offset_of!(hdr_metadata_infoframe, eotf)],
            m.eotf
        );
        assert_eq!(
            blob[frame + offset_of!(hdr_metadata_infoframe, metadata_type)],
            0
        );
        let primaries = frame + offset_of!(hdr_metadata_infoframe, display_primaries);
        for (i, (x, y)) in m.primaries.iter().enumerate() {
            assert_eq!(u16_at(&blob, primaries + 4 * i), *x);
            assert_eq!(u16_at(&blob, primaries + 4 * i + 2), *y);
        }
        let white = frame + offset_of!(hdr_metadata_infoframe, white_point);
        assert_eq!(
            (u16_at(&blob, white), u16_at(&blob, white + 2)),
            m.white_point
        );
        let at = |o: usize| u16_at(&blob, frame + o);
        assert_eq!(
            at(offset_of!(
                hdr_metadata_infoframe,
                max_display_mastering_luminance
            )),
            m.max_mastering_luminance
        );
        assert_eq!(
            at(offset_of!(
                hdr_metadata_infoframe,
                min_display_mastering_luminance
            )),
            m.min_mastering_luminance
        );
        assert_eq!(at(offset_of!(hdr_metadata_infoframe, max_cll)), m.max_cll);
        assert_eq!(at(offset_of!(hdr_metadata_infoframe, max_fall)), m.max_fall);
        assert_eq!(&blob[30..], [0, 0]);
    }

    #[test]
    fn the_fallback_is_bt2020_d65_pq_at_1000_nits() {
        assert_eq!(
            fallback(),
            HdrStaticMetadata {
                eotf: 2,
                primaries: [(35400, 14600), (8500, 39850), (6550, 2300)],
                white_point: (15635, 16450),
                max_mastering_luminance: 1000,
                min_mastering_luminance: 50,
                max_cll: 1000,
                max_fall: 400,
            }
        );
    }

    /// DP-2's EDID (S3): 1107.1, 972.2 and 0.1064 cd/m². The maximum is also MaxCLL, the
    /// minimum is in 0.0001 cd/m² (not wlroots' 0.0001 of that).
    #[test]
    fn the_luminance_of_this_monitor_rounds_to_the_units_of_each_field() {
        let m = HdrStaticMetadata::bt2020_pq(1107.1, 972.2, 0.1064);

        assert_eq!(
            (
                m.max_mastering_luminance,
                m.max_cll,
                m.max_fall,
                m.min_mastering_luminance
            ),
            (1107, 1107, 972, 1064)
        );
        assert_eq!((m.eotf, m.primaries, m.white_point), {
            let f = fallback();
            (f.eotf, f.primaries, f.white_point)
        });
    }

    #[test]
    fn luminance_out_of_a_fields_range_saturates() {
        let m = HdrStaticMetadata::bt2020_pq(100_000.0, -5.0, 7.0);
        assert_eq!(
            (
                m.max_mastering_luminance,
                m.max_fall,
                m.min_mastering_luminance
            ),
            (u16::MAX, 0, u16::MAX)
        );
        let m = HdrStaticMetadata::bt2020_pq(f64::NAN, f64::INFINITY, f64::NAN);
        assert_eq!(
            (
                m.max_mastering_luminance,
                m.max_fall,
                m.min_mastering_luminance
            ),
            (0, u16::MAX, 0)
        );
    }

    #[test]
    fn a_blob_reads_back_as_the_metadata_written() {
        let m = fallback();
        assert_eq!(HdrStaticMetadata::from_blob(&m.to_blob()), Ok(m));
        assert_eq!(
            m.to_string(),
            "eotf=ST2084 primaries=R(0.70800,0.29200) G(0.17000,0.79700) B(0.13100,0.04600) \
             white=(0.31270,0.32900) mastering=1000/0.0050 max_cll=1000 max_fall=400"
        );
    }

    #[test]
    fn blobs_of_another_size_or_type_are_refused() {
        assert_eq!(
            HdrStaticMetadata::from_blob(&[0; 30]),
            Err(MetadataBlobError::Size(30))
        );
        let mut blob = fallback().to_blob();
        blob[0] = 1;
        assert_eq!(
            HdrStaticMetadata::from_blob(&blob),
            Err(MetadataBlobError::Type(1))
        );
        let mut blob = fallback().to_blob();
        blob[5] = 1;
        assert_eq!(
            HdrStaticMetadata::from_blob(&blob),
            Err(MetadataBlobError::Type(1))
        );
    }
}
