// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m5a-plan V1): this desk's monitors' EDIDs, and a table of made EDIDs, each with the
//! one fact it tests.

use super::*;
use VrrRangeError::BrokenDisplayId;

const EDID_HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
/// The features bit of continuous frequency (EDID 1.4 3.6.4).
const CONTINUOUS: u8 = 0x01;
/// The range limits only kind of a display range limits descriptor (byte 10).
const LIMITS_ONLY: u8 = 0x01;
const DEFAULT_GTF: u8 = 0x00;

fn fixture(connector: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/edid/{connector}.bin",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A display range limits descriptor: `offsets` (byte 4), `min` and `max` Hz, and the kind.
fn range_descriptor(offsets: u8, min: u8, max: u8, kind: u8) -> [u8; 18] {
    let mut d = [0x20u8; 18];
    d[..5].copy_from_slice(&[0, 0, 0, 0xfd, offsets]);
    d[5..11].copy_from_slice(&[min, max, 30, 160, 60, kind]);
    d[11] = 0x0a;
    d
}

/// A dummy descriptor (tag 0x10).
fn dummy() -> [u8; 18] {
    let mut d = [0u8; 18];
    d[3] = 0x10;
    d
}

/// The checksum byte that makes `block` sum to 0 mod 256.
fn sealed(mut block: Vec<u8>) -> Vec<u8> {
    let sum = block[..127].iter().fold(0u8, |s, &b| s.wrapping_add(b));
    block[127] = sum.wrapping_neg();
    block
}

/// A base block of EDID 1.`revision`, with `features` and `descriptors` in its four
/// descriptor slots (dummies after them), announcing `extensions` extension blocks.
fn base(revision: u8, features: u8, descriptors: &[[u8; 18]], extensions: u8) -> Vec<u8> {
    let mut block = vec![0u8; 128];
    block[..8].copy_from_slice(&EDID_HEADER);
    block[8..10].copy_from_slice(&[0x04, 0x43]);
    block[0x12] = 1;
    block[0x13] = revision;
    block[0x14] = 0xb5;
    block[0x18] = features;
    for slot in 0..4 {
        let descriptor = descriptors.get(slot).copied().unwrap_or_else(dummy);
        block[54 + 18 * slot..72 + 18 * slot].copy_from_slice(&descriptor);
    }
    block[126] = extensions;
    sealed(block)
}

/// An EDID 1.4 base block that states continuous frequency and the range `min`-`max` Hz.
fn edid14(min: u8, max: u8, extensions: u8) -> Vec<u8> {
    base(
        4,
        CONTINUOUS,
        &[range_descriptor(0, min, max, LIMITS_ONLY)],
        extensions,
    )
}

/// A CTA extension whose detailed timing area holds `descriptors`.
fn cta(descriptors: &[[u8; 18]]) -> Vec<u8> {
    let mut block = vec![0u8; 128];
    block[..4].copy_from_slice(&[0x02, 0x03, 4, 0]);
    for (i, d) in descriptors.iter().enumerate() {
        block[4 + 18 * i..22 + 18 * i].copy_from_slice(d);
    }
    sealed(block)
}

/// A DisplayID extension of `version` (0x13 is 1.3, 0x20 2.0) whose section holds
/// `blocks`, with the section's checksum right.
fn displayid(version: u8, blocks: &[u8]) -> Vec<u8> {
    let mut block = vec![0u8; 128];
    block[0] = 0x70;
    let len = u8::try_from(blocks.len()).unwrap();
    block[1..5].copy_from_slice(&[version, len, 0, 0]);
    block[5..5 + blocks.len()].copy_from_slice(blocks);
    let sum = block[1..5 + blocks.len()]
        .iter()
        .fold(0u8, |s, &b| s.wrapping_add(b));
    block[5 + blocks.len()] = sum.wrapping_neg();
    sealed(block)
}

/// An Adaptive-Sync descriptor of a native panel range (or not) of `min`-`max` Hz.
fn sync_descriptor(native: bool, min: u8, max: u16) -> [u8; 6] {
    let stated = max - 1;
    [
        u8::from(native),
        0,
        min,
        stated.to_le_bytes()[0],
        stated.to_le_bytes()[1] & 0x03,
        0,
    ]
}

/// An Adaptive-Sync data block (tag 0x2B) of `descriptors`.
fn adaptive_sync(descriptors: &[[u8; 6]]) -> Vec<u8> {
    let payload: Vec<u8> = descriptors.concat();
    [vec![0x2b, 0, u8::try_from(payload.len()).unwrap()], payload].concat()
}

fn range(min_hz: u16, max_hz: u16, source: VrrRangeSource) -> VrrRange {
    VrrRange {
        min_hz,
        max_hz,
        source,
    }
}

const EDID14: VrrRangeSource = VrrRangeSource::Edid14Range;
const DISPLAYID: VrrRangeSource = VrrRangeSource::DisplayIdAdaptiveSync;

/// This desk (drm_info, 2026-09-30; the EDIDs read 2026-10-04): DP-2 (IOC 27M2V, with
/// vrr_capable set) states 48-160 Hz in an EDID 1.4 range limits only descriptor with
/// continuous frequency (its DisplayID extension is 1.2, with timings only); DP-4 (BenQ
/// GW2480, vrr_capable 0) has a range descriptor but no continuous frequency; the AV
/// amplifier on HDMI-A-2 (no vrr_capable) has EDID 1.3.
#[test]
fn this_desks_monitors_state_one_range_from_dp2() {
    assert_eq!(
        vrr_range(&fixture("DP-2")),
        Ok(Some(range(48, 160, EDID14)))
    );
    assert_eq!(vrr_range(&fixture("DP-4")), Ok(None));
    assert_eq!(vrr_range(&fixture("HDMI-A-2")), Ok(None));
}

/// DP-2's modes (4K at 60, 143.998 and 30 Hz): VRR reaches the mode's refresh in the first
/// two; 30 Hz lies below the range.
#[test]
fn the_effective_maximum_is_the_lower_of_the_range_and_the_mode() {
    let dp2 = vrr_range(&fixture("DP-2")).unwrap().unwrap();

    assert_eq!(dp2.effective_max_mhz(143_998), Ok(143_998));
    assert_eq!(dp2.effective_max_mhz(60_000), Ok(60_000));
    assert_eq!(
        dp2.effective_max_mhz(30_000),
        Err(VrrRangeError::OutsideMode {
            range: dp2,
            refresh_mhz: 30_000
        })
    );
    let narrow = range(48, 144, EDID14);
    assert_eq!(
        narrow.effective_max_mhz(144_300),
        Ok(144_000),
        "144.3 Hz rounds to 144: inside, capped at the range"
    );
    assert_eq!(
        narrow.effective_max_mhz(165_000),
        Err(VrrRangeError::OutsideMode {
            range: narrow,
            refresh_mhz: 165_000
        }),
        "a maximum below the mode's refresh"
    );
    assert_eq!(narrow.effective_max_mhz(47_600), Ok(47_600), "rounds to 48");
}

#[test]
fn a_range_shows_its_bounds_and_its_source() {
    assert_eq!(
        range(48, 160, EDID14).to_string(),
        "48-160 Hz from edid-1.4"
    );
    assert_eq!(
        range(40, 360, DISPLAYID).to_string(),
        "40-360 Hz from displayid"
    );
}

/// The kernel's conditions (drm_get_monitor_range): EDID 1.4 or later, continuous
/// frequency, and a range limits only descriptor; the offsets add 255 Hz.
#[test]
fn an_edid14_range_is_read_as_the_kernel_reads_it() {
    let cases: [(&str, Vec<u8>, Option<VrrRange>); 6] = [
        ("EDID 1.4", edid14(48, 144, 0), Some(range(48, 144, EDID14))),
        (
            "EDID 1.3",
            base(
                3,
                CONTINUOUS,
                &[range_descriptor(0, 48, 144, LIMITS_ONLY)],
                0,
            ),
            None,
        ),
        (
            "no continuous frequency",
            base(4, 0x3a, &[range_descriptor(0, 48, 144, LIMITS_ONLY)], 0),
            None,
        ),
        (
            "a default GTF descriptor",
            base(
                4,
                CONTINUOUS,
                &[range_descriptor(0, 48, 144, DEFAULT_GTF)],
                0,
            ),
            None,
        ),
        (
            "the maximum's offset",
            base(
                4,
                CONTINUOUS,
                &[range_descriptor(0b10, 48, 105, LIMITS_ONLY)],
                0,
            ),
            Some(range(48, 360, EDID14)),
        ),
        (
            "both offsets",
            base(
                4,
                CONTINUOUS,
                &[range_descriptor(0b11, 1, 105, LIMITS_ONLY)],
                0,
            ),
            Some(range(256, 360, EDID14)),
        ),
    ];
    for (name, edid, expected) in cases {
        assert_eq!(vrr_range(&edid), Ok(expected), "{name}");
    }
}

/// The kernel walks the CTA extensions' detailed timing area too (drm_for_each_detailed_block).
#[test]
fn a_range_descriptor_in_a_cta_extension_counts() {
    let mut edid = base(4, CONTINUOUS, &[], 1);
    edid.extend(cta(&[range_descriptor(0, 40, 144, LIMITS_ONLY)]));

    assert_eq!(vrr_range(&edid), Ok(Some(range(40, 144, EDID14))));
}

/// DisplayID 1.3 and 2.x Adaptive-Sync blocks give their native panel range; a non-native
/// range and a DisplayID 1.2 section are not read.
#[test]
fn a_displayid_adaptive_sync_block_gives_its_native_range() {
    let block = adaptive_sync(&[
        sync_descriptor(false, 30, 90),
        sync_descriptor(true, 40, 360),
    ]);
    for version in [0x13, 0x20, 0x21] {
        let mut edid = base(4, 0, &[], 1);
        edid.extend(displayid(version, &block));

        assert_eq!(
            vrr_range(&edid),
            Ok(Some(range(40, 360, DISPLAYID))),
            "{version:#x}"
        );
    }
    let mut v12 = base(4, 0, &[], 1);
    v12.extend(displayid(0x12, &block));
    assert_eq!(vrr_range(&v12), Ok(None), "DisplayID 1.2");
    let mut non_native = base(4, 0, &[], 1);
    non_native.extend(displayid(
        0x20,
        &adaptive_sync(&[sync_descriptor(false, 30, 90)]),
    ));
    assert_eq!(vrr_range(&non_native), Ok(None), "a non-native range only");
}

/// Both sources stating the same range give it once, from the EDID 1.4 descriptor (the one
/// i915 drives); two that disagree are refused, as two 0xFD descriptors that disagree are.
#[test]
fn two_sources_must_agree() {
    let mut same = edid14(48, 144, 1);
    same.extend(displayid(
        0x20,
        &adaptive_sync(&[sync_descriptor(true, 48, 144)]),
    ));
    assert_eq!(vrr_range(&same), Ok(Some(range(48, 144, EDID14))));

    let mut disagreeing = edid14(48, 144, 1);
    disagreeing.extend(displayid(
        0x20,
        &adaptive_sync(&[sync_descriptor(true, 40, 144)]),
    ));
    assert_eq!(
        vrr_range(&disagreeing),
        Err(VrrRangeError::Conflict {
            first: range(48, 144, EDID14),
            second: range(40, 144, DISPLAYID),
        })
    );

    let mut two_descriptors = edid14(48, 144, 1);
    two_descriptors.extend(cta(&[range_descriptor(0, 48, 120, LIMITS_ONLY)]));
    assert_eq!(
        vrr_range(&two_descriptors),
        Err(VrrRangeError::Conflict {
            first: range(48, 144, EDID14),
            second: range(48, 120, EDID14),
        })
    );
}

#[test]
fn an_inverted_or_empty_range_is_refused() {
    assert_eq!(
        vrr_range(&edid14(144, 48, 0)),
        Err(VrrRangeError::Inverted(range(144, 48, EDID14)))
    );
    assert_eq!(
        vrr_range(&edid14(60, 60, 0)),
        Err(VrrRangeError::Inverted(range(60, 60, EDID14)))
    );
    assert_eq!(
        vrr_range(&edid14(0, 60, 0)),
        Err(VrrRangeError::Inverted(range(0, 60, EDID14)))
    );
    let mut edid = base(4, 0, &[], 1);
    edid.extend(displayid(
        0x20,
        &adaptive_sync(&[sync_descriptor(true, 200, 144)]),
    ));
    assert_eq!(
        vrr_range(&edid),
        Err(VrrRangeError::Inverted(range(200, 144, DISPLAYID)))
    );
}

/// An EDID shorter than a base block, without the header, cut inside a block, or with fewer
/// extension blocks than it announces is refused; a block after the announced ones (an
/// HDMI Forum override's) is not read.
#[test]
fn an_edid_of_the_wrong_length_is_refused() {
    let whole = edid14(48, 144, 0);
    assert_eq!(vrr_range(&[]), Err(VrrRangeError::NoBaseBlock));
    assert_eq!(vrr_range(&whole[..100]), Err(VrrRangeError::NoBaseBlock));
    let mut headless = whole.clone();
    headless[0] = 0x01;
    assert_eq!(vrr_range(&headless), Err(VrrRangeError::NoBaseBlock));

    let announcing_two = edid14(48, 144, 2);
    let mut one_extension = announcing_two.clone();
    one_extension.extend(cta(&[]));
    assert_eq!(
        vrr_range(&one_extension),
        Err(VrrRangeError::Length {
            len: 256,
            announced: 2
        })
    );
    let mut cut = edid14(48, 144, 1);
    cut.extend(&cta(&[])[..64]);
    assert_eq!(
        vrr_range(&cut),
        Err(VrrRangeError::Length {
            len: 192,
            announced: 1
        })
    );
    let mut more = whole.clone();
    more.extend(displayid(
        0x20,
        &adaptive_sync(&[sync_descriptor(true, 40, 90)]),
    ));
    assert_eq!(
        vrr_range(&more),
        Ok(Some(range(48, 144, EDID14))),
        "a block beyond the announced ones is not read"
    );
}

/// A DisplayID section longer than its extension block, a block that runs past the
/// section, and an Adaptive-Sync block of no whole number of descriptors are refused.
#[test]
fn a_broken_displayid_section_is_refused() {
    let broken = BrokenDisplayId { block: 1 };
    let mut long_section = base(4, 0, &[], 1);
    let mut ext = displayid(0x20, &adaptive_sync(&[sync_descriptor(true, 40, 90)]));
    ext[2] = 125;
    long_section.extend(sealed(ext));
    assert_eq!(
        vrr_range(&long_section),
        Err(broken),
        "a section past its block"
    );

    let mut cut_block = adaptive_sync(&[sync_descriptor(true, 40, 90)]);
    cut_block[2] = 12;
    let mut past_section = base(4, 0, &[], 1);
    past_section.extend(displayid(0x20, &cut_block));
    assert_eq!(
        vrr_range(&past_section),
        Err(broken),
        "a block past its section"
    );

    let mut short = adaptive_sync(&[sync_descriptor(true, 40, 90)]);
    short.pop();
    short[2] = 5;
    let mut short_block = base(4, 0, &[], 1);
    short_block.extend(displayid(0x20, &short));
    assert_eq!(vrr_range(&short_block), Err(broken), "a short descriptor");
}

/// CP-M5a-1 C4-2: a section that ends in one or two bytes of a block header that are not all
/// zero holds a block cut short, and is refused; zeros there are padding (edid-decode reads
/// them so), also after an empty block of zeros, and the section is read.
#[test]
fn a_section_ending_in_a_cut_block_header_is_refused_and_zero_padding_is_not() {
    let sync = adaptive_sync(&[sync_descriptor(true, 40, 90)]);
    let section = |tail: &[u8]| {
        let mut edid = base(4, 0, &[], 1);
        edid.extend(displayid(0x20, &[&sync[..], tail].concat()));
        edid
    };

    for tail in [&[0x2b][..], &[0x2b, 0], &[0, 3], &[0, 0, 0, 7]] {
        assert_eq!(
            vrr_range(&section(tail)),
            Err(BrokenDisplayId { block: 1 }),
            "{tail:?}"
        );
    }
    for tail in [&[][..], &[0], &[0, 0], &[0, 0, 0, 0]] {
        assert_eq!(
            vrr_range(&section(tail)),
            Ok(Some(range(40, 90, DISPLAYID))),
            "{tail:?}"
        );
    }
}

/// A DisplayID section whose own checksum fails is not read, as the kernel reads none.
#[test]
fn a_displayid_section_with_a_wrong_checksum_is_not_read() {
    let mut edid = edid14(48, 144, 1);
    let mut ext = displayid(0x20, &adaptive_sync(&[sync_descriptor(true, 40, 90)]));
    ext[5 + 9] ^= 0x01;
    edid.extend(sealed(ext));

    assert_eq!(vrr_range(&edid), Ok(Some(range(48, 144, EDID14))));
}

/// The descriptor's size is 6 bytes and the block's bits 6:4 more (DisplayID 2.1); the
/// maximum takes two more bits from its next byte.
#[test]
fn larger_descriptors_and_maxima_past_255_are_read() {
    let mut descriptor = sync_descriptor(true, 48, 500).to_vec();
    descriptor.push(0xee);
    let block = [vec![0x2b, 0x10, 7], descriptor].concat();
    let mut edid = base(4, 0, &[], 1);
    edid.extend(displayid(0x20, &block));

    assert_eq!(vrr_range(&edid), Ok(Some(range(48, 500, DISPLAYID))));
}

#[test]
fn hdmi_forum_vrr_limits() {
    let block = |lo, hi, end| {
        let mut bytes = vec![0; 128];
        bytes[..16].copy_from_slice(&[
            2, 3, end, 0, 0x20, 0x6a, 0xd8, 0x5d, 0xc4, 1, 120, 128, 0, 0, lo, hi,
        ]);
        sealed(bytes)
    };
    let read = |lo, hi, end| vrr_range(&[base(3, 0, &[], 1), block(lo, hi, end)].concat());
    assert_eq!(
        read(48, 144, 16),
        Ok(Some(VrrRange {
            min_hz: 48,
            max_hz: 144,
            source: VrrRangeSource::HdmiForum
        }))
    );
    assert_eq!(read(48 | 64, 104, 16).unwrap().unwrap().max_hz, 360);
    assert_eq!(read(48, 144, 15), Ok(None));
    assert_eq!(read(0, 0, 16), Ok(None));
    assert!(matches!(read(48, 40, 16), Err(VrrRangeError::Inverted(_))));
    assert!(matches!(
        vrr_range(&[edid14(48, 120, 1), block(48, 144, 16)].concat()),
        Err(VrrRangeError::Conflict { .. })
    ));
}
