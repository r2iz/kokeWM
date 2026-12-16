// SPDX-License-Identifier: GPL-3.0-or-later
//! What a run's drm.debug says (m5b-plan 4.9, H2; S10's s10-144): the DP links i915 computed,
//! from its KMS lines in `kernel.log` (drm.debug's category KMS, 0x4: the connector's
//! `Limiting display bpp` (S3's kernel: `Limiting target display pipe bpp`), `intel_dp`'s
//! `DP link limits` and `DP lane count` lines, written one after the other for each
//! computation, TEST_ONLY commits' too, and a `config failure` for one that failed), and whether
//! `scripts/drm-debug-guard.sh` set drm.debug back to the value it found (its log, which
//! `tty-run.sh` keeps as `drm-debug.log`). The pipe's bpp, the link and DSC are what
//! userspace cannot read (m5b-plan 1.3); the framebuffer's format and the `max bpc` property
//! are kokewm's own lines (PR-26 records the four apart).

use std::collections::BTreeMap;
use std::fmt;

use super::Report;
use super::run_dir::RunFiles;

/// One DP link i915 computed for a connector's mode.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LinkComputation {
    /// The connector, from the line that limits the pipe's bpp: `DP-2`.
    pub(crate) connector: Option<String>,
    /// The pipe's bpp that the connector's `max bpc` property allows (`max requested bpp`:
    /// 3 × max bpc), and the EDID's.
    pub(crate) max_requested_bpp: Option<u32>,
    pub(crate) edid_bpp: Option<u32>,
    /// The mode's pixel clock in kHz (`DP link limits`).
    pub(crate) pixel_clock_khz: Option<u32>,
    /// The bits per pixel of the pipe the driver chose (`bpp input`).
    pub(crate) pipe_bpp: u32,
    /// The link's rate in kHz (`clock`: 810000 is HBR3, 540000 HBR2) and its lanes.
    pub(crate) port_clock_khz: u32,
    pub(crate) lanes: u32,
    /// DSC's bits per pixel as the line writes them (`10.0000`); `None` for an
    /// uncompressed link (`compressed 0.0000`).
    pub(crate) compressed_bpp: Option<String>,
}

impl fmt::Display for LinkComputation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let known = |v: Option<u32>| v.map_or_else(|| "?".to_owned(), |v| v.to_string());
        write!(
            f,
            "{} at pixel clock {} kHz: pipe {} bpp (max bpc allows {}, EDID {}), link {} kHz x {} \
             lanes, DSC ",
            self.connector.as_deref().unwrap_or("?"),
            known(self.pixel_clock_khz),
            self.pipe_bpp,
            known(self.max_requested_bpp),
            known(self.edid_bpp),
            self.port_clock_khz,
            self.lanes
        )?;
        match &self.compressed_bpp {
            None => f.write_str("off"),
            Some(bpp) => write!(f, "{bpp} bpp"),
        }
    }
}

/// The text of a kernel log line of DRM's debug after its prefix (`[drm:<function> [i915]] `).
fn drm_text(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once(" [drm:")?;
    rest.split_once("] ").map(|(_, text)| text)
}

/// The number after `key ` in `text`, up to the next space, comma or parenthesis.
fn number_after(text: &str, key: &str) -> Option<u32> {
    let (_, rest) = text.split_once(key)?;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// The word after `key ` in `text`.
fn word_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(key)?;
    rest.split([' ', ',', ')']).next()
}

/// The connector, its EDID's bpp and the bpp its `max bpc` property asks for, when `text`
/// is the line that limits the pipe's bpp: 6.17.9's `Limiting display bpp to` or S3's
/// kernel's `Limiting target display pipe bpp to`.
fn pipe_bpp_limit(text: &str) -> Option<LinkComputation> {
    if !text.contains("] Limiting display bpp to ")
        && !text.contains("] Limiting target display pipe bpp to ")
    {
        return None;
    }
    Some(LinkComputation {
        connector: text
            .strip_prefix("[CONNECTOR:")
            .and_then(|rest| rest.split_once(':'))
            .and_then(|(_, rest)| rest.split_once(']'))
            .map(|(name, _)| name.to_owned()),
        edid_bpp: number_after(text, "(EDID bpp "),
        max_requested_bpp: number_after(text, "max requested bpp "),
        ..LinkComputation::default()
    })
}

