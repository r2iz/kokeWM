// SPDX-License-Identifier: GPL-3.0-or-later
//! linux-dmabuf v4 feedback: the host's main-device format set and the pick of a host format.

pub const DRM_FORMAT_XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
pub const DRM_FORMAT_ARGB8888: u32 = u32::from_le_bytes(*b"AR24");
pub const DRM_FORMAT_MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;

/// A feedback event, as received, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum FeedbackEvent {
    MainDevice(u64),
    TrancheTarget(u64),
    TrancheFlags(u32),
    TrancheFormats(Vec<u16>),
    TrancheDone,
    Done,
}

#[derive(Debug, PartialEq)]
pub enum FeedbackError {
    NoMainDevice,
    NotDone,
    IndexOutOfRange(u16),
}

/// (fourcc, modifier) pairs from the tranches that target the main device (INVALID removed).
#[derive(Debug, Clone)]
pub struct HostFormats {
    pub main_device: u64,
    pub pairs: Vec<(u32, u64)>,
}

impl HostFormats {
    /// `table` is the raw format table: 16 bytes per entry (u32 fourcc, u32 pad, u64 modifier).
    pub fn parse(table: &[u8], events: &[FeedbackEvent]) -> Result<Self, FeedbackError> {
        let entry = |i: u16| -> Option<(u32, u64)> {
            let o = i as usize * 16;
            let e = table.get(o..o + 16)?;
            Some((
                u32::from_ne_bytes(e[0..4].try_into().unwrap()),
                u64::from_ne_bytes(e[8..16].try_into().unwrap()),
            ))
        };
        let mut main = None;
        let mut done = false;
        let mut target = None;
        let mut indices: Vec<u16> = Vec::new();
        let mut pairs = Vec::new();
        for ev in events {
            match ev {
                FeedbackEvent::MainDevice(d) => main = Some(*d),
                FeedbackEvent::TrancheTarget(d) => target = Some(*d),
                FeedbackEvent::TrancheFlags(_) => {}
                FeedbackEvent::TrancheFormats(i) => indices.extend(i),
                FeedbackEvent::TrancheDone => {
                    let main = main.ok_or(FeedbackError::NoMainDevice)?;
                    if target == Some(main) {
                        for &i in &indices {
                            let p = entry(i).ok_or(FeedbackError::IndexOutOfRange(i))?;
                            if p.1 != DRM_FORMAT_MOD_INVALID && !pairs.contains(&p) {
                                pairs.push(p);
                            }
                        }
                    }
                    target = None;
                    indices.clear();
                }
                FeedbackEvent::Done => done = true,
            }
        }
        if !done {
            return Err(FeedbackError::NotDone);
        }
        Ok(Self {
            main_device: main.ok_or(FeedbackError::NoMainDevice)?,
            pairs,
        })
    }

    pub fn contains(&self, fourcc: u32, modifier: u64) -> bool {
        self.pairs.contains(&(fourcc, modifier))
    }
}

/// Pairs worth probing: in the host set, renderable by us, allowed by the user; `prefer` order first.
pub fn host_candidates(
    host: &HostFormats,
    renderable: &[u64],
    allowed: &[u64],
    prefer: &[u32],
) -> Vec<(u32, u64)> {
    let mut out = Vec::new();
    for &f in prefer {
        for &m in allowed {
            if host.contains(f, m) && renderable.contains(&m) {
                out.push((f, m));
            }
        }
    }
    out
}

/// The accepted pair to present with: first preferred format, then first allowed modifier.
pub fn choose_host_format(
    accepted: &[(u32, u64)],
    prefer: &[u32],
    modifier: u64,
) -> Option<(u32, u64)> {
    prefer
        .iter()
        .map(|&f| (f, modifier))
        .find(|p| accepted.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(entries: &[(u32, u64)]) -> Vec<u8> {
        let mut t = Vec::new();
        for &(f, m) in entries {
            t.extend_from_slice(&f.to_ne_bytes());
            t.extend_from_slice(&0u32.to_ne_bytes());
            t.extend_from_slice(&m.to_ne_bytes());
        }
        t
    }

    const X: u32 = DRM_FORMAT_XRGB8888;
    const A: u32 = DRM_FORMAT_ARGB8888;

    #[test]
    fn keeps_only_main_device_tranches_and_drops_invalid() {
        let t = table(&[(X, 0), (A, 0), (X, DRM_FORMAT_MOD_INVALID), (X, 9)]);
        let ev = vec![
            FeedbackEvent::MainDevice(0xe280),
            FeedbackEvent::TrancheTarget(0xe281),
            FeedbackEvent::TrancheFormats(vec![3]),
            FeedbackEvent::TrancheDone,
            FeedbackEvent::TrancheTarget(0xe280),
            FeedbackEvent::TrancheFlags(0),
            FeedbackEvent::TrancheFormats(vec![0, 1, 2]),
            FeedbackEvent::TrancheDone,
            FeedbackEvent::Done,
        ];
        let h = HostFormats::parse(&t, &ev).unwrap();
        assert_eq!(h.main_device, 0xe280);
        assert_eq!(h.pairs, vec![(X, 0), (A, 0)]);
    }

    #[test]
    fn rejects_out_of_range_index_and_missing_done() {
        let t = table(&[(X, 0)]);
        let ev = vec![
            FeedbackEvent::MainDevice(1),
            FeedbackEvent::TrancheTarget(1),
            FeedbackEvent::TrancheFormats(vec![5]),
            FeedbackEvent::TrancheDone,
            FeedbackEvent::Done,
        ];
        assert_eq!(
            HostFormats::parse(&t, &ev).unwrap_err(),
            FeedbackError::IndexOutOfRange(5)
        );
        assert_eq!(
            HostFormats::parse(&t, &ev[..1]).unwrap_err(),
            FeedbackError::NotDone
        );
    }

    #[test]
    fn candidates_intersect_host_renderable_and_allowed_in_preference_order() {
        let h = HostFormats {
            main_device: 1,
            pairs: vec![(A, 0), (X, 0), (X, 9), (X, 10)],
        };
        let c = host_candidates(&h, &[0, 9], &[0, 9, 10], &[X, A]);
        assert_eq!(c, vec![(X, 0), (X, 9), (A, 0)]);
        assert_eq!(
            choose_host_format(&[(A, 0), (X, 9)], &[X, A], 0),
            Some((A, 0))
        );
        assert_eq!(choose_host_format(&[(A, 0)], &[X, A], 9), None);
    }
}
