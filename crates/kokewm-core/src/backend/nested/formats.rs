// SPDX-License-Identifier: GPL-3.0-or-later
//! The host's dmabuf feedback and the choice of the format kokeWM hands to the host. Pure.

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};

use crate::drm_modifiers::{I915_4_TILED_DG2_MC_CCS, I915_4_TILED_MTL_MC_CCS};

/// An event of `zwp_linux_dmabuf_feedback_v1`, in arrival order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FeedbackEvent {
    MainDevice(u64),
    TrancheTarget(u64),
    TrancheFlags(u32),
    TrancheFormats(Vec<u16>),
    TrancheDone,
    Done,
}

/// The formats of the host's main-device tranches, without INVALID.
#[derive(Clone, Debug)]
pub(crate) struct HostFormatTable {
    main_device: u64,
    formats: FormatSet,
}

/// The feedback's format table or events are malformed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FormatTableError {
    /// The table is not a whole number of 16-byte entries.
    #[error("the format table is {0} bytes, not a multiple of 16")]
    TableSize(usize),
    /// A tranche refers past the end of the table.
    #[error("format index {0} is outside the table")]
    Index(u16),
    /// The feedback has no main device.
    #[error("the feedback has no main device")]
    NoMainDevice,
}

const ENTRY_SIZE: usize = 16;

/// A finished tranche: its target device and format indices.
struct Tranche {
    target: Option<u64>,
    indices: Vec<u16>,
}

impl HostFormatTable {
    /// The bytes of a format table that a tranche can refer to: its u16 indices reach no
    /// further, so the rest is never read.
    pub(crate) const REACHABLE_BYTES: usize = (u16::MAX as usize + 1) * ENTRY_SIZE;

    /// Parses the table (16-byte entries: u32 fourcc, u32 padding, u64 modifier, native
    /// endian) and keeps the formats of the finished tranches that target the main device,
    /// as wlroots' Wayland backend does.
    pub(crate) fn parse(table: &[u8], events: &[FeedbackEvent]) -> Result<Self, FormatTableError> {
        if !table.len().is_multiple_of(ENTRY_SIZE) {
            return Err(FormatTableError::TableSize(table.len()));
        }
        let mut main_device = None;
        let mut tranches = Vec::new();
        let mut open = Tranche {
            target: None,
            indices: Vec::new(),
        };
        for event in events {
            match event {
                FeedbackEvent::MainDevice(dev) => main_device = Some(*dev),
                FeedbackEvent::TrancheTarget(dev) => open.target = Some(*dev),
                FeedbackEvent::TrancheFormats(indices) => open.indices.extend(indices),
                FeedbackEvent::TrancheDone => {
                    let done = Tranche {
                        target: open.target.take(),
                        indices: std::mem::take(&mut open.indices),
                    };
                    tranches.push(done);
                }
                FeedbackEvent::TrancheFlags(_) | FeedbackEvent::Done => {}
            }
        }
        let main_device = main_device.ok_or(FormatTableError::NoMainDevice)?;

        let mut formats = Vec::new();
        for tranche in tranches.iter().filter(|t| t.target == Some(main_device)) {
            for &index in &tranche.indices {
                if let Some(format) = table_entry(table, index)?
                    && format.modifier != Modifier::Invalid
                {
                    formats.push(format);
                }
            }
        }
        Ok(Self {
            main_device,
            formats: formats.into_iter().collect(),
        })
    }

    /// The host's main device (a `dev_t`).
    pub(crate) fn main_device(&self) -> u64 {
        self.main_device
    }

    /// The formats of the main-device tranches, in tranche order.
    pub(crate) fn formats(&self) -> &FormatSet {
        &self.formats
    }
}

/// The format at `index`, or `None` for a fourcc drm-fourcc does not know (kokeWM cannot
/// render those).
fn table_entry(table: &[u8], index: u16) -> Result<Option<Format>, FormatTableError> {
    let start = usize::from(index) * ENTRY_SIZE;
    let entry = table
        .get(start..start + ENTRY_SIZE)
        .ok_or(FormatTableError::Index(index))?;
    let code = u32::from_ne_bytes([entry[0], entry[1], entry[2], entry[3]]);
    let modifier = u64::from_ne_bytes(entry[8..16].try_into().expect("an 8-byte slice"));
    Ok(Fourcc::try_from(code).ok().map(|code| Format {
        code,
        modifier: Modifier::from(modifier),
    }))
}

