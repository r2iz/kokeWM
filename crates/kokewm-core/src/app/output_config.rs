// SPDX-License-Identifier: GPL-3.0-or-later
//! The one path of a change of the outputs (m2-plan 3.24): from what the heads show to what
//! is desired, through the backend's actions (3.20). The rules refuse a configuration before
//! anything is touched. The backend checks the plan's KMS steps, then carries them out; a
//! refusal leaves the heads as they were (`ConfigureError` says if some could not be driven
//! again). Then each head takes its power, and then its color (through the color driver,
//! which tests it itself, ADR-008): a head powered on shows its new color, and a head powered
//! off is not switched (the TTY refuses a color while a head is off). A refused color or
//! power leaves that head as it was (in SDR and on when a modeset made it anew) and is
//! reported. The caller keeps what the heads show, and lays the windows and the outputs'
//! frames out again when the layout changed.
//!
//! HDR (m5b-plan H1a): HDR asked in a mode faster than the rules allow is asked in the
//! fastest mode of its size they allow ([`hdr_modes`]: DP-2's 143.998 Hz becomes 60 Hz), so
//! that `hdr on` is one plan of the modeset and the color, and `hdr off` goes back to the
//! mode SDR asks. A head whose mode and color the configuration changes together between
//! SDR and HDR is one [`HdrModePlan`]; when KMS refuses its color after its modeset, the
//! plan is left unfinished ([`Configured::unfinished`]) and the caller undoes it whole.

use std::collections::BTreeSet;

use super::control::{BackendControl, ConfigureMode, ControlError};
use crate::config::OutputsConfig;
use crate::output::configure::{
    DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadId, KmsStep, Mode, PlanError, Power,
    Rules, plan,
};

/// A configuration carried out.
#[derive(Debug)]
pub(crate) struct Configured {
    /// What the heads show now: the desired configuration, but for the refused steps.
    pub(crate) shown: DesiredOutputs,
    /// The outputs' layout changed: the windows and the outputs' frames follow.
    pub(crate) relayout: bool,
    /// The color and power steps the backend refused, in the plan's order (`configure`
    /// logs each).
    pub(crate) refused: Vec<RefusedStep>,
    /// The HDR mode plans whose color step was refused after their modeset: their heads
    /// show the plans' modes in SDR until the caller brings them back.
    pub(crate) unfinished: Vec<HdrModePlan>,
}

/// A head's mode and color changed together, its color between SDR and HDR (m5b-plan H1a):
/// one plan, carried out as the configuration's steps (the modeset, then the color).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct HdrModePlan {
    pub(crate) head: HeadId,
    pub(crate) mode: Mode,
    pub(crate) color: DesiredColor,
    /// The mode and the color the head showed before the plan.
    pub(crate) before: (Mode, DesiredColor),
}

/// A color or power step the backend refused.
#[derive(Debug)]
pub(crate) struct RefusedStep {
    pub(crate) head: HeadId,
    pub(crate) step: Step,
    pub(crate) error: ControlError,
}

/// A step of a head that is not a mode.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Step {
    Color(DesiredColor),
    Power(Power),
}

/// A configuration that was not carried out.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ConfigureOutputsError {
    /// Nothing was touched.
    #[error("the rules refuse the configuration: {0}")]
    Rules(#[from] PlanError),
    /// The heads are as they were, unless the error names heads that are now off.
    #[error("the backend refused the modes: {0}")]
    Modes(#[source] ControlError),
}

/// The rules of the outputs' configuration that `config` sets (m2-plan 3.24): HDR up to its
/// `hdr_max_refresh_hz`.
pub(crate) fn rules(config: &OutputsConfig) -> Rules {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the configuration keeps it within 1 to 1000 Hz"
    )]
    let hdr_max_refresh_mhz = (config.hdr_max_refresh_hz * 1000.0).round() as u32;
    Rules {
        hdr_max_refresh_mhz,
    }
}

