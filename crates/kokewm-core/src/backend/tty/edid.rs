// SPDX-License-Identifier: GPL-3.0-or-later
//! What a sink's EDID says: which monitor it is (the vendor and product block and the display
//! descriptors of the base block, VESA E-EDID 1.4 3.4 and 3.10.3), and about HDR (the HDR
//! static metadata data block of its CTA-861 extension, CTA-861-G 7.5.13, with the EOTFs the
//! sink takes and the content luminance it asks for; ported from hdr-probe's `edid.rs`, M1a
//! stage 4), the chromaticities of its base block (VESA E-EDID 1.4 3.7, m5b-plan W6), and
//! the refresh range it states for variable refresh ([`vrr`], m5a-plan V1).

use std::fmt;

use crate::output::configure::HeadIdentity;

pub(crate) mod vrr;

/// What the sink's HDR static metadata data block says.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HdrSink {
    /// ET_0..ET_5: traditional SDR, traditional HDR, SMPTE ST 2084, HLG, reserved.
    pub(crate) eotfs: u8,
    /// Desired content max luminance, cd/m² (none where the block leaves it out or states
    /// code 0).
    pub(crate) max_luminance: Option<f64>,
    /// Desired content max frame-average luminance, cd/m² (none as for the maximum).
    pub(crate) max_frame_average: Option<f64>,
    /// Desired content min luminance, cd/m² (the block states it relative to the maximum,
    /// so only with one).
    pub(crate) min_luminance: Option<f64>,
}

impl HdrSink {
    /// Whether the sink takes SMPTE ST 2084 (PQ).
    pub(crate) fn takes_pq(&self) -> bool {
        self.eotfs & 0b0100 != 0
    }
}

/// The HDR static metadata block of `edid`, if it has a CTA extension with one that lists
/// static metadata type 1 (the only type HDR_OUTPUT_METADATA carries; Mutter takes no other
/// either). A block that runs past its data block collection, one that does not list type
/// 1, or an extension the base block announces but the EDID lacks, counts as none.
///
/// The blocks' checksums are not checked: the EDID comes from the kernel's EDID property,
/// and the kernel drops an EDID whose base block is broken, and an extension whose checksum
/// is wrong, except a CTA extension, which it keeps on purpose and reads its own HDR sink
/// from (drm_edid.c); refusing it here would be stricter than the kernel, and could lose
/// HDR behind a switch or an amplifier that rewrites the CTA extension.
pub(crate) fn hdr_sink(edid: &[u8]) -> Option<HdrSink> {
    let extensions = usize::from(*edid.get(126)?);
    (1..=extensions)
        .filter_map(|i| edid.get(BLOCK * i..BLOCK * (i + 1)))
        .filter(|ext| ext[0] == CTA_EXTENSION)
        .find_map(hdr_block)
}

/// Which monitor `connector` shows, from its EDID's base block (m2-plan 3.23): the PNP
/// manufacturer id as the make; the monitor name, else the product code (`0x` and four hex
/// digits), as the model; the serial number string, else a serial number other than 0 (`0x`
/// and eight hex digits), else nothing, as the serial. Without a base block (too short, or
/// not starting with the EDID header) the make, model and serial are empty, and only the
/// connector tells the monitor apart, as it also does for two monitors of one model without
/// a serial.
pub(crate) fn head_identity(connector: &str, edid: &[u8]) -> HeadIdentity {
    let mut identity = HeadIdentity {
        make: String::new(),
        model: String::new(),
        serial: String::new(),
        connector: connector.to_owned(),
    };
    let Some(base) = edid.get(..BLOCK).filter(|base| base[..8] == HEADER) else {
        return identity;
    };
    let manufacturer = u16::from_be_bytes([base[8], base[9]]);
    identity.make = [10, 5, 0]
        .into_iter()
        .map(|shift| match (manufacturer >> shift) & 0x1f {
            letter @ 1..=26 => char::from(b'@' + letter as u8),
            _ => '?',
        })
        .collect();
    let product = u16::from_le_bytes([base[10], base[11]]);
    let serial_number = u32::from_le_bytes([base[12], base[13], base[14], base[15]]);
    let text = |tag: u8| {
        (0..4)
            .map(|slot| &base[54 + 18 * slot..72 + 18 * slot])
            .find(|descriptor| descriptor[..2] == [0, 0] && descriptor[3] == tag)
            .map(|descriptor| descriptor_text(&descriptor[5..]))
            .filter(|text| !text.is_empty())
    };
    identity.model = text(MONITOR_NAME).unwrap_or_else(|| format!("0x{product:04X}"));
    identity.serial = text(MONITOR_SERIAL)
        .or_else(|| (serial_number != 0).then(|| format!("0x{serial_number:08X}")))
        .unwrap_or_default();
    identity
}