/// Media compression, which kokeWM never uses: the Intel MC_CCS modifiers (GEN12, DG2 and
/// MTL).
const MEDIA_COMPRESSED: [Modifier; 3] = [
    Modifier::I915_y_tiled_gen12_mc_ccs,
    I915_4_TILED_DG2_MC_CCS,
    I915_4_TILED_MTL_MC_CCS,
];

/// Whether kokeWM may hand `modifier` to the host: never INVALID (implicit) and never
/// media compression.
fn usable(modifier: Modifier) -> bool {
    modifier != Modifier::Invalid && !MEDIA_COMPRESSED.contains(&modifier)
}

/// The pairs to probe: formats of `prefer` in order (XRGB8888 before ARGB8888) that the
/// host takes and the renderer can render to, each with the host's modifiers in host order.
/// INVALID and media-compressed modifiers are never returned.
pub(crate) fn host_candidates(
    host: &FormatSet,
    renderable: &FormatSet,
    prefer: &[Fourcc],
) -> Vec<(Fourcc, Modifier)> {
    prefer
        .iter()
        .flat_map(|&code| {
            host.iter()
                .filter(move |f| f.code == code && usable(f.modifier) && renderable.contains(f))
                .map(|f| (f.code, f.modifier))
        })
        .collect()
}