/// Configures the heads from `current` (what they show) to `desired` through `backend`. A
/// color or power step the backend refuses is told with a WARN and leaves the head showing
/// what it showed (a head made anew: SDR and on); one that leaves it showing what the step
/// asked (the SDR of a head made anew and powered off by the same configuration) is no
/// refusal.
pub(crate) fn configure(
    current: &DesiredOutputs,
    desired: &DesiredOutputs,
    rules: &Rules,
    backend: &mut impl BackendControl,
) -> Result<Configured, ConfigureOutputsError> {
    let plan = plan(current, desired, rules)?;
    // A backend without modes to set (the nested one) is not asked to set none.
    if !plan.kms.is_empty() {
        for mode in [ConfigureMode::Test, ConfigureMode::Apply] {
            backend
                .configure_outputs(mode, &plan.kms)
                .map_err(ConfigureOutputsError::Modes)?;
        }
    }
    let made_anew: BTreeSet<HeadId> = plan
        .kms
        .iter()
        .filter_map(|step| match *step {
            KmsStep::Enable { head, .. } => Some(head),
            KmsStep::Disable(_) => None,
        })
        .collect();
    let colors = plan.color.iter().map(|s| (s.head, Step::Color(s.color)));
    let powers = plan.power.iter().map(|s| (s.head, Step::Power(s.power)));
    // What a head shows before its color step: what it showed, or a new head's SDR.
    let color_before = |head| {
        (current.get(head).filter(|_| !made_anew.contains(&head)))
            .map_or(DesiredColor::Sdr, |was| was.color)
    };
    let mut shown = desired.clone();
    for &head in &plan.color_once_lit {
        if let Some(&output) = desired.get(head) {
            let color = color_before(head);
            shown.set(head, DesiredOutput { color, ..output });
        }
    }
    let mut refused = Vec::new();
    let mut unfinished = Vec::new();
    for (head, step) in powers.chain(colors) {
        let asked = match step {
            Step::Color(color) => backend.set_color(head, color),
            Step::Power(power) => backend.set_power(head, power),
        };
        let Err(error) = asked else {
            continue;
        };
        // What the head shows instead: what it showed, or a new head's SDR and power.
        let was = current.get(head).filter(|_| !made_anew.contains(&head));
        let instead = match step {
            Step::Color(_) => Step::Color(color_before(head)),
            Step::Power(_) => Step::Power(was.map_or(Power::On, |was| was.power)),
        };
        if instead == step {
            // A head made anew shows SDR: its SDR refused (it is off, say, when the heads are
            // driven one by one) leaves it as asked (J-4053).
            tracing::debug!(head = head.0, ?step, %error, "the backend refused a step the head shows already");
            continue;
        }
        tracing::warn!(head = head.0, ?step, %error, "the backend refused a step of the outputs");
        if let Step::Color(color) = step
            && let Some(plan) = hdr_mode_plan(current, desired, &made_anew, head, color)
        {
            unfinished.push(plan);
        }
        if let Some(mut output) = shown.get(head).copied() {
            match instead {
                Step::Color(color) => output.color = color,
                Step::Power(power) => output.power = power,
            }
            shown.set(head, output);
        }
        refused.push(RefusedStep { head, step, error });
    }
    Ok(Configured {
        shown,
        relayout: plan.relayout,
        refused,
        unfinished,
    })
}

/// The HDR mode plan whose color step `color` of `head` was: its modeset made it anew (from
/// a mode it was enabled in) and its color goes between SDR and HDR.
fn hdr_mode_plan(
    current: &DesiredOutputs,
    desired: &DesiredOutputs,
    made_anew: &BTreeSet<HeadId>,
    head: HeadId,
    color: DesiredColor,
) -> Option<HdrModePlan> {
    let was = current.get(head).filter(|was| was.enabled)?;
    let want = desired.get(head)?;
    (made_anew.contains(&head) && was.mode != want.mode && is_hdr(was.color) != is_hdr(color))
        .then_some(HdrModePlan {
            head,
            mode: want.mode,
            color,
            before: (was.mode, was.color),
        })
}

/// What `desired` asks of `heads`, with HDR in a mode the rules allow (m5b-plan H1a): a head
/// asked for HDR in a mode faster than `rules` allow HDR in is asked for it in the fastest
/// mode of the same size they allow (DP-2's 143.998 Hz becomes 60 Hz), so that the change is
/// one plan of the modeset and the color. A head that shows HDR in that mode already is left
/// as asked (the rules leave what is shown, which may be above a limit lowered since); so is
/// one that shows HDR in a mode of that size no faster than asked, chosen so before (J-2659,
/// CP-M5b-2 I4-03), unless the rules now allow a faster one: it keeps the mode it shows; and
/// so is a head without a mode of that size the rules allow (the rules then refuse it). The
/// mode asked for SDR is left as it is: going back to SDR goes back to it.
pub(crate) fn hdr_modes(
    desired: &DesiredOutputs,
    shown: &DesiredOutputs,
    heads: &[Head],
    rules: &Rules,
) -> DesiredOutputs {
    let mut wanted = desired.clone();
    for head in heads {
        let Some(&asked) = desired.get(head.id) else {
            continue;
        };
        if !is_hdr(asked.color) || rules.allow_hdr_in(&asked.mode) {
            continue;
        }
        let shown_hdr = shown.get(head.id).filter(|s| {
            s.enabled
                && is_hdr(s.color)
                && s.mode.size == asked.mode.size
                && s.mode.refresh_mhz <= asked.mode.refresh_mhz
        });
        if shown_hdr.is_some_and(|s| s.mode == asked.mode) {
            continue;
        }
        let allowed = head
            .modes
            .iter()
            .filter(|mode| mode.size == asked.mode.size && rules.allow_hdr_in(mode))
            .max_by_key(|mode| mode.refresh_mhz)
            .copied();
        let kept = shown_hdr
            .filter(|s| allowed.is_none_or(|best| best.refresh_mhz <= s.mode.refresh_mhz))
            .map(|s| s.mode);
        if let Some(mode) = kept.or(allowed) {
            wanted.set(head.id, DesiredOutput { mode, ..asked });
        }
    }
    wanted
}

