// SPDX-License-Identifier: GPL-3.0-or-later
//! The HDR static metadata data block of an EDID's CTA-861 extension (CTA-861-G 7.5.13):
//! which EOTFs the sink takes and the content luminance it asks for, for the probe's log.

use std::fmt;

/// What the sink's HDR static metadata data block says.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HdrSink {
    /// ET_0..ET_5: traditional SDR, traditional HDR, SMPTE ST 2084, HLG, reserved.
    pub(crate) eotfs: u8,
    /// Desired content max luminance, cd/m².
    pub(crate) max_luminance: Option<f64>,
    /// Desired content max frame-average luminance, cd/m².
    pub(crate) max_frame_average: Option<f64>,
    /// Desired content min luminance, cd/m².
    pub(crate) min_luminance: Option<f64>,
}

impl HdrSink {
    pub(crate) fn takes_pq(&self) -> bool {
        self.eotfs & 0b0100 != 0
    }
}

/// The HDR static metadata block of `edid`, if it has a CTA extension with one.
pub(crate) fn hdr_sink(edid: &[u8]) -> Option<HdrSink> {
    let extensions = usize::from(*edid.get(126)?);
    (1..=extensions)
        .filter_map(|i| edid.get(BLOCK * i..BLOCK * (i + 1)))
        .filter(|ext| ext[0] == CTA_EXTENSION)
        .find_map(hdr_block)
}

const BLOCK: usize = 128;
const CTA_EXTENSION: u8 = 0x02;
const TAG_EXTENDED: u8 = 7;
const EXTENDED_HDR_STATIC_METADATA: u8 = 0x06;

/// The HDR static metadata block among the data blocks of one CTA extension, which run from
/// byte 4 to the detailed timings' offset in byte 2.
fn hdr_block(ext: &[u8]) -> Option<HdrSink> {
    let end = usize::from(ext[2]).min(ext.len());
    let mut at = 4;
    while at < end {
        let tag = ext[at] >> 5;
        let len = usize::from(ext[at] & 0x1f);
        let data = ext
            .get(at + 1..at + 1 + len)
            .filter(|_| at + 1 + len <= end)?;
        if tag == TAG_EXTENDED
            && data.first() == Some(&EXTENDED_HDR_STATIC_METADATA)
            && data.len() >= 3
        {
            let code = |i: usize| data.get(i).copied();
            let max_luminance = code(3).map(luminance);
            let min_luminance = match (max_luminance, code(5)) {
                (Some(max), Some(cv)) => Some(max * (f64::from(cv) / 255.0).powi(2) / 100.0),
                _ => None,
            };
            return Some(HdrSink {
                eotfs: data[1],
                max_luminance,
                max_frame_average: code(4).map(luminance),
                min_luminance,
            });
        }
        at += 1 + len;
    }
    None
}

/// CTA-861-G: a luminance code value CV means 50 · 2^(CV/32) cd/m².
fn luminance(code: u8) -> f64 {
    50.0 * 2f64.powf(f64::from(code) / 32.0)
}

impl fmt::Display for HdrSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = ["sdr", "hdr-gamma", "pq", "hlg"];
        let eotfs: Vec<&str> = names
            .iter()
            .enumerate()
            .filter(|(i, _)| self.eotfs & 1 << i != 0)
            .map(|(_, n)| *n)
            .collect();
        write!(f, "eotfs=[{}]", eotfs.join(", "))?;
        if let Some(max) = self.max_luminance {
            write!(f, " max_luminance={max:.1}")?;
        }
        if let Some(average) = self.max_frame_average {
            write!(f, " max_frame_average={average:.1}")?;
        }
        if let Some(min) = self.min_luminance {
            write!(f, " min_luminance={min:.4}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A base block that announces `extensions` extension blocks.
    fn base_block(extensions: u8) -> Vec<u8> {
        let mut block = vec![0u8; 128];
        block[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        block[126] = extensions;
        block
    }

    /// A CTA extension whose data block collection is `blocks`.
    fn cta_extension(blocks: &[u8]) -> Vec<u8> {
        let mut ext = vec![0u8; 128];
        ext[0] = 0x02;
        ext[1] = 0x03;
        ext[2] = u8::try_from(4 + blocks.len()).unwrap();
        ext[4..4 + blocks.len()].copy_from_slice(blocks);
        ext
    }

    const VIDEO_BLOCK: [u8; 3] = [0x42, 0x10, 0x61];

    #[test]
    fn finds_the_hdr_block_after_other_blocks_of_the_cta_extension() {
        let hdr = [0xe6, 0x06, 0b0000_1101, 0x01, 0x60, 0x50, 0x40];
        let mut edid = base_block(1);
        edid.extend(cta_extension(&[&VIDEO_BLOCK[..], &hdr[..]].concat()));
        let sink = hdr_sink(&edid).unwrap();
        assert_eq!(sink.eotfs, 0b1101);
        assert!(sink.takes_pq());
        assert!((sink.max_luminance.unwrap() - 400.0).abs() < 1e-9);
        assert!((sink.max_frame_average.unwrap() - 282.842_712).abs() < 1e-3);
        assert!(
            (sink.min_luminance.unwrap() - 400.0 * (64.0f64 / 255.0).powi(2) / 100.0).abs() < 1e-9
        );
        assert_eq!(
            sink.to_string(),
            "eotfs=[sdr, pq, hlg] max_luminance=400.0 max_frame_average=282.8 min_luminance=0.2520"
        );
    }

    #[test]
    fn luminance_bytes_are_optional() {
        let hdr = [0xe3, 0x06, 0b0000_0101, 0x01];
        let mut edid = base_block(1);
        edid.extend(cta_extension(&hdr));
        let sink = hdr_sink(&edid).unwrap();
        assert_eq!(
            (
                sink.max_luminance,
                sink.max_frame_average,
                sink.min_luminance
            ),
            (None, None, None)
        );
        assert_eq!(sink.to_string(), "eotfs=[sdr, pq]");
    }

    #[test]
    fn an_edid_without_a_cta_extension_or_hdr_block_has_none() {
        assert_eq!(hdr_sink(&base_block(0)), None);
        let mut edid = base_block(1);
        edid.extend(cta_extension(&VIDEO_BLOCK));
        assert_eq!(hdr_sink(&edid), None);
        assert_eq!(hdr_sink(&[]), None);
    }

    #[test]
    fn a_block_running_past_the_collection_is_ignored() {
        let mut edid = base_block(1);
        let mut ext = cta_extension(&[0xe6, 0x06, 0x05]);
        ext[2] = 7;
        edid.extend(ext);
        assert_eq!(hdr_sink(&edid), None);
    }

    #[test]
    fn an_announced_extension_that_is_missing_is_ignored() {
        assert_eq!(hdr_sink(&base_block(2)), None);
    }
}