/// The first format of `prefer` with accepted modifiers, and those modifiers in the order of
/// `accepted`. INVALID and media-compressed modifiers are never returned.
pub(crate) fn choose_host_format(
    accepted: &FormatSet,
    prefer: &[Fourcc],
) -> Option<(Fourcc, Vec<Modifier>)> {
    prefer.iter().find_map(|&code| {
        let modifiers: Vec<Modifier> = accepted
            .iter()
            .filter(|f| f.code == code && usable(f.modifier))
            .map(|f| f.modifier)
            .collect();
        (!modifiers.is_empty()).then_some((code, modifiers))
    })
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::Format;
    use smithay::backend::allocator::format::FormatSet;
    use smithay::backend::allocator::{Fourcc, Modifier};

    use super::*;
    use crate::drm_modifiers::{
        I915_4_TILED, I915_4_TILED_DG2_MC_CCS, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC,
        I915_4_TILED_MTL_MC_CCS,
    };

    const XR24: Fourcc = Fourcc::Xrgb8888;
    const AR24: Fourcc = Fourcc::Argb8888;
    const PREFER: [Fourcc; 2] = [XR24, AR24];

    const WAYFIRE_TABLE: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/host-feedback-wayfire.bin"
    ));
    const WAYFIRE_EVENTS: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/host-feedback-wayfire.events"
    ));

    /// Reads the `.events` fixture: one feedback event per line, as written by the capture
    /// tool (`main_device <dev_t>`, `tranche_formats <index>...`, `done`, ...).
    fn events(text: &str) -> Vec<FeedbackEvent> {
        text.lines()
            .map(|line| {
                let mut words = line.split_whitespace();
                let name = words.next().unwrap();
                let mut num = || words.next().unwrap().parse::<u64>().unwrap();
                match name {
                    "main_device" => FeedbackEvent::MainDevice(num()),
                    "tranche_target_device" => FeedbackEvent::TrancheTarget(num()),
                    "tranche_flags" => FeedbackEvent::TrancheFlags(num() as u32),
                    "tranche_formats" => FeedbackEvent::TrancheFormats(
                        line.split_whitespace()
                            .skip(1)
                            .map(|i| i.parse().unwrap())
                            .collect(),
                    ),
                    "tranche_done" => FeedbackEvent::TrancheDone,
                    "done" => FeedbackEvent::Done,
                    other => panic!("unknown feedback event {other}"),
                }
            })
            .collect()
    }

    fn table(entries: &[(Fourcc, Modifier)]) -> Vec<u8> {
        let mut t = Vec::new();
        for &(code, modifier) in entries {
            t.extend_from_slice(&(code as u32).to_ne_bytes());
            t.extend_from_slice(&0u32.to_ne_bytes());
            t.extend_from_slice(&u64::from(modifier).to_ne_bytes());
        }
        t
    }

    fn wayfire() -> HostFormatTable {
        HostFormatTable::parse(WAYFIRE_TABLE, &events(WAYFIRE_EVENTS)).unwrap()
    }

    fn set(pairs: &[(Fourcc, Modifier)]) -> FormatSet {
        pairs
            .iter()
            .map(|&(code, modifier)| Format { code, modifier })
            .collect()
    }

    fn pairs(set: &FormatSet) -> Vec<(Fourcc, Modifier)> {
        set.iter().map(|f| (f.code, f.modifier)).collect()
    }

    fn both(modifiers: &[Modifier]) -> FormatSet {
        let mut all = Vec::new();
        for code in PREFER {
            all.extend(modifiers.iter().map(|&m| (code, m)));
        }
        set(&all)
    }

    #[test]
    fn parse_reports_main_device_226_128() {
        let host = wayfire();
        assert_eq!(host.main_device(), rustix::fs::makedev(226, 128));
        let xr24: Vec<Modifier> = host
            .formats()
            .iter()
            .filter(|f| f.code == XR24)
            .map(|f| f.modifier)
            .collect();
        assert_eq!(
            xr24,
            [
                Modifier::Linear,
                Modifier::I915_x_tiled,
                I915_4_TILED,
                I915_4_TILED_DG2_RC_CCS,
                I915_4_TILED_DG2_MC_CCS,
                I915_4_TILED_DG2_RC_CCS_CC,
            ]
        );
        assert!(
            host.formats()
                .iter()
                .all(|f| f.modifier != Modifier::Invalid)
        );
    }

    #[test]
    fn linear_policy_picks_xr24_linear() {
        let candidates = host_candidates(wayfire().formats(), &both(&[Modifier::Linear]), &PREFER);
        assert_eq!(
            candidates,
            [(XR24, Modifier::Linear), (AR24, Modifier::Linear)]
        );
        assert_eq!(
            choose_host_format(&set(&candidates), &PREFER),
            Some((XR24, vec![Modifier::Linear]))
        );
    }

    #[test]
    fn tiled_stage_adds_4_tiled() {
        let renderable = both(&[Modifier::Linear, I915_4_TILED]);
        let candidates = host_candidates(wayfire().formats(), &renderable, &PREFER);
        assert_eq!(
            candidates,
            [
                (XR24, Modifier::Linear),
                (XR24, I915_4_TILED),
                (AR24, Modifier::Linear),
                (AR24, I915_4_TILED),
            ]
        );
        assert_eq!(
            choose_host_format(&set(&candidates), &PREFER),
            Some((XR24, vec![Modifier::Linear, I915_4_TILED]))
        );
    }

    #[test]
    fn invalid_and_mc_ccs_never_returned() {
        let host = set(&[
            (XR24, Modifier::Invalid),
            (XR24, I915_4_TILED_DG2_MC_CCS),
            (XR24, Modifier::I915_y_tiled_gen12_mc_ccs),
            (XR24, I915_4_TILED_MTL_MC_CCS),
            (XR24, I915_4_TILED_DG2_RC_CCS),
            (AR24, Modifier::Invalid),
        ]);
        let renderable = both(&[
            Modifier::Invalid,
            I915_4_TILED_DG2_MC_CCS,
            Modifier::I915_y_tiled_gen12_mc_ccs,
            I915_4_TILED_MTL_MC_CCS,
            I915_4_TILED_DG2_RC_CCS,
        ]);
        assert_eq!(
            host_candidates(&host, &renderable, &PREFER),
            [(XR24, I915_4_TILED_DG2_RC_CCS)]
        );

        let everything = wayfire().formats().clone();
        let candidates = host_candidates(&everything, &everything, &PREFER);
        assert!(!candidates.is_empty());
        assert!(
            candidates
                .iter()
                .all(|&(_, m)| m != Modifier::Invalid && !MEDIA_COMPRESSED.contains(&m))
        );

        let accepted = set(&[
            (XR24, Modifier::Invalid),
            (XR24, I915_4_TILED_DG2_MC_CCS),
            (XR24, Modifier::I915_y_tiled_gen12_mc_ccs),
            (AR24, I915_4_TILED_DG2_RC_CCS_CC),
        ]);
        assert_eq!(
            choose_host_format(&accepted, &PREFER),
            Some((AR24, vec![I915_4_TILED_DG2_RC_CCS_CC]))
        );
    }

    #[test]
    fn other_target_tranches_ignored() {
        let main = rustix::fs::makedev(226, 128);
        let other = rustix::fs::makedev(226, 129);
        let t = table(&[
            (XR24, Modifier::Linear),
            (AR24, I915_4_TILED),
            (XR24, Modifier::Invalid),
            (XR24, I915_4_TILED),
        ]);
        let ev = [
            FeedbackEvent::MainDevice(main),
            FeedbackEvent::TrancheTarget(other),
            FeedbackEvent::TrancheFlags(1),
            FeedbackEvent::TrancheFormats(vec![3]),
            FeedbackEvent::TrancheDone,
            FeedbackEvent::TrancheTarget(main),
            FeedbackEvent::TrancheFlags(0),
            FeedbackEvent::TrancheFormats(vec![0, 2]),
            FeedbackEvent::TrancheFormats(vec![1]),
            FeedbackEvent::TrancheDone,
            FeedbackEvent::Done,
        ];
        let host = HostFormatTable::parse(&t, &ev).unwrap();
        assert_eq!(host.main_device(), main);
        assert_eq!(
            pairs(host.formats()),
            [(XR24, Modifier::Linear), (AR24, I915_4_TILED)]
        );
    }

    #[test]
    fn malformed_feedback_is_an_error() {
        let t = table(&[(XR24, Modifier::Linear)]);
        let tranche = |target, index| {
            vec![
                FeedbackEvent::TrancheTarget(target),
                FeedbackEvent::TrancheFormats(vec![index]),
                FeedbackEvent::TrancheDone,
                FeedbackEvent::Done,
            ]
        };
        assert!(matches!(
            HostFormatTable::parse(&t[..15], &tranche(1, 0)),
            Err(FormatTableError::TableSize(15))
        ));
        assert!(matches!(
            HostFormatTable::parse(&t, &tranche(1, 0)),
            Err(FormatTableError::NoMainDevice)
        ));
        let mut ev = vec![FeedbackEvent::MainDevice(1)];
        ev.extend(tranche(1, 1));
        assert!(matches!(
            HostFormatTable::parse(&t, &ev),
            Err(FormatTableError::Index(1))
        ));
    }

    #[test]
    fn disjoint_sets_give_none() {
        let host = set(&[(AR24, Modifier::Linear), (XR24, I915_4_TILED)]);
        let renderable = set(&[(XR24, Modifier::Linear), (AR24, I915_4_TILED)]);
        let candidates = host_candidates(&host, &renderable, &PREFER);
        assert!(candidates.is_empty());
        assert_eq!(choose_host_format(&set(&candidates), &PREFER), None);
        assert_eq!(choose_host_format(&FormatSet::default(), &PREFER), None);
    }

    #[test]
    fn xr24_preferred_over_ar24() {
        let accepted = set(&[
            (AR24, Modifier::Linear),
            (XR24, I915_4_TILED),
            (AR24, I915_4_TILED),
            (XR24, Modifier::Linear),
        ]);
        assert_eq!(
            choose_host_format(&accepted, &PREFER),
            Some((XR24, vec![I915_4_TILED, Modifier::Linear]))
        );
        assert_eq!(
            host_candidates(&accepted, &accepted, &PREFER),
            [
                (XR24, I915_4_TILED),
                (XR24, Modifier::Linear),
                (AR24, Modifier::Linear),
                (AR24, I915_4_TILED),
            ]
        );
        let only_ar24 = set(&[(AR24, Modifier::Linear)]);
        assert_eq!(
            choose_host_format(&only_ar24, &PREFER),
            Some((AR24, vec![Modifier::Linear]))
        );
    }
}
