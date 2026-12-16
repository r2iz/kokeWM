// SPDX-License-Identifier: GPL-3.0-or-later
//! How the probe's findings read in the log: the target and the initial values, each
//! request (what --dry-run prints and a run sends), and the TEST_ONLY table with the switch
//! and the restore. The lines are logfmt-like so that the S3 analysis can grep them.

use crate::atomic::{AtomicRequest, CommitFlags};
use crate::edid::hdr_sink;
use crate::facts::{Connector, Crtc, Properties, Property, PropertyKind};
use crate::hdr_metadata::{BLOB_SIZE, StaticMetadata};
use crate::log::Log;
use crate::plan::{ProbePlan, Variant};
use crate::restore::{RESTORE_HINT, Restored};
use crate::sequence::{Limits, Report, Switch, Timing};
use crate::test_image::MAX_LEVEL;

/// The target, the connector's and CRTC's color properties, and the sink's HDR block.
pub(crate) fn start(
    log: &Log,
    connector: &Connector,
    crtc: Option<&Crtc>,
    plan: Option<&ProbePlan>,
) {
    if let Some(plan) = plan {
        let t = &plan.target;
        log.line(format_args!(
            "target connector={} id={} crtc={} crtc_was_current={} plane={} mode={}",
            t.connector_name, t.connector, t.crtc, t.crtc_was_current, t.plane, t.mode
        ));
    }
    let props = &connector.properties;
    let mut fields = vec![field(props, "Colorspace", Property::shown)];
    fields.push(field(props, "HDR_OUTPUT_METADATA", metadata_shown));
    fields.push(field(props, "max bpc", Property::shown));
    if let Some(PropertyKind::Range { min, max }) = props.get("max bpc").map(|p| &p.kind) {
        fields.push(format!("max_bpc_range={min}..={max}"));
    }
    fields.push(field(props, "Broadcast RGB", Property::shown));
    log.line(format_args!("initial connector {}", fields.join(" ")));
    if let Some(crtc) = crtc {
        let fields: Vec<String> = ["GAMMA_LUT", "DEGAMMA_LUT", "CTM", "VRR_ENABLED"]
            .iter()
            .map(|name| field(&crtc.properties, name, Property::shown))
            .collect();
        log.line(format_args!("initial crtc {}", fields.join(" ")));
    }
    log.line(edid(props.get("EDID")));
}

/// `request` and its flags, one write per line.
pub(crate) fn request(log: &Log, label: &str, request: &AtomicRequest, flags: CommitFlags) {
    writes(log, label, &flags.to_string(), request);
}

/// Every request a probe of `plan` sends, in order (--dry-run).
pub(crate) fn planned(log: &Log, plan: &ProbePlan, commit: bool) {
    let (width, height) = (plan.target.mode.hdisplay, plan.target.mode.vdisplay);
    let images = if commit { "1, 2, 3" } else { "1" };
    log.line(format_args!(
        "images {images}: {width}x{height} XR24 LINEAR dumb buffers, channels at most {MAX_LEVEL}/255 (about 203 cd/m2 as PQ)"
    ));
    log.line(format_args!(
        "hdr metadata blob ({BLOB_SIZE} bytes): {}",
        plan.metadata
    ));
    request(log, "baseline", &plan.baseline, CommitFlags::ALLOW_MODESET);
    for flags in [
        CommitFlags::TEST_ONLY,
        CommitFlags::TEST_ONLY | CommitFlags::ALLOW_MODESET,
    ] {
        for (variant, test) in &plan.variants {
            request(log, &format!("test {variant}"), test, flags);
        }
    }
    if commit {
        let limits = Limits::PROBE;
        let flip = CommitFlags::NONBLOCK | CommitFlags::PAGE_FLIP_EVENT;
        let switch = format!("<least (e) needed>|{flip}");
        log.line(format_args!(
            "switch (only if (e) passed a TEST_ONLY check): image 1 for {} ms, then",
            limits.sdr_hold.as_millis()
        ));
        writes(log, "switch to HDR", &switch, plan.variant(Variant::All));
        request(log, "flip to image 2", &plan.flip_to(2), flip);
        log.line(format_args!(
            "image 2 for {} ms, then",
            limits.hdr_hold.as_millis()
        ));
        writes(log, "switch to SDR", &switch, &plan.restore);
        request(log, "flip to image 3", &plan.flip_to(3), flip);
        log.line(format_args!(
            "image 3 for {} ms, then",
            limits.back_hold.as_millis()
        ));
    }
    request(log, "restore", &plan.restore, CommitFlags::ALLOW_MODESET);
    log.line(format_args!(
        "the restore also runs on a signal, an error, a panic and at the {} s limit, unless the seat paused the session",
        Limits::PROBE.total.as_secs()
    ));
}

