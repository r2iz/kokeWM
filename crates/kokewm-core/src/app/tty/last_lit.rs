// SPDX-License-Identifier: GPL-3.0-or-later
//! The last head left is lit as it was. A mode may be wanted that KMS does not drive a head in:
//! asked while the head was off, saved for it, or taken before and no longer. While another head
//! shows the desktop the refused one stays off, and still wanted so. Once none does (the others
//! went, were put off, or are refused too), it is lit in the mode and color it was lit in last, in
//! the mode wanted for its SDR if HDR was refused, or in its preferred mode, and that is what the
//! session wants of it from then on ([`OutputWishes::kept_lit`]).
//!
//! [`OutputWishes::kept_lit`]: crate::app::profiles::OutputWishes::kept_lit

use std::collections::BTreeMap;

use super::TtyApp;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::configure::{
    DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadId, HeadIdentity, Mode,
};
use crate::output::drm::ScanoutChain;

/// How a head is lit.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Lit {
    mode: Mode,
    color: DesiredColor,
}

impl Lit {
    fn of(output: &DesiredOutput) -> Self {
        Self {
            mode: output.mode,
            color: output.color,
        }
    }

    fn is_hdr(&self) -> bool {
        matches!(self.color, DesiredColor::Hdr(_))
    }
}

/// How each monitor was lit last.
#[derive(Debug, Default)]
pub(super) struct LastLit(BTreeMap<HeadIdentity, Lit>);

impl LastLit {
    /// The `heads` are lit as `shown`.
    pub(super) fn lit(&mut self, heads: &[Head], shown: &DesiredOutputs) {
        for head in heads {
            if let Some(output) = shown.enabled(head.id) {
                self.0.insert(head.identity.clone(), Lit::of(output));
            }
        }
    }

    /// How to light `head`, which was `refused`, the best way first. `in_sdr` is the mode it is
    /// wanted in while it shows SDR, which may not be the one refused in HDR.
    fn ways(&self, head: &Head, refused: Lit, in_sdr: Option<Mode>) -> Vec<Lit> {
        let last = self.0.get(&head.identity).copied();
        let last = last.filter(|last| head.modes.contains(&last.mode));
        let sdr = |mode| Lit {
            mode,
            color: DesiredColor::Sdr,
        };
        let preferred = head.modes.first().copied();
        let mut ways: Vec<Lit> = Vec::new();
        let last_in_sdr = last.map(|last| sdr(last.mode));
        for way in [last, in_sdr.map(sdr), last_in_sdr, preferred.map(sdr)] {
            ways.extend(way.filter(|way| *way != refused && !ways.contains(way)));
        }
        ways
    }
}

/// The heads a configuration left off, and why.
#[derive(Debug, Default)]
pub(super) struct LeftOff {
    /// Those KMS refused as they were wanted, in the order it did.
    pub(super) refused: Vec<(HeadId, DesiredOutput)>,
    /// Those that may be lit later as they are wanted.
    pub(super) not_yet: Vec<HeadId>,
    pub(super) last_refusal: Option<String>,
}

/// What became of a head as it was lit in another way than wanted.
enum Tried {
    Lit,
    /// It cannot be lit for now.
    NotYet,
    Refused,
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// Whether a head shows the desktop, or will once what it is off for ends by itself.
    pub(super) fn is_desktop_shown(&self) -> bool {
        (self.wishes).is_desktop_shown(self.configured.heads(), &self.shown)
    }

    /// The heads were configured as a whole for what the app wants of them, or refused so. If
    /// that leaves none to show the desktop, each is lit as far as it goes, unless a retry
    /// that does so is due.
    pub(super) fn light_what_can_be(&mut self) {
        if self.fd_retry.deadline().is_none() && !self.is_desktop_shown() {
            self.configure_wanted(self.desired.clone());
            self.lay_out_heads();
        }
    }

    /// Lights one of the heads KMS refused in another way if no head shows the desktop. The head
    /// that is wanted so from now on and cannot be lit yet, if one is.
    pub(super) fn light_the_last_head(&mut self, left_off: &LeftOff) -> Option<HeadId> {
        let refused = left_off.refused.iter();
        for &(id, output) in refused.filter(|(_, output)| output.is_laid_out()) {
            if self.is_desktop_shown() {
                return None;
            }
            let heads = self.configured.heads();
            let Some(head) = heads.iter().find(|head| head.id == id).cloned() else {
                continue;
            };
            let in_sdr = self.wishes.kept_color(&head.identity, DesiredColor::Sdr);
            let in_sdr = self.wanted(&in_sdr, &self.shown).get(id).map(|o| o.mode);
            // What it showed by itself, or the user no longer wants, is not to be kept.
            let may_be_hdr = self.wishes.asks_for_hdr(&head.identity);
            let ways = self.last_lit.ways(&head, Lit::of(&output), in_sdr);
            for way in (ways.into_iter()).filter(|way| may_be_hdr || !way.is_hdr()) {
                let tried = self.light_as(&head, way, left_off);
                if matches!(tried, Tried::Refused) {
                    continue;
                }
                tracing::warn!(
                    connector = %head.identity.connector,
                    mode = ?way.mode,
                    "no other output shows the desktop: the head is lit otherwise than wanted"
                );
                if matches!(tried, Tried::NotYet) {
                    return Some(id);
                }
                break;
            }
        }
        None
    }