/// The DP link computations in the kernel log `kernel`, in its order. A computation is its
/// choice (`DP lane count`) with the lines of its own before it: a connector line starts one,
/// and a `config failure` ends one without a choice; link limits after limits not yet
/// chosen start one, but only of another link (another encoder and CRTC) since the same
/// link's limits again are its own retry with DSC.
pub(crate) fn link_computations(kernel: &str) -> Vec<LinkComputation> {
    let mut found = Vec::new();
    let mut next = LinkComputation::default();
    // The link (`[ENCODER:…][CRTC:…]`) of the limits read since the last choice.
    let mut limited: Option<&str> = None;
    for text in kernel.lines().filter_map(drm_text) {
        if let Some(limit) = pipe_bpp_limit(text) {
            next = limit;
            limited = None;
        } else if text.contains("] config failure: ") {
            next = LinkComputation::default();
            limited = None;
        } else if let Some((link, _)) = text.split_once(" DP link limits: ") {
            if limited.is_some_and(|before| before != link) {
                next = LinkComputation::default();
            }
            limited = Some(link);
            next.pixel_clock_khz = number_after(text, "pixel clock ");
        } else if let Some(choice) = text.strip_prefix("DP lane count ") {
            let (Some(lanes), Some(port), Some(pipe), Some(compressed)) = (
                number_after(text, "DP lane count "),
                number_after(choice, " clock "),
                number_after(choice, " bpp input "),
                word_after(choice, " compressed "),
            ) else {
                continue;
            };
            let uncompressed = compressed.chars().all(|c| c == '0' || c == '.');
            let mut computation = std::mem::take(&mut next);
            limited = None;
            computation.lanes = lanes;
            computation.port_clock_khz = port;
            computation.pipe_bpp = pipe;
            computation.compressed_bpp = (!uncompressed).then(|| compressed.to_owned());
            found.push(computation);
        }
    }
    found
}

/// What `scripts/drm-debug-guard.sh` logged of drm.debug.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GuardRecord {
    /// The value it found (`saved V`).
    pub(crate) saved: Option<String>,
    /// The value it set and what drm.debug read back (`set V read=R`).
    pub(crate) set: Option<(String, String)>,
    /// What it set back and what drm.debug read back then (`restored V read=R`).
    pub(crate) restored: Option<(String, String)>,
}