/// The TEST_ONLY table, the switch and the restore.
pub(crate) fn summary(log: &Log, report: &Report) {
    log.line(match &report.baseline {
        Some(Ok(took)) => format!("baseline ok ioctl_ms={}", took.as_millis()),
        Some(Err(e)) => format!("baseline refused {e}"),
        None => "baseline not made".to_owned(),
    });
    let without = CommitFlags::TEST_ONLY;
    let with = CommitFlags::TEST_ONLY | CommitFlags::ALLOW_MODESET;
    if !report.tests.is_empty() {
        log.line(format_args!(
            "{:<40} {:<18} {}",
            "variant", "no ALLOW_MODESET", "ALLOW_MODESET"
        ));
        for variant in Variant::ALL {
            let cell = |flags: CommitFlags| match report
                .tests
                .iter()
                .find(|t| t.variant == variant && t.flags == flags)
            {
                Some(test) => match test.result {
                    Ok(()) => "ok".to_owned(),
                    Err(e) => e.to_string(),
                },
                None => "-".to_owned(),
            };
            log.line(format_args!(
                "{:<40} {:<18} {}",
                variant.to_string(),
                cell(without),
                cell(with)
            ));
        }
        log.line(match report.least_flags_for_e() {
            Some(CommitFlags::NONE) => "answer (e) passes TEST_ONLY without ALLOW_MODESET",
            Some(_) => "answer (e) passes TEST_ONLY only with ALLOW_MODESET",
            None => "answer (e) passes TEST_ONLY in neither form",
        });
    }
    match &report.switch {
        None => log.line("switch not requested"),
        Some(Switch::Skipped) => log.line("switch skipped: (e) passed neither TEST_ONLY check"),
        Some(Switch::Made {
            flags,
            to_hdr,
            to_sdr,
        }) => {
            log.line(format_args!("switch flags={flags}"));
            log.line(format_args!("switch to_hdr {}", timing(to_hdr.as_ref())));
            log.line(format_args!("switch to_sdr {}", timing(to_sdr.as_ref())));
        }
    }
    log.line(match &report.restored {
        None => "restore not needed: nothing was committed".to_owned(),
        Some(Restored::Verified { attempts }) => format!("restore verified attempts={attempts}"),
        Some(Restored::Mismatch(found)) => {
            format!("restore MISMATCH (property, written, read) {found:?}: run {RESTORE_HINT}")
        }
        Some(Restored::Refused(e)) => format!("restore REFUSED {e}: run {RESTORE_HINT}"),
        Some(Restored::Unreadable(e)) => {
            format!("restore UNVERIFIED (cannot read back: {e}): run {RESTORE_HINT}")
        }
        Some(Restored::SessionLost) => format!(
            "restore REFUSED: not the DRM master (the seat paused the session): run {RESTORE_HINT}"
        ),
    });
    log.line(match &report.stopped {
        None => "result complete".to_owned(),
        Some(stopped) => format!("result ended early: {stopped}"),
    });
    log.line(format_args!(
        "hint if the colors stay wrong: {RESTORE_HINT}"
    ));
}

/// The header line of a request and one line per write.
fn writes(log: &Log, label: &str, flags: &str, request: &AtomicRequest) {
    log.line(format_args!(
        "request {label} flags={flags} writes={}",
        request.writes().len()
    ));
    for w in request.writes() {
        let meaning = w
            .meaning
            .as_deref()
            .map(|m| format!(" # {m}"))
            .unwrap_or_default();
        log.line(format_args!(
            "  {} {} ({}) = {}{meaning}",
            w.object, w.property, w.property_id, w.value
        ));
    }
}

/// `name=value` in logfmt: spaces become underscores in the name, and a value with spaces
/// is quoted.
fn field(properties: &Properties, name: &str, shown: impl Fn(&Property) -> String) -> String {
    let value = properties
        .get(name)
        .map_or_else(|| "absent".to_owned(), shown);
    let key = name.replace(' ', "_");
    if value.contains(' ') {
        format!("{key}={value:?}")
    } else {
        format!("{key}={value}")
    }
}

/// HDR_OUTPUT_METADATA as it reads, with the blob decoded when its bytes were read.
fn metadata_shown(property: &Property) -> String {
    match (&property.blob, property.value) {
        (_, 0) => "none".to_owned(),
        (None, id) => format!("blob {id}"),
        (Some(bytes), id) => match StaticMetadata::from_blob(bytes) {
            Ok(metadata) => format!("blob {id}: {metadata}"),
            Err(e) => format!("blob {id}: {e}"),
        },
    }
}