/// The CIE 1931 xy chromaticities a base block states for the display's red, green and blue
/// primaries and its white point, as read: nothing checks that they make a color space
/// (`app::tty::color::edid_primaries` does).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Chromaticities {
    pub(crate) red: [f64; 2],
    pub(crate) green: [f64; 2],
    pub(crate) blue: [f64; 2],
    pub(crate) white: [f64; 2],
}

/// The chromaticities of `edid`'s base block; none without a base block (too short, or not
/// starting with the EDID header).
pub(crate) fn chromaticities(edid: &[u8]) -> Option<Chromaticities> {
    let base = edid.get(..BLOCK).filter(|base| base[..8] == HEADER)?;
    // E-EDID 1.4 3.7: a 10-bit code over 1024 per coordinate, its top 8 bits in bytes 27-34
    // and its low 2 bits in byte 25 (Rx Ry Gx Gy, from bit 7 down) or 26 (Bx By Wx Wy).
    let code = |high: usize, low: u8, shift: u8| {
        let code = u16::from(base[high]) << 2 | u16::from(low >> shift & 0b11);
        f64::from(code) / 1024.0
    };
    let xy =
        |high: usize, low: u8, shift: u8| [code(high, low, shift + 2), code(high + 1, low, shift)];
    let (red_green, blue_white) = (base[25], base[26]);
    Some(Chromaticities {
        red: xy(27, red_green, 4),
        green: xy(29, red_green, 0),
        blue: xy(31, blue_white, 4),
        white: xy(33, blue_white, 0),
    })
}

impl fmt::Display for Chromaticities {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [red, green, blue, white] = [self.red, self.green, self.blue, self.white];
        write!(
            f,
            "red=({:.4}, {:.4}) green=({:.4}, {:.4}) blue=({:.4}, {:.4}) white=({:.4}, {:.4})",
            red[0], red[1], green[0], green[1], blue[0], blue[1], white[0], white[1]
        )
    }
}

const HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
const MONITOR_SERIAL: u8 = 0xff;
const MONITOR_NAME: u8 = 0xfc;

/// The text of a display descriptor: up to its line feed, printable ASCII (anything else
/// as `?`), without the spaces around it.
fn descriptor_text(bytes: &[u8]) -> String {
    let text: String = bytes
        .iter()
        .take_while(|&&byte| byte != b'\n')
        .map(|&byte| match byte {
            b' '..=b'~' => char::from(byte),
            _ => '?',
        })
        .collect();
    text.trim().to_owned()
}

const BLOCK: usize = 128;
const CTA_EXTENSION: u8 = 0x02;
const TAG_EXTENDED: u8 = 7;
const EXTENDED_HDR_STATIC_METADATA: u8 = 0x06;
/// SM_0 of the block's static metadata descriptor byte: the sink takes static metadata type 1.
const STATIC_METADATA_TYPE_1: u8 = 0x01;