fn is_hdr(color: DesiredColor) -> bool {
    matches!(color, DesiredColor::Hdr(_))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use koke_geom::{Point, Scale120, Size, Transform};
    use koke_resource::census::Census;

    use super::{
        ConfigureOutputsError, Configured, HdrModePlan, RefusedStep, Step, configure, hdr_modes,
        rules,
    };
    use crate::app::control::{BackendControl, ConfigureMode, ControlError};
    use crate::app::tty::outputs::{ChainHolder, Drive, HeadFacts, TtyHeads};
    use crate::config::OutputsConfig;
    use crate::output::configure::{
        ColorOverrides, ConfigureError, DesiredColor, DesiredOutput, DesiredOutputs, HeadId,
        KmsStep, Mode, OutputConfigurator as _, PlanError, Power, Rules,
    };
    use crate::testkit::fake_tty::{
        CRTCS, FakeCrtc, FakeDriven, FakeKms, dp2_connector, dp4_connector, hdmi_a2_connector,
    };
    use crate::testkit::log_capture::{LoggedEvent, capture};
    use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};
    use tracing::Level;

    const RULES: Rules = Rules {
        hdr_max_refresh_mhz: 60_000,
    };
    const HDMI: HeadId = HeadId(548);
    const DP2: HeadId = HeadId(521);
    const DP4: HeadId = HeadId(535);

    /// The chains of the driven heads, by head.
    #[derive(Debug, Default)]
    struct Chains(BTreeMap<HeadId, FakeCrtc>);

    impl ChainHolder<FakeKms> for Chains {
        fn release(&mut self, head: HeadId) {
            self.0.remove(&head);
        }

        fn adopt(
            &mut self,
            _kms: &mut FakeKms,
            head: HeadId,
            _drive: &Drive,
            chain: FakeCrtc,
        ) -> Result<(), crate::output::drm::ScanoutError> {
            self.0.insert(head, chain);
            Ok(())
        }
    }

    /// A TTY backend of this machine's three heads on the fake KMS device: the
    /// configurator's modes, and the colors and power it is asked for (refused when told).
    struct Backend {
        journal: TtyJournal,
        kms: FakeKms,
        heads: TtyHeads,
        chains: Chains,
        colors: Vec<(HeadId, DesiredColor)>,
        refuse_colors: bool,
        /// Refuses HDR only (SDR is taken).
        refuse_hdr: bool,
        /// Refuses the colors of a head it was last asked to power off (as the TTY's
        /// backend does: a head that is off takes a color once it is on).
        refuse_colors_while_off: bool,
        powers: Vec<(HeadId, Power)>,
        refuse_power: bool,
        /// The color and power steps, in the order they were asked for.
        steps: Vec<(HeadId, Step)>,
    }

    impl Backend {
        fn new() -> Self {
            let journal = TtyJournal::new();
            let mut kms = FakeKms::new(journal.clone(), DeviceState::new(), &Census::default());
            let connectors = vec![hdmi_a2_connector(), dp2_connector(), dp4_connector()];
            kms.set_connectors(connectors.clone());
            Self {
                journal,
                kms,
                heads: TtyHeads::new(
                    &connectors
                        .iter()
                        .map(|c| HeadFacts::read(c.clone(), None))
                        .collect::<Vec<_>>(),
                ),
                chains: Chains::default(),
                colors: Vec::new(),
                refuse_colors: false,
                refuse_hdr: false,
                refuse_colors_while_off: false,
                powers: Vec::new(),
                refuse_power: false,
                steps: Vec::new(),
            }
        }

        /// The backend driving `outputs`, with nothing recorded yet.
        fn showing(outputs: &DesiredOutputs) -> Self {
            let mut backend = Self::new();
            configure(&DesiredOutputs::default(), outputs, &RULES, &mut backend)
                .expect("the heads are configured");
            backend.take();
            backend
        }

        /// Everything recorded so far: the KMS calls, the colors and the power asked for.
        #[expect(clippy::type_complexity, reason = "a test's view of three records")]
        fn take(
            &mut self,
        ) -> (
            Vec<TtyEntry>,
            Vec<(HeadId, DesiredColor)>,
            Vec<(HeadId, Power)>,
        ) {
            (
                self.journal.take(),
                std::mem::take(&mut self.colors),
                std::mem::take(&mut self.powers),
            )
        }

        /// What KMS drives, by CRTC.
        fn kms_drives(&self) -> BTreeMap<u32, FakeDriven> {
            self.kms.driven()
        }
    }

    impl BackendControl for Backend {
        fn switch_vt(&mut self, _vt: u32) -> Result<(), ControlError> {
            Err(ControlError::Unsupported)
        }

        fn configure_outputs(
            &mut self,
            mode: ConfigureMode,
            kms: &[KmsStep],
        ) -> Result<(), ControlError> {
            let mut configurator = self.heads.configurator(&mut self.kms, &mut self.chains);
            match mode {
                ConfigureMode::Test => configurator.test(kms),
                ConfigureMode::Apply => configurator.apply(kms),
            }
            .map_err(ControlError::from)
        }

        fn set_power(&mut self, head: HeadId, power: Power) -> Result<(), ControlError> {
            self.powers.push((head, power));
            self.steps.push((head, Step::Power(power)));
            if self.refuse_power {
                return Err(ControlError::Unsupported);
            }
            Ok(())
        }

        fn set_color(&mut self, head: HeadId, color: DesiredColor) -> Result<(), ControlError> {
            self.colors.push((head, color));
            self.steps.push((head, Step::Color(color)));
            let off = self
                .powers
                .iter()
                .rev()
                .find(|(h, _)| *h == head)
                .is_some_and(|(_, power)| *power == Power::Off);
            if self.refuse_colors_while_off && off {
                return Err(ControlError::Refused(
                    "the head is powered off; it takes a color once it is on".into(),
                ));
            }
            if self.refuse_colors || (self.refuse_hdr && matches!(color, DesiredColor::Hdr(_))) {
                return Err(ControlError::Refused(
                    "the sink states no HDR support".into(),
                ));
            }
            Ok(())
        }

        fn request_exit(&mut self) {}
    }

    fn mode(w: i32, h: i32, refresh_mhz: u32) -> Mode {
        Mode {
            size: Size::new(w, h).expect("a valid size"),
            refresh_mhz,
        }
    }

    fn hdr() -> DesiredColor {
        DesiredColor::Hdr(ColorOverrides::default())
    }

    /// A head in `mode` at `x`, scale 1, SDR, on.
    fn head_at(x: i32, mode: Mode) -> DesiredOutput {
        DesiredOutput {
            enabled: true,
            mode,
            position: Point::new(x, 0),
            scale: Scale120::from_wire(120).expect("a valid scale"),
            transform: Transform::Normal,
            color: DesiredColor::Sdr,
            power: Power::On,
            shows: crate::output::configure::Shows::Desktop,
        }
    }

    /// DP-2 at 4K: 60 Hz, or `refresh_mhz`.
    fn dp2(refresh_mhz: u32) -> DesiredOutput {
        head_at(1920, mode(3840, 2160, refresh_mhz))
    }

    fn outputs(list: &[(HeadId, DesiredOutput)]) -> DesiredOutputs {
        let mut outputs = DesiredOutputs::default();
        for &(head, output) in list {
            outputs.set(head, output);
        }
        outputs
    }

    /// m2-plan 3.24 (L2): a change of scale or position is a new layout, and KMS, the colors
    /// and the power are not touched.
    #[test]
    fn a_scale_or_position_change_never_touches_kms() {
        let current = outputs(&[(DP2, dp2(60_000))]);
        let mut backend = Backend::showing(&current);
        let driven = backend.kms_drives();
        let mut scaled = dp2(60_000);
        scaled.scale = Scale120::from_wire(180).expect("1.5");
        let moved = head_at(0, scaled.mode);

        for changed in [scaled, moved] {
            let desired = outputs(&[(DP2, changed)]);

            let configured =
                configure(&current, &desired, &RULES, &mut backend).expect("configured");

            assert!(configured.relayout);
            assert!(configured.refused.is_empty());
            assert_eq!(configured.shown, desired);
            assert_eq!(backend.take(), (vec![], vec![], vec![]), "{changed:?}");
            assert_eq!(backend.kms_drives(), driven);
        }
    }

    /// m2-plan 3.24 (L2): HDR above the rules' refresh is refused before KMS, the colors or
    /// the power are touched; at that refresh it is a color step alone.
    #[test]
    fn hdr_above_the_refresh_limit_is_refused_before_anything_is_touched() {
        let current = outputs(&[(DP2, dp2(60_000))]);
        let mut backend = Backend::showing(&current);
        let driven = backend.kms_drives();
        let mut fast_hdr = dp2(143_998);
        fast_hdr.color = hdr();
        let mut slow_hdr = dp2(60_000);
        slow_hdr.color = hdr();

        let refused = configure(&current, &outputs(&[(DP2, fast_hdr)]), &RULES, &mut backend);
        let allowed = configure(&current, &outputs(&[(DP2, slow_hdr)]), &RULES, &mut backend)
            .expect("HDR at 60 Hz");

        assert!(
            matches!(
                refused,
                Err(ConfigureOutputsError::Rules(PlanError::HdrRefresh {
                    head: DP2,
                    refresh_mhz: 143_998,
                    max_mhz: 60_000
                }))
            ),
            "{refused:?}"
        );
        assert_eq!(backend.take(), (vec![], vec![(DP2, hdr())], vec![]));
        assert!(allowed.refused.is_empty() && !allowed.relayout);
        assert_eq!(backend.kms_drives(), driven);
    }

    /// J-4053 (CP-M6-3): a head made anew in a new mode and powered off by the same
    /// configuration (a head driven again one by one, kept off) is asked its SDR color after
    /// its power, and a head that is off takes none: it shows the SDR it was made in, as
    /// asked, so nothing was refused and nothing is told above DEBUG. HDR it cannot take so
    /// is a refusal still, with its WARN.
    #[test]
    fn the_sdr_of_a_head_made_anew_and_off_is_no_refusal() {
        let current = outputs(&[(DP2, dp2(60_000))]);
        let mut off = dp2(30_000);
        off.power = Power::Off;
        let mut off_hdr = off;
        off_hdr.color = hdr();

        let mut backend = Backend::showing(&current);
        backend.refuse_colors_while_off = true;
        backend.steps.clear();
        let desired = outputs(&[(DP2, off)]);
        let (configured, log) = capture(|| configure(&current, &desired, &RULES, &mut backend));
        let configured = configured.expect("configured");
        assert_eq!(
            backend.steps,
            [
                (DP2, Step::Power(Power::Off)),
                (DP2, Step::Color(DesiredColor::Sdr))
            ]
        );
        assert!(configured.refused.is_empty(), "{:?}", configured.refused);
        assert_eq!(configured.shown, desired);
        assert_eq!(log.at_or_above(Level::WARN), Vec::<&LoggedEvent>::new());

        let mut backend = Backend::showing(&current);
        backend.refuse_colors_while_off = true;
        let desired = outputs(&[(DP2, off_hdr)]);
        let (configured, log) = capture(|| configure(&current, &desired, &RULES, &mut backend));
        let configured = configured.expect("configured");
        let refused: Vec<_> = configured
            .refused
            .iter()
            .map(|r| (r.head, r.step))
            .collect();
        assert_eq!(refused, [(DP2, Step::Color(hdr()))]);
        assert_eq!(configured.shown, outputs(&[(DP2, off)]), "made anew in SDR");
        assert_eq!(log.at_or_above(Level::WARN).len(), 1);
    }

    /// ADR-041: a dark mirror keeps the color it has and nothing is refused, so that a change
    /// that asks HDR of one holds; the configuration that lights it gives it HDR.
    #[test]
    fn a_dark_mirror_shows_the_color_it_had_until_it_is_lit() {
        let current = outputs(&[(DP2, dp2(60_000))]);
        let mut mirror = dp2(60_000);
        mirror.shows = crate::output::configure::Shows::Mirror(HDMI);
        mirror.color = hdr();
        let mut dark = mirror;
        dark.power = Power::Off;
        let mut dark_sdr = dark;
        dark_sdr.color = DesiredColor::Sdr;
        let mut backend = Backend::showing(&current);
        backend.refuse_colors_while_off = true;

        let begun = configure(&current, &outputs(&[(DP2, dark)]), &RULES, &mut backend)
            .expect("configured");
        assert!(begun.refused.is_empty(), "{:?}", begun.refused);
        assert_eq!(begun.shown, outputs(&[(DP2, dark_sdr)]), "made anew in SDR");

        let lit = outputs(&[(DP2, mirror)]);
        let configured = configure(&begun.shown, &lit, &RULES, &mut backend).expect("configured");
        assert!(configured.refused.is_empty(), "{:?}", configured.refused);
        assert_eq!(configured.shown, lit);
        assert_eq!(backend.colors, [(DP2, hdr())]);
    }

    /// A modeset makes the head anew (off, then on in its new mode), then it takes its color.
    #[test]
    fn a_mode_change_makes_the_head_anew_then_gives_it_its_color() {
        let mut was = dp2(60_000);
        was.color = hdr();
        let mut slow = dp2(30_000);
        slow.color = hdr();
        let current = outputs(&[(DP2, was)]);
        let desired = outputs(&[(DP2, slow)]);
        let mut backend = Backend::showing(&current);

        let configured = configure(&current, &desired, &RULES, &mut backend).expect("configured");

        assert_eq!(configured.shown, desired);
        assert!(!configured.relayout, "the same size");
        assert_eq!(
            backend.take(),
            (
                vec![
                    TtyEntry::CrtcOff(CRTCS[0]),
                    TtyEntry::CreateChain {
                        connector: DP2.0,
                        crtc: CRTCS[0],
                        implicit: false
                    }
                ],
                vec![(DP2, hdr())],
                vec![]
            )
        );
    }

    /// m2-plan 3.24: a color refused after the head's modeset leaves it in SDR in its new
    /// mode, with the reason; a color refused without a modeset leaves the color it had.
    #[test]
    fn a_refused_color_leaves_the_head_in_its_new_mode_with_the_color_it_has() {
        let sdr_60 = dp2(60_000);
        let mut hdr_30 = dp2(30_000);
        hdr_30.color = hdr();
        let mut hdr_60 = dp2(60_000);
        hdr_60.color = hdr();
        let cases = [
            ("a modeset leaves SDR", sdr_60, hdr_30, dp2(30_000)),
            ("SDR stays SDR", sdr_60, hdr_60, sdr_60),
            ("HDR stays HDR", hdr_60, sdr_60, hdr_60),
        ];

        for (name, was, want, shown) in cases {
            let current = outputs(&[(DP2, was)]);
            let mut backend = Backend::showing(&current);
            backend.refuse_colors = true;

            let configured = configure(&current, &outputs(&[(DP2, want)]), &RULES, &mut backend)
                .expect("configured");

            let Configured {
                shown: now,
                refused,
                ..
            } = configured;
            assert_eq!(now, outputs(&[(DP2, shown)]), "{name}");
            assert!(
                matches!(
                    refused.as_slice(),
                    [RefusedStep { head: DP2, step: Step::Color(color), error: ControlError::Refused(_) }]
                        if *color == want.color
                ),
                "{name}: {refused:?}"
            );
        }
    }

    /// m2-plan 3.22 (L2): the third head refused, the heads are as they were and no color or
    /// power is set.
    #[test]
    fn a_refused_mode_leaves_the_heads_as_they_were_and_nothing_else_is_set() {
        let current = outputs(&[
            (HDMI, head_at(0, mode(1920, 1080, 60_000))),
            (DP2, dp2(60_000)),
        ]);
        let mut backend = Backend::showing(&current);
        let driven = backend.kms_drives();
        backend
            .kms
            .refuse_chains(DP4.0, crate::app::tty::outputs::ScanoutModifiers::Explicit);
        backend
            .kms
            .refuse_chains(DP4.0, crate::app::tty::outputs::ScanoutModifiers::Implicit);
        let mut off = head_at(5760, mode(1920, 1080, 60_000));
        off.power = Power::Off;
        let mut desired = current.clone();
        desired.set(DP2, {
            let mut hdr_30 = dp2(30_000);
            hdr_30.color = hdr();
            hdr_30
        });
        desired.set(DP4, off);

        let refused = configure(&current, &desired, &RULES, &mut backend);

        assert!(
            matches!(
                &refused,
                Err(ConfigureOutputsError::Modes(ControlError::Configure(
                    ConfigureError::Refused { head: DP4, .. }
                )))
            ),
            "{refused:?}"
        );
        assert_eq!(backend.kms_drives(), driven);
        let (_, colors, powers) = backend.take();
        assert!(colors.is_empty() && powers.is_empty());
    }

    /// m2-plan 3.24 and O8: the rules are the configuration's, HDR up to `[outputs]
    /// hdr_max_refresh_hz` (60 Hz unless given).
    #[test]
    fn the_rules_are_the_configurations() {
        let limit = |hz| {
            rules(&OutputsConfig {
                hdr_max_refresh_hz: hz,
                ..OutputsConfig::default()
            })
        };

        assert_eq!(rules(&OutputsConfig::default()), RULES);
        assert_eq!(
            limit(143.998),
            Rules {
                hdr_max_refresh_mhz: 143_998
            }
        );
        assert_eq!(
            limit(1000.0),
            Rules {
                hdr_max_refresh_mhz: 1_000_000
            }
        );
    }

    /// A head wanted off is powered off after its modeset; a refused power leaves it on.
    #[test]
    fn a_head_is_powered_as_wanted_and_a_refusal_leaves_it_as_it_was() {
        let mut backend = Backend::new();
        let mut off = dp2(60_000);
        off.power = Power::Off;
        let desired = outputs(&[(DP2, off)]);

        let configured = configure(&DesiredOutputs::default(), &desired, &RULES, &mut backend)
            .expect("configured");
        assert_eq!(configured.shown, desired);
        let (_, colors, powers) = backend.take();
        assert_eq!(colors, [(DP2, DesiredColor::Sdr)]);
        assert_eq!(powers, [(DP2, Power::Off)]);

        let mut backend = Backend::new();
        backend.refuse_power = true;
        let configured = configure(&DesiredOutputs::default(), &desired, &RULES, &mut backend)
            .expect("configured");
        assert_eq!(configured.shown, outputs(&[(DP2, dp2(60_000))]), "on");
        assert!(
            matches!(
                configured.refused.as_slice(),
                [RefusedStep {
                    head: DP2,
                    step: Step::Power(Power::Off),
                    error: ControlError::Unsupported
                }]
            ),
            "{:?}",
            configured.refused
        );
    }

    /// m2-plan 3.26: the heads are powered before they take their colors: a head powered
    /// on shows its new color, and a head powered off is not switched (the TTY refuses a
    /// color while a head is off).
    #[test]
    fn the_heads_are_powered_before_they_take_their_colors() {
        let hdmi = head_at(0, mode(1920, 1080, 60_000));
        let mut dp2_off = dp2(60_000);
        dp2_off.power = Power::Off;
        let current = outputs(&[(HDMI, hdmi), (DP2, dp2_off)]);
        let mut backend = Backend::showing(&current);
        backend.steps.clear();
        let mut hdmi_off = hdmi;
        hdmi_off.power = Power::Off;
        hdmi_off.color = hdr();
        let mut dp2_on = dp2(60_000);
        dp2_on.color = hdr();
        let desired = outputs(&[(HDMI, hdmi_off), (DP2, dp2_on)]);

        let configured = configure(&current, &desired, &RULES, &mut backend).expect("configured");

        assert_eq!(configured.shown, desired);
        assert_eq!(
            backend.steps,
            [
                (DP2, Step::Power(Power::On)),
                (HDMI, Step::Power(Power::Off)),
                (DP2, Step::Color(hdr())),
                (HDMI, Step::Color(hdr())),
            ]
        );
    }

    /// The heads of [`Backend`], as the app knows them (their modes).
    fn heads_of(backend: &Backend) -> Vec<crate::output::configure::Head> {
        backend.heads.heads().to_vec()
    }

    /// m5b-plan H1a (4.9): HDR asked of a head whose mode is faster than the rules allow is
    /// asked in the fastest mode of the same size they allow (DP-2's 143.998 Hz becomes
    /// 60 Hz); what is not HDR, what the rules allow, and HDR the head shows already in that
    /// mode are left as asked, and so is a size without a mode the rules allow (the rules
    /// then refuse it).
    #[test]
    fn hdr_above_the_limit_is_asked_in_the_fastest_mode_of_its_size_the_rules_allow() {
        let backend = Backend::new();
        let heads = heads_of(&backend);
        let mut fast_hdr = dp2(143_998);
        fast_hdr.color = hdr();
        let sdr_shown = outputs(&[(DP2, dp2(143_998))]);
        let hdr_shown = outputs(&[(DP2, fast_hdr)]);
        let mut slow_hdr = dp2(60_000);
        slow_hdr.color = hdr();
        let wanted = |desired, shown: &DesiredOutputs, rules: &Rules| {
            *hdr_modes(&outputs(&[(DP2, desired)]), shown, &heads, rules)
                .get(DP2)
                .expect("DP-2")
        };

        assert_eq!(wanted(fast_hdr, &sdr_shown, &RULES), slow_hdr, "60 Hz");
        assert_eq!(
            wanted(fast_hdr, &DesiredOutputs::default(), &RULES),
            slow_hdr
        );
        assert_eq!(
            wanted(dp2(143_998), &sdr_shown, &RULES),
            dp2(143_998),
            "SDR"
        );
        assert_eq!(
            wanted(fast_hdr, &hdr_shown, &RULES),
            fast_hdr,
            "shown already"
        );
        assert_eq!(wanted(slow_hdr, &sdr_shown, &RULES), slow_hdr);
        let raised = Rules {
            hdr_max_refresh_mhz: 143_998,
        };
        assert_eq!(wanted(fast_hdr, &sdr_shown, &raised), fast_hdr, "allowed");
        let mut no_slow_mode = fast_hdr;
        no_slow_mode.mode = mode(2560, 1440, 143_998);
        assert_eq!(
            wanted(no_slow_mode, &sdr_shown, &RULES),
            no_slow_mode,
            "no mode of that size the rules allow"
        );
    }

    /// CP-M5b-2 I4-03 (J-2659): HDR shown in the mode `hdr_modes` chose for a faster ask
    /// (asked 143.998 Hz, shown 60 Hz HDR) is left as shown when the limit is lowered below
    /// it (to 30 Hz: no modeset to 30 Hz) or below every mode of its size (the rules then
    /// leave what is shown instead of refusing every change); a limit that allows a faster
    /// mode of the size takes it. A head that shows HDR faster than it is asked was not
    /// chosen for the ask: it gets the fastest mode allowed.
    #[test]
    fn hdr_shown_in_the_mode_chosen_for_it_stays_under_a_lowered_limit() {
        let backend = Backend::new();
        let heads = heads_of(&backend);
        let with = |refresh_mhz| {
            let mut output = dp2(refresh_mhz);
            output.color = hdr();
            output
        };
        let wanted = |desired, shown: DesiredOutput, limit| {
            let rules = Rules {
                hdr_max_refresh_mhz: limit,
            };
            *hdr_modes(
                &outputs(&[(DP2, desired)]),
                &outputs(&[(DP2, shown)]),
                &heads,
                &rules,
            )
            .get(DP2)
            .expect("DP-2")
        };
        let (asked, chosen) = (with(143_998), with(60_000));

        assert_eq!(
            wanted(asked, chosen, 60_000),
            chosen,
            "the limit it was chosen under"
        );
        assert_eq!(wanted(asked, chosen, 30_000), chosen, "a lowered limit");
        assert_eq!(
            wanted(asked, chosen, 20_000),
            chosen,
            "no mode of its size allowed"
        );
        assert_eq!(wanted(asked, chosen, 143_998), asked, "a raised limit");
        assert_eq!(
            wanted(asked, dp2(60_000), 30_000),
            with(30_000),
            "a head that shows SDR"
        );
        assert_eq!(
            wanted(chosen, with(143_998), 30_000),
            with(30_000),
            "HDR shown faster than asked"
        );
    }

    /// m5b-plan H1a: `hdr on` at 143.998 Hz is one plan, its steps in order: the modeset to
    /// 60 Hz (the head made anew), then the HDR color; nothing is left unfinished.
    #[test]
    fn hdr_on_at_144_hz_is_one_plan_the_modeset_to_60_hz_then_the_color() {
        let current = outputs(&[(DP2, dp2(143_998))]);
        let mut backend = Backend::showing(&current);
        backend.steps.clear();
        let mut asked = dp2(143_998);
        asked.color = hdr();
        let desired = hdr_modes(
            &outputs(&[(DP2, asked)]),
            &current,
            &heads_of(&backend),
            &RULES,
        );

        let configured = configure(&current, &desired, &RULES, &mut backend).expect("configured");

        let mut hdr_60 = dp2(60_000);
        hdr_60.color = hdr();
        assert_eq!(configured.shown, outputs(&[(DP2, hdr_60)]));
        assert!(configured.refused.is_empty() && configured.unfinished.is_empty());
        assert_eq!(
            backend.steps,
            [(DP2, Step::Color(hdr()))],
            "the color after the modeset"
        );
        assert_eq!(
            backend.take(),
            (
                vec![
                    TtyEntry::CrtcOff(CRTCS[0]),
                    TtyEntry::CreateChain {
                        connector: DP2.0,
                        crtc: CRTCS[0],
                        implicit: false
                    }
                ],
                vec![(DP2, hdr())],
                vec![]
            )
        );
        assert_eq!(
            backend
                .kms_drives()
                .values()
                .map(|d| d.drive.mode)
                .collect::<Vec<_>>(),
            [mode(3840, 2160, 60_000)]
        );
    }

    /// m5b-plan H1a: the HDR color of a plan refused after its modeset leaves the plan
    /// unfinished, for the caller to bring the head back to the mode and the color it had;
    /// a color refused without a modeset leaves none.
    #[test]
    fn a_refused_color_after_the_modeset_of_an_hdr_plan_leaves_it_unfinished() {
        let current = outputs(&[(DP2, dp2(143_998))]);
        let mut backend = Backend::showing(&current);
        backend.refuse_hdr = true;
        let mut hdr_60 = dp2(60_000);
        hdr_60.color = hdr();

        let configured = configure(&current, &outputs(&[(DP2, hdr_60)]), &RULES, &mut backend)
            .expect("configured");

        assert_eq!(
            configured.shown,
            outputs(&[(DP2, dp2(60_000))]),
            "SDR for now"
        );
        assert_eq!(
            configured.unfinished,
            [HdrModePlan {
                head: DP2,
                mode: mode(3840, 2160, 60_000),
                color: hdr(),
                before: (mode(3840, 2160, 143_998), DesiredColor::Sdr),
            }]
        );
        assert_eq!(configured.refused.len(), 1, "{:?}", configured.refused);

        let current = outputs(&[(DP2, dp2(60_000))]);
        let mut backend = Backend::showing(&current);
        backend.refuse_hdr = true;
        let configured = configure(&current, &outputs(&[(DP2, hdr_60)]), &RULES, &mut backend)
            .expect("configured");
        assert!(configured.unfinished.is_empty(), "no modeset");
        assert_eq!(configured.refused.len(), 1);
    }
}