/// What the sink's EDID says about HDR.
fn edid(property: Option<&Property>) -> String {
    match property.map(|p| (p.value, p.blob.as_deref())) {
        None => "edid absent".to_owned(),
        Some((0, _)) => "edid none (the sink gave no EDID)".to_owned(),
        Some((_, None)) => "edid not read (a recorded dump has no EDID bytes)".to_owned(),
        Some((_, Some(bytes))) => match hdr_sink(bytes) {
            Some(sink) => format!(
                "edid hdr static metadata {sink} takes_pq={}",
                sink.takes_pq()
            ),
            None => "edid no HDR static metadata block".to_owned(),
        },
    }
}

fn timing(timing: Option<&Timing>) -> String {
    match timing {
        None => "not made".to_owned(),
        Some(Timing {
            ioctl,
            result: Err(e),
            ..
        }) => format!("refused {e} ioctl_ms={}", ioctl.as_millis()),
        Some(Timing {
            ioctl,
            result: Ok(()),
            flip: Some(flip),
        }) => {
            format!(
                "ok ioctl_ms={} flip_ms={}",
                ioctl.as_millis(),
                flip.as_millis()
            )
        }
        Some(Timing {
            ioctl,
            result: Ok(()),
            flip: None,
        }) => {
            format!(
                "ok ioctl_ms={} flip_ms=none (stopped before the flip)",
                ioctl.as_millis()
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::atomic::Errno;
    use crate::facts::KmsFacts;
    use crate::hdr_metadata::StaticMetadata;
    use crate::kms::CommitError;
    use crate::plan::{Variant, probe_plan};
    use crate::restore::Restored;
    use crate::sequence::{Switch, TestResult, Timing};
    use crate::target::choose_target;
    use crate::testing::{SharedBuf, recorded_card1};

    fn logged(f: impl FnOnce(&Log)) -> String {
        let buf = SharedBuf::default();
        f(&Log::new(vec![Box::new(buf.clone())]));
        buf.text()
    }

    fn plan(facts: &KmsFacts) -> ProbePlan {
        probe_plan(facts, choose_target(facts, Some("DP-2")).unwrap()).unwrap()
    }

    #[test]
    fn the_start_names_the_target_and_the_initial_values() {
        let facts = recorded_card1();
        let plan = plan(&facts);
        let dp2 = facts.connectors.iter().find(|c| c.id == 521).unwrap();
        let text = logged(|log| start(log, dp2, facts.crtc(151), Some(&plan)));
        for line in [
            "target connector=DP-2 id=521 crtc=151 crtc_was_current=true plane=35 mode=3840x2160@60.000",
            "initial connector Colorspace=\"Default (0)\" HDR_OUTPUT_METADATA=none max_bpc=8 max_bpc_range=6..=12 Broadcast_RGB=\"Automatic (0)\"",
            "initial crtc GAMMA_LUT=none DEGAMMA_LUT=none CTM=none VRR_ENABLED=1",
            "edid not read (a recorded dump has no EDID bytes)",
        ] {
            assert!(
                text.lines().any(|l| l == line),
                "missing {line:?} in\n{text}"
            );
        }
    }

    #[test]
    fn the_start_decodes_a_current_metadata_blob_and_the_edid() {
        let mut facts = recorded_card1();
        let dp2 = facts.connectors.iter_mut().find(|c| c.id == 521).unwrap();
        let metadata = dp2.properties.get_mut("HDR_OUTPUT_METADATA").unwrap();
        metadata.value = 600;
        metadata.blob = Some(StaticMetadata::probe().to_blob().to_vec());
        dp2.properties.get_mut("EDID").unwrap().blob = Some(vec![0; 128]);
        let text = logged(|log| start(log, dp2, None, None));
        assert!(
            text.contains("HDR_OUTPUT_METADATA=\"blob 600: eotf=ST2084"),
            "{text}"
        );
        assert!(text.contains("edid no HDR static metadata block"), "{text}");
        assert!(!text.contains("target "), "{text}");
    }

    #[test]
    fn a_request_prints_each_write_with_ids_and_meanings() {
        let facts = recorded_card1();
        let plan = plan(&facts);
        let text =
            logged(|log| request(log, "baseline", &plan.baseline, CommitFlags::ALLOW_MODESET));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "request baseline flags=ALLOW_MODESET writes=17");
        assert!(
            lines.contains(&"  crtc 151 MODE_ID (24) = <mode blob> # 3840x2160@60.000"),
            "{text}"
        );
        assert!(
            lines.contains(&"  connector 521 Colorspace (528) = 0 # Default"),
            "{text}"
        );
        assert!(
            lines.contains(&"  plane 35 SRC_W (12) = 251658240 # 3840.0"),
            "{text}"
        );
        assert!(
            lines.contains(&"  plane 35 FB_ID (18) = <fb of image 1>"),
            "{text}"
        );
    }

    #[test]
    fn the_planned_requests_cover_the_run_in_order() {
        let facts = recorded_card1();
        let plan = plan(&facts);
        let text = logged(|log| planned(log, &plan, true));
        let heads: Vec<&str> = text.lines().filter(|l| l.starts_with("request ")).collect();
        assert_eq!(heads.len(), 1 + 10 + 4 + 1, "{text}");
        assert!(heads[0].starts_with("request baseline flags=ALLOW_MODESET"));
        assert!(heads[1].starts_with("request test (a) max bpc 10 flags=TEST_ONLY writes=1"));
        assert!(heads[10].starts_with(
            "request test (e) max bpc 10 + BT2020_RGB + metadata flags=TEST_ONLY|ALLOW_MODESET"
        ));
        assert!(
            heads[11].starts_with(
                "request switch to HDR flags=<least (e) needed>|NONBLOCK|PAGE_FLIP_EVENT"
            ),
            "{text}"
        );
        assert!(heads[15].starts_with("request restore flags=ALLOW_MODESET"));
        assert!(
            text.contains("hdr metadata blob (32 bytes): eotf=ST2084"),
            "{text}"
        );
        let without = logged(|log| planned(log, &plan, false));
        assert_eq!(
            without
                .lines()
                .filter(|l| l.starts_with("request "))
                .count(),
            12
        );
    }

    #[test]
    fn a_restore_refused_for_want_of_master_says_what_to_do() {
        let report = Report {
            stopped: Some(crate::sequence::Stopped::SessionPaused),
            restored: Some(Restored::SessionLost),
            ..Report::default()
        };
        let text = logged(|log| summary(log, &report));
        assert!(
            text.lines().any(|l| l
                == "restore REFUSED: not the DRM master (the seat paused the session): \
                    run scripts/tty-run.sh hdr-restore (hdr-probe --restore-sdr)"),
            "{text}"
        );
    }

    #[test]
    fn the_summary_tabulates_the_tests_and_reports_the_switch_and_restore() {
        let mut report = Report {
            baseline: Some(Ok(Duration::from_millis(1234))),
            ..Report::default()
        };
        for flags in [
            CommitFlags::TEST_ONLY,
            CommitFlags::TEST_ONLY | CommitFlags::ALLOW_MODESET,
        ] {
            for variant in Variant::ALL {
                let refuse =
                    variant != Variant::MaxBpc10 && !flags.contains(CommitFlags::ALLOW_MODESET);
                let result = if refuse {
                    Err(CommitError::Rejected(Errno::EINVAL))
                } else {
                    Ok(())
                };
                report.tests.push(TestResult {
                    variant,
                    flags,
                    result,
                });
            }
        }
        let timing = Timing {
            ioctl: Duration::from_millis(2),
            result: Ok(()),
            flip: Some(Duration::from_millis(1500)),
        };
        report.switch = Some(Switch::Made {
            flags: CommitFlags::ALLOW_MODESET
                | CommitFlags::NONBLOCK
                | CommitFlags::PAGE_FLIP_EVENT,
            to_hdr: Some(timing),
            to_sdr: None,
        });
        report.restored = Some(Restored::Verified { attempts: 1 });
        let text = logged(|log| summary(log, &report));
        for line in [
            "baseline ok ioctl_ms=1234",
            "variant                                  no ALLOW_MODESET   ALLOW_MODESET",
            "(a) max bpc 10                           ok                 ok",
            "(e) max bpc 10 + BT2020_RGB + metadata   EINVAL (22)        ok",
            "switch flags=NONBLOCK|ALLOW_MODESET|PAGE_FLIP_EVENT",
            "switch to_hdr ok ioctl_ms=2 flip_ms=1500",
            "switch to_sdr not made",
            "restore verified attempts=1",
            "hint if the colors stay wrong: scripts/tty-run.sh hdr-restore (hdr-probe --restore-sdr)",
            "result complete",
        ] {
            assert!(
                text.lines().any(|l| l == line),
                "missing {line:?} in\n{text}"
            );
        }
    }
}