    /// Wants `head` lit as `way`, unless that is refused. The others of `left_off` stay off.
    fn light_as(&mut self, head: &Head, way: Lit, left_off: &LeftOff) -> Tried {
        let wishes = self.wishes.kept_lit(&head.identity, way.mode, way.color);
        let desired = self.wanted(&wishes, &self.shown);
        let mut target = desired.clone();
        let others = left_off.refused.iter().map(|(id, _)| id);
        for &id in others.chain(&left_off.not_yet).filter(|id| **id != head.id) {
            if let Some(&output) = target.get(id) {
                let off = DesiredOutput {
                    enabled: false,
                    ..output
                };
                target.set(id, off);
            }
        }
        let wishes = std::mem::replace(&mut self.wishes, wishes);
        let desired = std::mem::replace(&mut self.desired, desired);
        let still_off = self.configure_what_lights(target);
        if self.shown.enabled(head.id).is_some() {
            return Tried::Lit;
        }
        if still_off.not_yet.contains(&head.id) {
            return Tried::NotYet;
        }
        self.wishes = wishes;
        self.desired = desired;
        Tried::Refused
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Point, Scale120, Size, Transform};

    use super::*;
    use crate::output::configure::{ColorOverrides, Power, Shows};

    fn mode(refresh_mhz: u32) -> Mode {
        Mode {
            size: Size::new(1920, 1200).expect("a size"),
            refresh_mhz,
        }
    }

    fn sdr(refresh_mhz: u32) -> Lit {
        Lit {
            mode: mode(refresh_mhz),
            color: DesiredColor::Sdr,
        }
    }

    fn hdr(refresh_mhz: u32) -> Lit {
        Lit {
            color: DesiredColor::Hdr(ColorOverrides::default()),
            ..sdr(refresh_mhz)
        }
    }

    fn head(modes: &[u32]) -> Head {
        Head {
            id: HeadId(1),
            identity: HeadIdentity {
                make: "LGD".into(),
                model: "0x06B8".into(),
                serial: String::new(),
                connector: "eDP-1".into(),
            },
            modes: modes.iter().map(|&refresh| mode(refresh)).collect(),
        }
    }

    fn lit_as(head: &Head, lit: Lit, enabled: bool) -> DesiredOutputs {
        let mut shown = DesiredOutputs::default();
        let output = DesiredOutput {
            enabled,
            mode: lit.mode,
            position: Point::new(0, 0),
            scale: Scale120::ONE,
            transform: Transform::Normal,
            color: lit.color,
            power: Power::On,
            shows: Shows::Desktop,
        };
        shown.set(head.id, output);
        shown
    }

    #[test]
    fn a_refused_head_is_lit_as_it_was_or_as_it_prefers() {
        let head = head(&[60_000, 90_000, 120_000]);
        let mut last = LastLit::default();
        let ways = |last: &LastLit, refused: Lit| last.ways(&head, refused, None);
        assert_eq!(ways(&last, sdr(120_000)), [sdr(60_000)], "never lit");
        assert_eq!(ways(&last, sdr(60_000)), []);

        last.lit(
            std::slice::from_ref(&head),
            &lit_as(&head, hdr(90_000), true),
        );
        let was = [hdr(90_000), sdr(90_000), sdr(60_000)];
        assert_eq!(ways(&last, sdr(120_000)), was);
        assert_eq!(ways(&last, hdr(90_000)), was[1..], "no longer so");
        assert_eq!(
            last.ways(&head, hdr(90_000), Some(mode(120_000))),
            [sdr(120_000), sdr(90_000), sdr(60_000)],
            "HDR has a mode of its own"
        );

        last.lit(
            std::slice::from_ref(&head),
            &lit_as(&head, sdr(120_000), false),
        );
        assert_eq!(ways(&last, sdr(120_000)), was, "it went off");
    }

    #[test]
    fn a_mode_the_head_offers_no_more_is_no_way() {
        let mut last = LastLit::default();
        let before = head(&[60_000, 90_000]);
        last.lit(
            std::slice::from_ref(&before),
            &lit_as(&before, sdr(90_000), true),
        );
        let ways = last.ways(&head(&[60_000]), sdr(120_000), None);
        assert_eq!(ways, [sdr(60_000)]);
    }
}