/// The HDR static metadata block among the data blocks of one CTA extension, which run from
/// byte 4 to the detailed timings' offset in byte 2, if it lists static metadata type 1 (its
/// byte 4, `data[2]`); a block that does not counts as none.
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
            && data[2] & STATIC_METADATA_TYPE_1 != 0
        {
            let code = |i: usize| data.get(i).copied();
            // A luminance code of 0 states none, as libdisplay-info reads it (edid-decode
            // prints it as 50 cd/m²).
            let stated = |i: usize| code(i).filter(|&cv| cv != 0).map(luminance);
            let max_luminance = stated(3);
            let min_luminance = match (max_luminance, code(5)) {
                (Some(max), Some(cv)) => Some(max * (f64::from(cv) / 255.0).powi(2) / 100.0),
                _ => None,
            };
            return Some(HdrSink {
                eotfs: data[1],
                max_luminance,
                max_frame_average: stated(4),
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

    /// An EDID whose one extension is a CTA extension with `blocks`.
    fn edid_with(blocks: &[u8]) -> Vec<u8> {
        let mut edid = base_block(1);
        edid.extend(cta_extension(blocks));
        edid
    }

    const VIDEO_BLOCK: [u8; 3] = [0x42, 0x10, 0x61];

    fn close(actual: Option<f64>, expected: f64, tolerance: f64) -> bool {
        actual.is_some_and(|a| (a - expected).abs() < tolerance)
    }

    #[test]
    fn finds_the_hdr_block_after_other_blocks_of_the_cta_extension() {
        let hdr = [0xe6, 0x06, 0b0000_1101, 0x01, 0x60, 0x50, 0x40];
        let sink = hdr_sink(&edid_with(&[&VIDEO_BLOCK[..], &hdr[..]].concat())).unwrap();

        assert_eq!(sink.eotfs, 0b1101);
        assert!(sink.takes_pq());
        assert!(close(sink.max_luminance, 400.0, 1e-9));
        assert!(close(sink.max_frame_average, 282.842_712, 1e-3));
        assert!(close(
            sink.min_luminance,
            400.0 * (64.0f64 / 255.0).powi(2) / 100.0,
            1e-9
        ));
        assert_eq!(
            sink.to_string(),
            "eotfs=[sdr, pq, hlg] max_luminance=400.0 max_frame_average=282.8 min_luminance=0.2520"
        );
    }

    /// DP-2 on this machine (S3): SDR, HDR gamma and PQ, with the code values 143, 137 and
    /// 25 that hdr-probe logged as 1107.1, 972.2 and 0.1064 cd/m².
    #[test]
    fn the_block_of_this_monitor_gives_its_logged_luminance() {
        let sink = hdr_sink(&edid_with(&[0xe6, 0x06, 0b0000_0111, 0x01, 143, 137, 25])).unwrap();

        assert!(sink.takes_pq());
        assert_eq!(
            sink.to_string(),
            "eotfs=[sdr, hdr-gamma, pq] max_luminance=1107.1 max_frame_average=972.2 \
             min_luminance=0.1064"
        );
    }

    /// HDR_OUTPUT_METADATA carries static metadata type 1 only, so a block whose descriptor
    /// byte (SM_0..SM_7, CTA-861-G 7.5.13) does not list type 1 states no sink that takes
    /// it, whatever EOTFs it lists (B3-10; Mutter gates on the same bit). Every block of
    /// this machine's monitors lists type 1 (DP-2: 0x01).
    #[test]
    fn a_block_without_static_metadata_type_1_is_no_hdr_sink() {
        for descriptor in [0x00, 0b0000_0010, 0b1000_0000] {
            let block = [0xe6, 0x06, 0b0000_0101, descriptor, 143, 137, 25];

            assert_eq!(hdr_sink(&edid_with(&block)), None, "{descriptor:#04x}");
        }
        for descriptor in [0x01, 0b1000_0011] {
            let block = [0xe6, 0x06, 0b0000_0101, descriptor, 143, 137, 25];

            let sink = hdr_sink(&edid_with(&block));

            assert!(
                sink.is_some_and(|sink| sink.takes_pq()),
                "{descriptor:#04x}"
            );
        }
    }

    #[test]
    fn a_sink_without_pq_does_not_take_it() {
        let sink = hdr_sink(&edid_with(&[0xe3, 0x06, 0b0000_1011, 0x01])).unwrap();

        assert!(!sink.takes_pq());
        assert_eq!(sink.to_string(), "eotfs=[sdr, hdr-gamma, hlg]");
    }

    #[test]
    fn luminance_bytes_are_optional() {
        let sink = hdr_sink(&edid_with(&[0xe3, 0x06, 0b0000_0101, 0x01])).unwrap();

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

    /// The minimum is a fraction of the maximum, so a block that ends after the frame
    /// average has a maximum and an average but no minimum.
    #[test]
    fn a_block_without_the_minimum_has_the_other_luminance() {
        let sink = hdr_sink(&edid_with(&[0xe5, 0x06, 0b0000_0101, 0x01, 143, 137])).unwrap();

        assert!(close(sink.max_luminance, 1107.1, 0.05));
        assert!(close(sink.max_frame_average, 972.2, 0.05));
        assert_eq!(sink.min_luminance, None);
    }

    /// A peak or frame-average byte of 0 states no luminance (not 50 cd/m²), and without a
    /// peak there is no minimum either.
    #[test]
    fn a_zero_luminance_byte_states_no_luminance() {
        let zeros = hdr_sink(&edid_with(&[0xe6, 0x06, 0b0000_0101, 0x01, 0, 0, 0])).unwrap();
        assert_eq!(
            (
                zeros.max_luminance,
                zeros.max_frame_average,
                zeros.min_luminance
            ),
            (None, None, None)
        );
        assert_eq!(zeros.to_string(), "eotfs=[sdr, pq]");

        let no_peak = hdr_sink(&edid_with(&[0xe6, 0x06, 0b0000_0101, 0x01, 0, 137, 25])).unwrap();
        assert_eq!(no_peak.max_luminance, None);
        assert!(close(no_peak.max_frame_average, 972.2, 0.05));
        assert_eq!(no_peak.min_luminance, None);
    }

    #[test]
    fn an_edid_without_a_cta_extension_or_hdr_block_has_none() {
        assert_eq!(hdr_sink(&base_block(0)), None);
        assert_eq!(hdr_sink(&edid_with(&VIDEO_BLOCK)), None);
        assert_eq!(hdr_sink(&[]), None);
        let mut not_cta = edid_with(&[0xe6, 0x06, 0b0000_0101, 0x01, 143, 137, 25]);
        not_cta[128] = 0x70;
        assert_eq!(hdr_sink(&not_cta), None, "a DisplayID extension");
    }

    /// An extended block too short for the EOTF and descriptor bytes is skipped; one that
    /// says it has more bytes than the data block collection holds ends the search.
    #[test]
    fn a_broken_block_is_not_read() {
        assert_eq!(hdr_sink(&edid_with(&[0xe2, 0x06, 0b0000_0101])), None);
        assert_eq!(hdr_sink(&edid_with(&[0xe6, 0x06, 0b0000_0101])), None);
        assert_eq!(
            hdr_sink(&edid_with(&[0xe9, 0x06, 0b0000_0101, 0x01, 143])),
            None,
            "a block longer than the collection"
        );
    }

    fn fixture(connector: &str) -> Vec<u8> {
        let path = format!(
            "{}/tests/fixtures/edid/{connector}.bin",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn identity(make: &str, model: &str, serial: &str, connector: &str) -> HeadIdentity {
        HeadIdentity {
            make: make.into(),
            model: model.into(),
            serial: serial.into(),
            connector: connector.into(),
        }
    }

    /// The three monitors of this machine (their serials masked in the fixtures): DP-2 has a
    /// serial string, DP-4 a serial string and a serial number, the AV amplifier on HDMI-A-2
    /// neither.
    #[test]
    fn the_monitors_of_this_machine_are_told_apart_by_their_edids() {
        assert_eq!(
            head_identity("DP-2", &fixture("DP-2")),
            identity("IOC", "27M2V", "MASKEDSERIAL2", "DP-2")
        );
        assert_eq!(
            head_identity("DP-4", &fixture("DP-4")),
            identity("BNQ", "BenQ GW2480", "MASKEDSERIAL4", "DP-4")
        );
        assert_eq!(
            head_identity("HDMI-A-2", &fixture("HDMI-A-2")),
            identity("ONK", "HTX-22HDX", "", "HDMI-A-2")
        );
    }

    /// Two panels of the same model without a serial are the same but for the connector.
    #[test]
    fn two_panels_without_a_serial_differ_by_their_connector() {
        let edid = fixture("HDMI-A-2");
        let first = head_identity("HDMI-A-1", &edid);
        let second = head_identity("HDMI-A-2", &edid);

        assert_ne!(first, second);
        assert_eq!(
            (&first.make, &first.model, &first.serial),
            (&second.make, &second.model, &second.serial)
        );
    }

    /// A base block of manufacturer `ABC` (0x0443), product 0x1234 and serial number
    /// `serial`, with `descriptors` (tag, text) in the display descriptor slots.
    fn base_with(serial: u32, descriptors: &[(u8, &[u8])]) -> Vec<u8> {
        let mut block = base_block(0);
        block[8..10].copy_from_slice(&[0x04, 0x43]);
        block[10..12].copy_from_slice(&0x1234u16.to_le_bytes());
        block[12..16].copy_from_slice(&serial.to_le_bytes());
        for (slot, (tag, text)) in descriptors.iter().enumerate() {
            let at = 54 + 18 * slot;
            block[at + 3] = *tag;
            block[at + 5..at + 5 + text.len()].copy_from_slice(text);
        }
        block
    }

    #[test]
    fn a_monitor_without_a_name_or_a_serial_string_is_named_by_its_codes() {
        assert_eq!(
            head_identity("DP-1", &base_with(0x42, &[])),
            identity("ABC", "0x1234", "0x00000042", "DP-1")
        );
        assert_eq!(
            head_identity("DP-1", &base_with(0, &[])),
            identity("ABC", "0x1234", "", "DP-1"),
            "a serial number of 0 states none"
        );
    }

    /// The text of a descriptor ends at its line feed; padding and surrounding spaces go, and
    /// a byte that is not printable ASCII becomes `?`.
    #[test]
    fn descriptor_text_ends_at_the_line_feed() {
        let edid = base_with(
            7,
            &[
                (0xfe, b"ignored text "),
                (0xfc, b" Panel\xe9 X\n   "),
                (0xff, b"SN 01\n       "),
            ],
        );
        assert_eq!(
            head_identity("eDP-1", &edid),
            identity("ABC", "Panel? X", "SN 01", "eDP-1")
        );
    }

    #[test]
    fn a_blank_name_or_serial_string_counts_as_none() {
        let edid = base_with(9, &[(0xfc, b"\n            "), (0xff, b"   \n         ")]);
        assert_eq!(
            head_identity("DP-3", &edid),
            identity("ABC", "0x1234", "0x00000009", "DP-3")
        );
    }

    /// Without a base block only the connector tells the monitor apart.
    #[test]
    fn an_edid_without_a_base_block_names_only_the_connector() {
        let mut bad_header = base_with(1, &[(0xfc, b"Name\n")]);
        bad_header[0] = 0x01;
        for edid in [&[][..], &base_with(1, &[])[..100], &bad_header[..]] {
            assert_eq!(head_identity("DP-1", edid), identity("", "", "", "DP-1"));
        }
    }

    /// `code / 1024` of 10-bit `code`.
    fn xy(x: u16, y: u16) -> [f64; 2] {
        [f64::from(x) / 1024.0, f64::from(y) / 1024.0]
    }

    /// The chromaticities of this machine's three monitors, as 10-bit codes over 1024
    /// (edid-decode prints the same values cut to 4 decimals): DP-2 a wide-gamut panel,
    /// DP-4 and the AV amplifier on HDMI-A-2 near BT.709, all three a white near D65.
    #[test]
    fn the_monitors_of_this_machine_state_their_chromaticities() {
        let white = xy(321, 337);
        assert_eq!(
            chromaticities(&fixture("DP-2")),
            Some(Chromaticities {
                red: xy(703, 311),
                green: xy(212, 756),
                blue: xy(156, 45),
                white,
            })
        );
        assert_eq!(
            chromaticities(&fixture("DP-4")),
            Some(Chromaticities {
                red: xy(660, 348),
                green: xy(329, 625),
                blue: xy(159, 47),
                white,
            })
        );
        assert_eq!(
            chromaticities(&fixture("HDMI-A-2")),
            Some(Chromaticities {
                red: xy(667, 348),
                green: xy(327, 638),
                blue: xy(157, 62),
                white,
            })
        );
        assert_eq!(
            chromaticities(&fixture("DP-2")).unwrap().to_string(),
            "red=(0.6865, 0.3037) green=(0.2070, 0.7383) blue=(0.1523, 0.0439) \
             white=(0.3135, 0.3291)"
        );
    }

    /// E-EDID 1.4 3.7: bytes 27–34 hold the top 8 bits of Rx, Ry, Gx, Gy, Bx, By, Wx and Wy,
    /// byte 25 the low 2 bits of the red and green ones (Rx in bits 7–6) and byte 26 those of
    /// blue and white. Each code is a fraction of 1024: all ones is 1023/1024.
    #[test]
    fn the_low_bits_of_each_code_come_from_bytes_25_and_26() {
        let mut edid = base_block(0);
        edid[25] = 0b11_10_01_00;
        edid[26] = 0b00_01_10_11;
        edid[27..35].copy_from_slice(&[0xff, 0x80, 0x01, 0x00, 0x7f, 0x40, 0x50, 0x54]);

        assert_eq!(
            chromaticities(&edid),
            Some(Chromaticities {
                red: xy(1023, 514),
                green: xy(5, 0),
                blue: xy(508, 257),
                white: xy(322, 339),
            })
        );
    }

    /// Without a base block there are no chromaticities; zeros are read as zeros (whether
    /// they make a color space is not the parser's to say).
    #[test]
    fn an_edid_without_a_base_block_states_no_chromaticities() {
        let mut bad_header = base_block(0);
        bad_header[0] = 0x01;
        for edid in [&[][..], &base_block(0)[..34], &bad_header[..]] {
            assert_eq!(chromaticities(edid), None);
        }
        let zeros = chromaticities(&base_block(0)).expect("a base block");
        assert_eq!(zeros.red, [0.0, 0.0]);
        assert_eq!(zeros.white, [0.0, 0.0]);
    }

    #[test]
    fn an_announced_extension_that_is_missing_is_ignored() {
        assert_eq!(hdr_sink(&base_block(2)), None);
        let mut truncated = edid_with(&[0xe6, 0x06, 0b0000_0101, 0x01, 143, 137, 25]);
        truncated.truncate(200);
        assert_eq!(hdr_sink(&truncated), None);
    }
}
