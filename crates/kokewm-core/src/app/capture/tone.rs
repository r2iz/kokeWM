// SPDX-License-Identifier: GPL-3.0-or-later
//! The tone of each source's captures (m5b-plan 4.11; ADR-029 decision 25): tone mapped while
//! the source shows HDR content (a window whose headroom is above SDR white, `H_w > 1`), and
//! for [`TONE_HOLD`] after it stopped, so that a capture does not flip with a window that
//! comes and goes; clipped otherwise (M3's picture, byte for byte).
//!
//! A source is an output (its frames' captures, its screenshots) or a window (its captures
//! drawn from its layer). A held source is followed at each of its frames, also those that
//! carry no capture ([`CaptureTones::holds`]), and the hold starts with the first follow that
//! finds the content gone (J-2951's R-1: not with the last one that saw it). The loop wakes
//! when a hold ends ([`CaptureTones::deadline`]), so that a capture of a scene that no longer
//! changes goes back to the clip.

use std::collections::HashMap;
use std::time::Duration;

use koke_time::MonoTime;

use crate::input::OutputId;
use crate::output::capture::CaptureTone;
use crate::wm::WindowId;

/// How long a source's captures stay tone mapped after it stopped showing HDR content (an
/// inference of m5b-plan 4.11).
pub(crate) const TONE_HOLD: Duration = Duration::from_secs(1);

/// What a source's captures are encoded with, and what the clip of them loses.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CaptureColor {
    pub(crate) tone: CaptureTone,
    /// The source shows content that may go beyond SDR white (managed color or half-float
    /// pixels): what a clipped frame of an HDR source then loses is counted and warned of.
    pub(crate) beyond_white: bool,
}

/// A source of captures.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ToneSource {
    Output(OutputId),
    Window(WindowId),
}

/// The tones of the sources' captures.
#[derive(Debug)]
pub(crate) struct CaptureTones {
    hold: Duration,
    holds: HashMap<ToneSource, ToneHold>,
}

impl Default for CaptureTones {
    fn default() -> Self {
        Self::with_hold(TONE_HOLD)
    }
}

impl CaptureTones {
    /// Tones held for `hold` after their sources stopped showing HDR content.
    pub(crate) fn with_hold(hold: Duration) -> Self {
        Self {
            hold,
            holds: HashMap::new(),
        }
    }

    /// The tone of `source`'s captures at `now`, when it shows HDR content if `hdr`.
    pub(crate) fn follow(&mut self, source: ToneSource, hdr: bool, now: MonoTime) -> CaptureTone {
        if !hdr && !self.holds.contains_key(&source) {
            return CaptureTone::Clip;
        }
        let hold = self.hold;
        let entry = self.holds.entry(source).or_default();
        let tone = entry.follow(hdr, now, hold);
        if tone == CaptureTone::Clip {
            self.holds.remove(&source);
        }
        tone
    }

    /// Whether `source`'s captures are tone mapped (it shows HDR content, or did within the
    /// hold): each frame of it is to be followed, also one that carries no capture, so that
    /// the hold starts with the first frame without the content.
    pub(crate) fn holds(&self, source: ToneSource) -> bool {
        self.holds.contains_key(&source)
    }

    /// When a source's captures go back to the clip unless it shows HDR content again (the
    /// loop wakes then): the earliest end of a hold of a source that no longer shows it, and
    /// not yet woken for.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.holds
            .values()
            .filter_map(|h| h.deadline(self.hold))
            .min()
    }

    /// The loop woke at `now`: the holds that ended are not told again before their sources
    /// are followed.
    pub(crate) fn woke(&mut self, now: MonoTime) {
        let hold = self.hold;
        for entry in self.holds.values_mut() {
            entry.woke(now, hold);
        }
    }

    /// Forgets the sources for which `keep` is false (gone outputs and windows).
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(ToneSource) -> bool) {
        self.holds.retain(|source, _| keep(*source));
    }
}

/// One source's hold, while its captures are tone mapped.
#[derive(Debug, Default)]
struct ToneHold {
    /// When the source last showed HDR content.
    seen: Option<MonoTime>,
    /// The source showed HDR content when it was last followed.
    showing: bool,
    /// The loop woke at the hold's end.
    woken: bool,
}

impl ToneHold {
    fn follow(&mut self, hdr: bool, now: MonoTime, hold: Duration) -> CaptureTone {
        // A source that showed HDR content when it was last followed showed it until now (no
        // frame was drawn in between): the hold starts with the first follow without it.
        if hdr || self.showing {
            self.seen = Some(now);
        }
        self.showing = hdr;
        self.woken = false;
        match self.seen {
            Some(seen) if now.saturating_duration_since(seen) < hold => CaptureTone::ToneMapped,
            _ => CaptureTone::Clip,
        }
    }

    fn deadline(&self, hold: Duration) -> Option<MonoTime> {
        if self.showing || self.woken {
            return None;
        }
        self.seen?.checked_add(hold)
    }