/// drm.debug's value as the kernel writes it: `0x4` or `4`.
fn param_value(text: &str) -> Option<u64> {
    match text.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

impl GuardRecord {
    /// The record of the guard's log `log`.
    pub(crate) fn of(log: &str) -> Self {
        let mut record = Self::default();
        let written = |rest: &str| {
            rest.split_once(" read=")
                .map(|(value, read)| (value.to_owned(), read.to_owned()))
        };
        for line in log.lines() {
            if let Some(value) = line.strip_prefix("saved ") {
                record.saved = Some(value.to_owned());
            } else if let Some(rest) = line.strip_prefix("set ") {
                record.set = written(rest);
            } else if let Some(rest) = line.strip_prefix("restored ") {
                record.restored = written(rest);
            }
        }
        record
    }

    /// Whether drm.debug read back as the value the guard found, once it set it back.
    pub(crate) fn restored_as_saved(&self) -> bool {
        let saved = self.saved.as_deref().and_then(param_value);
        let read = self
            .restored
            .as_ref()
            .and_then(|(_, read)| param_value(read));
        saved.is_some() && saved == read
    }
}

impl Report {
    /// The checks of drm.debug for a run that had its guard (`drm-debug.log`): set, set back
    /// as it was found, and the KMS lines in `kernel.log`; and for every run whose
    /// `kernel.log` has DP link computations, each distinct one with its count, a note.
    pub(super) fn check_drm_debug(&mut self, files: &RunFiles) {
        let computations = files
            .kernel_log
            .as_deref()
            .map(link_computations)
            .unwrap_or_default();
        if let Some(log) = &files.drm_debug_log {
            let record = GuardRecord::of(log);
            match &record.set {
                Some((value, read)) => self.require(
                    param_value(value).is_some() && param_value(value) == param_value(read),
                    format!("drm.debug: set to {value} by its guard (read back {read})"),
                ),
                None => self.require(
                    false,
                    "drm.debug: not set by its guard (drm-debug.log)".to_owned(),
                ),
            }
            let saved = record.saved.as_deref().unwrap_or("?");
            if record.restored_as_saved() {
                let read = record.restored.as_ref().map_or("?", |(_, read)| read);
                self.require(
                    true,
                    format!("drm.debug: set back to {saved} by its guard (read back {read})"),
                );
            } else {
                let what = record.restored.as_ref().map_or_else(
                    || "no restored line".to_owned(),
                    |(value, read)| format!("restored {value} read={read}"),
                );
                self.require(
                    false,
                    format!(
                        "drm.debug: not set back to {saved} by its guard ({what}): echo \
                         {saved} | sudo tee /sys/module/drm/parameters/debug"
                    ),
                );
            }
            self.require(
                !computations.is_empty(),
                format!(
                    "drm.debug: {} DP link computations in kernel.log",
                    computations.len()
                ),
            );
        }
        let mut distinct: BTreeMap<&LinkComputation, usize> = BTreeMap::new();
        for computation in &computations {
            *distinct.entry(computation).or_default() += 1;
        }
        for (computation, count) in distinct {
            self.note(format!("drm.debug: {count}x {computation}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GuardRecord, LinkComputation, link_computations};
    use crate::tty_report::Report;
    use crate::tty_report::run_dir::RunFiles;

    /// S3's HDR switch at 4K60 (2026-10-01, drm.debug 0x14; `docs/research/evidence/tty-s3/`,
    /// hdr-probe-commit's kernel.log): the SDR mode at 24 bpp on HBR2, then HDR at 30 bpp,
    /// which the driver trains the link to HBR3 for.
    const S3_SWITCH: &str = "\
[417010.619895] archlinux kernel: i915 0000:03:00.0: [drm:intel_atomic_check [i915]] [CONNECTOR:521:DP-2] Limiting target display pipe bpp to 24 (EDID bpp 30, max requested bpp 24, max platform bpp 36)
[417010.620005] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_config_limits [i915]] [ENCODER:520:DDI B/PHY B][CRTC:151:pipe A] DP link limits: pixel clock 594000 kHz DSC off max lanes 4 max rate 810000 max pipe_bpp 24 min link_bpp 18.0000 max link_bpp 24.0000
[417010.620114] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_output_format [i915]] DP lane count 4 clock 540000 bpp input 24 compressed 0.0000 HDR no link rate required 1782000 available 2160000
[417010.620217] archlinux kernel: i915 0000:03:00.0: [drm:intel_atomic_check [i915]] [CRTC:151:pipe A] hw max bpp: 24, pipe bpp: 24, dithering: 0
[417010.677501] archlinux kernel: i915 0000:03:00.0: [drm:intel_atomic_check [i915]] [CONNECTOR:521:DP-2] Limiting target display pipe bpp to 24 (EDID bpp 30, max requested bpp 24, max platform bpp 36)
[417010.677597] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_config_limits [i915]] [CONNECTOR:521:DP-2] Adjusting requested max pipe bpp 24 -> 30
[417010.677697] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_config_limits [i915]] [ENCODER:520:DDI B/PHY B][CRTC:151:pipe A] DP link limits: pixel clock 594000 kHz DSC off max lanes 4 max rate 810000 max pipe_bpp 30 min link_bpp 30.0000 max link_bpp 30.0000
[417010.677797] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_output_format [i915]] DP lane count 4 clock 810000 bpp input 30 compressed 0.0000 HDR yes link rate required 2227500 available 3240000
[417010.702702] archlinux kernel: i915 0000:03:00.0: [drm:intel_atomic_check [i915]] [CONNECTOR:521:DP-2] Limiting target display pipe bpp to 30 (EDID bpp 30, max requested bpp 30, max platform bpp 36)
[417010.702802] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_config_limits [i915]] [ENCODER:520:DDI B/PHY B][CRTC:151:pipe A] DP link limits: pixel clock 594000 kHz DSC off max lanes 4 max rate 810000 max pipe_bpp 30 min link_bpp 30.0000 max link_bpp 30.0000
[417010.702897] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_output_format [i915]] DP lane count 4 clock 810000 bpp input 30 compressed 0.0000 HDR yes link rate required 2227500 available 3240000
";

    /// What m5b-plan 1.3 expects of HDR at 4K144, in the words of 6.17.9's source
    /// (`intel_display.c`'s `Limiting display bpp to`, and `intel_dp.c`'s lines without the
    /// `min link_bpp` and `HDR` fields; the values are inferred): DSC is not needed while
    /// 18 bpp fits, so the pipe runs at 6 bpc on HBR3 x 4.
    const UHD_144_HDR: &str = "\
[ 5400.000100] archlinux kernel: i915 0000:03:00.0: [drm:intel_atomic_check [i915]] [CONNECTOR:521:DP-2] Limiting display bpp to 30 (EDID bpp 30, max requested bpp 30, max platform bpp 36)
[ 5400.000200] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_config_limits [i915]] [ENCODER:520:DDI B/PHY B][CRTC:151:pipe A] DP link limits: pixel clock 1281580 kHz DSC off max lanes 4 max rate 810000 max pipe_bpp 30 max link_bpp 30.0000
[ 5400.000300] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_config [i915]] DP lane count 4 clock 810000 bpp input 18 compressed 0.0000 link rate required 2883555 available 3240000
";

    /// The same mode compressed: DSC at 10 bpp of a 30 bpp pipe.
    const UHD_144_DSC: &str = "\
[ 5401.000100] archlinux kernel: i915 0000:03:00.0: [drm:intel_atomic_check [i915]] [CONNECTOR:521:DP-2] Limiting display bpp to 30 (EDID bpp 30, max requested bpp 30, max platform bpp 36)
[ 5401.000200] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_config_limits [i915]] [ENCODER:520:DDI B/PHY B][CRTC:151:pipe A] DP link limits: pixel clock 1281580 kHz DSC on max lanes 4 max rate 810000 max pipe_bpp 30 max link_bpp 30.0000
[ 5401.000300] archlinux kernel: i915 0000:03:00.0: [drm:intel_dp_compute_config [i915]] DP lane count 4 clock 810000 bpp input 30 compressed 10.0000 link rate required 1601975 available 3240000
";

    fn computation(
        max_requested_bpp: u32,
        pixel_clock_khz: u32,
        pipe_bpp: u32,
        port_clock_khz: u32,
        compressed_bpp: Option<&str>,
    ) -> LinkComputation {
        LinkComputation {
            connector: Some("DP-2".to_owned()),
            max_requested_bpp: Some(max_requested_bpp),
            edid_bpp: Some(30),
            pixel_clock_khz: Some(pixel_clock_khz),
            pipe_bpp,
            port_clock_khz,
            lanes: 4,
            compressed_bpp: compressed_bpp.map(str::to_owned),
        }
    }

    /// Each computation of S3's switch is its three lines: the connector and the bpp the
    /// `max bpc` property asks for, the mode's pixel clock, then the pipe's bpp, the link and
    /// no DSC. The CRTC's own lines between them are no computation.
    #[test]
    fn the_computations_of_s3s_hdr_switch_are_read() {
        assert_eq!(
            link_computations(S3_SWITCH),
            [
                computation(24, 594_000, 24, 540_000, None),
                computation(24, 594_000, 30, 810_000, None),
                computation(30, 594_000, 30, 810_000, None),
            ]
        );
    }

    /// The lines of 6.17.9's source, without `min link_bpp` or `HDR`, are read alike, and a
    /// compressed link is DSC at its bpp.
    #[test]
    fn the_lines_of_other_kernels_and_dsc_are_read() {
        assert_eq!(
            link_computations(UHD_144_HDR),
            [computation(30, 1_281_580, 18, 810_000, None)]
        );
        assert_eq!(
            link_computations(UHD_144_DSC),
            [computation(30, 1_281_580, 30, 810_000, Some("10.0000"))]
        );
        assert_eq!(
            computation(30, 1_281_580, 18, 810_000, None).to_string(),
            "DP-2 at pixel clock 1281580 kHz: pipe 18 bpp (max bpc allows 30, EDID 30), \
             link 810000 kHz x 4 lanes, DSC off"
        );
        assert_eq!(
            computation(30, 1_281_580, 30, 810_000, Some("10.0000")).to_string(),
            "DP-2 at pixel clock 1281580 kHz: pipe 30 bpp (max bpc allows 30, EDID 30), \
             link 810000 kHz x 4 lanes, DSC 10.0000 bpp"
        );
    }

    /// A choice without the lines before it is a computation of an unknown connector and
    /// mode; the lines before a choice without it make none; other lines are no part of
    /// one.
    #[test]
    fn a_computation_is_its_choice_with_what_came_right_before() {
        let choice = UHD_144_HDR.lines().nth(2).unwrap();
        let lone = link_computations(choice);
        assert_eq!(
            lone,
            [LinkComputation {
                pipe_bpp: 18,
                port_clock_khz: 810_000,
                lanes: 4,
                ..LinkComputation::default()
            }]
        );
        assert_eq!(
            lone[0].to_string(),
            "? at pixel clock ? kHz: pipe 18 bpp (max bpc allows ?, EDID ?), \
             link 810000 kHz x 4 lanes, DSC off"
        );
        let before: String = UHD_144_HDR
            .lines()
            .take(2)
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(link_computations(&before), []);
        // A choice takes only the lines of its own computation: those before the previous
        // choice are spent.
        let twice = format!("{UHD_144_HDR}{choice}\n");
        assert_eq!(link_computations(&twice)[1], lone[0]);
        assert_eq!(link_computations("kernel\n"), []);
    }

    /// 6.17.9's i915 (`intel_display.c:4316-4318`) names the connector in its own words.
    #[test]
    fn the_connector_line_of_6_17_9_is_read() {
        let limit = "[ 5400.000100] archlinux kernel: i915 0000:03:00.0: [drm:intel_atomic_check \
                     [i915]] [CONNECTOR:521:DP-2] Limiting display bpp to 30 (EDID bpp 30, max \
                     requested bpp 30, max platform bpp 36)\n";
        let choice = UHD_144_HDR.lines().nth(2).unwrap();
        assert_eq!(
            link_computations(&format!("{limit}{choice}\n")),
            [LinkComputation {
                connector: Some("DP-2".to_owned()),
                max_requested_bpp: Some(30),
                edid_bpp: Some(30),
                pipe_bpp: 18,
                port_clock_khz: 810_000,
                lanes: 4,
                ..LinkComputation::default()
            }]
        );
    }

    const LIMIT_DP2: &str = "[ 6000.000100] archlinux kernel: i915 0000:03:00.0: \
        [drm:intel_atomic_check [i915]] [CONNECTOR:521:DP-2] Limiting display bpp to 30 (EDID \
        bpp 30, max requested bpp 30, max platform bpp 36)\n";
    const LIMITS_PIPE_A: &str = "[ 6000.000200] archlinux kernel: i915 0000:03:00.0: \
        [drm:intel_dp_compute_config_limits [i915]] [ENCODER:520:DDI B/PHY B][CRTC:151:pipe A] \
        DP link limits: pixel clock 1281580 kHz DSC off max lanes 4 max rate 810000 max pipe_bpp \
        30 max link_bpp 30.0000\n";
    const FAILURE_DDI_B: &str = "[ 6000.000300] archlinux kernel: i915 0000:03:00.0: \
        [drm:intel_atomic_check [i915]] [ENCODER:520:DDI B/PHY B] config failure: -22\n";
    const LIMITS_PIPE_B: &str = "[ 6000.000400] archlinux kernel: i915 0000:03:00.0: \
        [drm:intel_dp_compute_config_limits [i915]] [ENCODER:530:DDI TC1/PHY TC1][CRTC:252:pipe \
        B] DP link limits: pixel clock 594000 kHz DSC off max lanes 4 max rate 540000 max \
        pipe_bpp 24 max link_bpp 24.0000\n";
    const LIMIT_DP1: &str = "[ 6000.000500] archlinux kernel: i915 0000:03:00.0: \
        [drm:intel_atomic_check [i915]] [CONNECTOR:531:DP-1] Limiting display bpp to 24 (EDID \
        bpp 24, max requested bpp 24, max platform bpp 36)\n";
    const CHOICE_PIPE_B: &str = "[ 6000.000600] archlinux kernel: i915 0000:03:00.0: \
        [drm:intel_dp_compute_config [i915]] DP lane count 4 clock 540000 bpp input 24 compressed \
        0.0000 link rate required 1782000 available 2160000\n";

    /// A connector line of 6.17.9 in the words of S3's kernel (`docs/research/evidence/tty-s3/`).
    fn in_s3s_words(line: &str) -> String {
        line.replace(
            "Limiting display bpp to",
            "Limiting target display pipe bpp to",
        )
    }

    fn of_pipe_b(
        connector: Option<&str>,
        bpp: Option<u32>,
        pixel_clock_khz: Option<u32>,
    ) -> LinkComputation {
        LinkComputation {
            connector: connector.map(str::to_owned),
            max_requested_bpp: bpp,
            edid_bpp: bpp,
            pixel_clock_khz,
            pipe_bpp: 24,
            port_clock_khz: 540_000,
            lanes: 4,
            compressed_bpp: None,
        }
    }

    /// A computation that failed (`config failure`, 6.17.9's `intel_display.c:4712`) gives
    /// none of its lines to the next: another output's link after it is of an unknown
    /// connector, not the failed one's.
    #[test]
    fn a_failed_computation_lends_nothing_to_the_next() {
        for limit in [LIMIT_DP2.to_owned(), in_s3s_words(LIMIT_DP2)] {
            let kernel =
                format!("{limit}{LIMITS_PIPE_A}{FAILURE_DDI_B}{LIMITS_PIPE_B}{CHOICE_PIPE_B}");
            assert_eq!(
                link_computations(&kernel),
                [of_pipe_b(None, None, Some(594_000))]
            );
        }
    }

    /// A connector line starts a computation: the pixel clock of one that ended without a
    /// choice is not its.
    #[test]
    fn a_connector_line_starts_a_computation() {
        for limit in [LIMIT_DP1.to_owned(), in_s3s_words(LIMIT_DP1)] {
            let kernel = format!("{LIMIT_DP2}{LIMITS_PIPE_A}{limit}{CHOICE_PIPE_B}");
            assert_eq!(
                link_computations(&kernel),
                [of_pipe_b(Some("DP-1"), Some(24), None)]
            );
        }
    }

    /// The link limits of another encoder and CRTC start a computation of an unknown
    /// connector.
    #[test]
    fn the_limits_of_another_link_start_a_computation() {
        for limit in [LIMIT_DP2.to_owned(), in_s3s_words(LIMIT_DP2)] {
            let kernel = format!("{limit}{LIMITS_PIPE_A}{LIMITS_PIPE_B}{CHOICE_PIPE_B}");
            assert_eq!(
                link_computations(&kernel),
                [of_pipe_b(None, None, Some(594_000))]
            );
        }
    }

    /// The same encoder and CRTC's limits again are the same computation's: 6.17.9 limits
    /// the link once more when it tries DSC (`intel_dp.c:2653` and `:2687`).
    #[test]
    fn the_limits_of_a_dsc_retry_are_its_computations() {
        let try_dsc = "[ 6000.000250] archlinux kernel: i915 0000:03:00.0: \
            [drm:intel_dp_compute_config [i915]] Try DSC (fallback=yes, joiner=no, force=no)\n";
        let dsc_limits = LIMITS_PIPE_A.replace("DSC off", "DSC on");
        let dsc_choice = UHD_144_DSC.lines().nth(2).unwrap();
        for limit in [LIMIT_DP2.to_owned(), in_s3s_words(LIMIT_DP2)] {
            let kernel = format!("{limit}{LIMITS_PIPE_A}{try_dsc}{dsc_limits}{dsc_choice}\n");
            assert_eq!(
                link_computations(&kernel),
                [computation(30, 1_281_580, 30, 810_000, Some("10.0000"))]
            );
        }
    }

    const GUARD_LOG: &str = "\
guard pid=4242 value=0x4 hold=/home/u/git/kokeWM/target/tty-runs/drm-debug.hold
saved 0x0
waiting for the hold
held pid=4300
set 0x4 read=0x4
released why=hold-removed
restored 0x0 read=0x0
";

    /// The guard's record: what it found, set and set back; drm.debug is back when it read
    /// back as the value found, whether written in hex or in decimal.
    #[test]
    fn the_guard_record_says_whether_drm_debug_is_back() {
        let record = GuardRecord::of(GUARD_LOG);
        assert_eq!(
            record,
            GuardRecord {
                saved: Some("0x0".to_owned()),
                set: Some(("0x4".to_owned(), "0x4".to_owned())),
                restored: Some(("0x0".to_owned(), "0x0".to_owned())),
            }
        );
        assert!(record.restored_as_saved());
        let decimal = GUARD_LOG
            .replace("saved 0x0", "saved 0")
            .replace("restored 0x0 read=0x0", "restored 0 read=0x0");
        assert!(GuardRecord::of(&decimal).restored_as_saved());
        let not_back = GUARD_LOG.replace("read=0x0", "read=0x4");
        assert!(!GuardRecord::of(&not_back).restored_as_saved());
        let killed = GUARD_LOG.replace("restored 0x0 read=0x0\n", "");
        assert!(!GuardRecord::of(&killed).restored_as_saved());
        assert!(!GuardRecord::of("").restored_as_saved());
    }

    fn checks(files: &RunFiles) -> String {
        let mut report = Report {
            name: "20261016-120000-s10-144".to_owned(),
            checks: Vec::new(),
        };
        report.check_drm_debug(files);
        report.to_string()
    }

    /// A run that had its guard passes when drm.debug was set, set back and its lines are in
    /// kernel.log, and notes each distinct link with its count; it fails without the lines,
    /// or when drm.debug is not back, naming the root command that puts it back.
    #[test]
    fn a_run_with_its_guard_checks_drm_debug_and_notes_its_links() {
        let files = RunFiles {
            kernel_log: Some(format!("{UHD_144_HDR}{UHD_144_HDR}{UHD_144_DSC}")),
            drm_debug_log: Some(GUARD_LOG.to_owned()),
            ..RunFiles::default()
        };
        assert_eq!(
            checks(&files),
            "20261016-120000-s10-144: PASS\n\
             \x20 ok    drm.debug: set to 0x4 by its guard (read back 0x4)\n\
             \x20 ok    drm.debug: set back to 0x0 by its guard (read back 0x0)\n\
             \x20 ok    drm.debug: 3 DP link computations in kernel.log\n\
             \x20 note  drm.debug: 2x DP-2 at pixel clock 1281580 kHz: pipe 18 bpp (max bpc \
             allows 30, EDID 30), link 810000 kHz x 4 lanes, DSC off\n\
             \x20 note  drm.debug: 1x DP-2 at pixel clock 1281580 kHz: pipe 30 bpp (max bpc \
             allows 30, EDID 30), link 810000 kHz x 4 lanes, DSC 10.0000 bpp\n"
        );
        let unset = RunFiles {
            kernel_log: Some("kernel\n".to_owned()),
            drm_debug_log: Some(GUARD_LOG.replace("read=0x0", "read=0x4")),
            ..RunFiles::default()
        };
        assert_eq!(
            checks(&unset),
            "20261016-120000-s10-144: FAIL\n\
             \x20 ok    drm.debug: set to 0x4 by its guard (read back 0x4)\n\
             \x20 FAIL  drm.debug: not set back to 0x0 by its guard (restored 0x0 read=0x4): \
             echo 0x0 | sudo tee /sys/module/drm/parameters/debug\n\
             \x20 FAIL  drm.debug: 0 DP link computations in kernel.log\n"
        );
        let never = RunFiles {
            drm_debug_log: Some(
                "guard pid=1 value=0x4 hold=/h\nsaved 0x0\nwaiting for the hold\n".to_owned(),
            ),
            ..RunFiles::default()
        };
        assert_eq!(
            checks(&never),
            "20261016-120000-s10-144: FAIL\n\
             \x20 FAIL  drm.debug: not set by its guard (drm-debug.log)\n\
             \x20 FAIL  drm.debug: not set back to 0x0 by its guard (no restored line): \
             echo 0x0 | sudo tee /sys/module/drm/parameters/debug\n\
             \x20 FAIL  drm.debug: 0 DP link computations in kernel.log\n"
        );
    }

    /// A run without the guard (drm.debug the user set by hand, or none) only notes the
    /// links it finds.
    #[test]
    fn a_run_without_its_guard_only_notes_the_links() {
        let files = RunFiles {
            kernel_log: Some(S3_SWITCH.to_owned()),
            ..RunFiles::default()
        };
        assert_eq!(
            checks(&files),
            "20261016-120000-s10-144: PASS\n\
             \x20 note  drm.debug: 1x DP-2 at pixel clock 594000 kHz: pipe 24 bpp (max bpc \
             allows 24, EDID 30), link 540000 kHz x 4 lanes, DSC off\n\
             \x20 note  drm.debug: 1x DP-2 at pixel clock 594000 kHz: pipe 30 bpp (max bpc \
             allows 24, EDID 30), link 810000 kHz x 4 lanes, DSC off\n\
             \x20 note  drm.debug: 1x DP-2 at pixel clock 594000 kHz: pipe 30 bpp (max bpc \
             allows 30, EDID 30), link 810000 kHz x 4 lanes, DSC off\n"
        );
        assert_eq!(
            checks(&RunFiles::default()),
            "20261016-120000-s10-144: PASS\n"
        );
    }
}