    fn woke(&mut self, now: MonoTime, hold: Duration) {
        if self.deadline(hold).is_some_and(|d| d <= now) {
            self.woken = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::MonoTime;

    use super::{CaptureTones, TONE_HOLD, ToneSource};
    use crate::input::OutputId;
    use crate::output::capture::CaptureTone::{Clip, ToneMapped};

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    const OUTPUT: ToneSource = ToneSource::Output(OutputId(1));

    /// m5b-plan 4.11: tone mapped at once when HDR content shows; back to the clip one
    /// second after it stopped (the first follow without it), not before.
    #[test]
    fn a_source_is_tone_mapped_while_it_shows_hdr_and_a_second_after() {
        let mut tones = CaptureTones::default();
        assert_eq!(TONE_HOLD, Duration::from_secs(1));
        assert_eq!(tones.follow(OUTPUT, false, at(0)), Clip);
        assert_eq!(tones.follow(OUTPUT, true, at(10)), ToneMapped, "at once");
        assert_eq!(tones.follow(OUTPUT, true, at(500)), ToneMapped);
        assert_eq!(tones.follow(OUTPUT, false, at(600)), ToneMapped, "held");
        assert_eq!(tones.follow(OUTPUT, false, at(1599)), ToneMapped, "held");
        assert_eq!(
            tones.follow(OUTPUT, false, at(1600)),
            Clip,
            "a second after"
        );
        assert_eq!(tones.follow(OUTPUT, false, at(1700)), Clip);
    }

    /// HDR content that comes back within the hold keeps the tone and starts the hold anew.
    #[test]
    fn hdr_content_that_comes_back_within_the_hold_starts_it_anew() {
        let mut tones = CaptureTones::default();
        tones.follow(OUTPUT, true, at(0));
        assert_eq!(tones.follow(OUTPUT, false, at(900)), ToneMapped);
        assert_eq!(tones.follow(OUTPUT, true, at(950)), ToneMapped);
        assert_eq!(
            tones.follow(OUTPUT, false, at(1500)),
            ToneMapped,
            "held from 1500, the first follow without it again"
        );
        assert_eq!(tones.follow(OUTPUT, false, at(2499)), ToneMapped);
        assert_eq!(tones.follow(OUTPUT, false, at(2500)), Clip);
    }

    /// The loop wakes at a hold's end only while the source no longer shows HDR content,
    /// once: a scene that no longer changes goes back to the clip, a static HDR scene does
    /// not wake the loop.
    #[test]
    fn the_loop_wakes_once_at_the_end_of_a_hold_of_a_source_without_hdr() {
        let mut tones = CaptureTones::default();
        assert_eq!(tones.deadline(), None);
        tones.follow(OUTPUT, true, at(0));
        assert_eq!(tones.deadline(), None, "it shows HDR content");
        tones.follow(OUTPUT, false, at(200));
        assert_eq!(tones.deadline(), Some(at(1200)));
        tones.woke(at(1199));
        assert_eq!(tones.deadline(), Some(at(1200)), "not ended yet");
        tones.woke(at(1200));
        assert_eq!(tones.deadline(), None, "woken once");
        assert_eq!(tones.follow(OUTPUT, false, at(1216)), Clip);
        assert_eq!(tones.deadline(), None);
    }

    /// Each source has its own hold; a gone source is forgotten.
    #[test]
    fn each_source_has_its_own_hold_and_a_gone_one_is_forgotten() {
        let mut tones = CaptureTones::default();
        let other = ToneSource::Output(OutputId(2));
        tones.follow(OUTPUT, true, at(0));
        assert_eq!(tones.follow(other, false, at(10)), Clip);
        tones.follow(OUTPUT, false, at(20));
        tones.follow(other, true, at(30));
        tones.follow(other, false, at(400));
        assert_eq!(tones.deadline(), Some(at(1020)), "the earliest");
        tones.retain(|s| s != OUTPUT);
        assert_eq!(tones.deadline(), Some(at(1400)));
        assert_eq!(tones.follow(OUTPUT, false, at(40)), Clip, "forgotten");
    }

    /// J-2951's R-1: a source followed while it showed HDR content showed it until the next
    /// follow that finds it gone, however long that took (a quiet scene draws no frame): the
    /// hold starts there, not at the last follow that saw the content.
    #[test]
    fn the_hold_starts_with_the_first_follow_that_finds_the_hdr_content_gone() {
        let mut tones = CaptureTones::default();
        tones.follow(OUTPUT, true, at(0));
        assert_eq!(
            tones.follow(OUTPUT, false, at(5000)),
            ToneMapped,
            "it showed until now"
        );
        assert_eq!(tones.deadline(), Some(at(6000)));
        assert_eq!(tones.follow(OUTPUT, false, at(5999)), ToneMapped, "held");
        assert_eq!(tones.follow(OUTPUT, false, at(6000)), Clip);
    }

    /// A shorter hold (the tests' own) counts the same way.
    #[test]
    fn a_hold_of_another_length_counts_the_same() {
        let mut tones = CaptureTones::with_hold(Duration::from_millis(50));
        tones.follow(OUTPUT, true, at(0));
        assert_eq!(tones.follow(OUTPUT, false, at(10)), ToneMapped);
        assert_eq!(tones.follow(OUTPUT, false, at(59)), ToneMapped);
        assert_eq!(tones.follow(OUTPUT, false, at(60)), Clip);
    }
}
