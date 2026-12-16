// SPDX-License-Identifier: GPL-3.0-or-later
//! A real layer-shell client in the nested kokewm (row D1): swaybg, started with `--run` in
//! the session's sandbox, puts a wallpaper of one colour on kokeWM's output (a surface of
//! the background layer anchored to every edge); kokewm draws it over its whole output, and
//! the census at the exit finds no layer surface left once swaybg is ended.
//!
//! The wait for the wallpaper on the gles2 host's screen passes a miss only as a host
//! composite anomaly (`recomposite`'s diagnosis, as `nested_pattern`'s and
//! `nested_screenshot`'s; its gate failures had that shape: the last commit to the host with
//! its write fence pending, and none after it).

use std::path::Path;
use std::time::Duration;

use crate::anomaly_log::AnomalyLog;
use crate::artifacts::Artifacts;
use crate::capture_log::CaptureLog;
use crate::image::{Rect, RgbImage};
use crate::nested_session::{Host, NestedSession};
use crate::recomposite;
use crate::sway::HostRenderer;

/// The wallpaper's colour, as swaybg takes it and as grim captures it.
const COLOUR: &str = "#ff00ff";
const MAGENTA: [u8; 3] = [255, 0, 255];
/// How long the wallpaper may take to show.
const SHOW_TIMEOUT: Duration = Duration::from_secs(20);

#[test]
fn nested_layer_swaybg_covers_the_output() {
    assert_installed("swaybg");
    let artifacts = Artifacts::new("nested_layer_swaybg_covers_the_output");
    let command = format!(
        "exec swaybg -c '{COLOUR}' >>'{}' 2>&1",
        artifacts.path("swaybg.log").display()
    );
    let mut s = NestedSession::start(
        artifacts,
        Host::full_hd(HostRenderer::Gles2, 1.0),
        &["--run", &command],
    );

    let whole = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };
    let covers = |screen: &RgbImage| screen.count_not(MAGENTA, whole) == 0;
    let mut captures = CaptureLog::new(&s.artifacts, "captures.log");
    if let Err(missed) = recomposite::wait_counting(&s, SHOW_TIMEOUT, &mut captures, "show", covers)
    {
        s.artifacts.write("last.ppm", missed.last.to_ppm());
        let failure = "the wallpaper does not cover the output";
        let see = s.artifacts.dir().display();
        let diagnosed = recomposite::diagnose(&s, &missed, &mut captures, covers)
            .unwrap_or_else(|e| panic!("{failure}; the recomposite failed: {e}; see {see}"));
        recomposite::tolerate(&s, failure, diagnosed, &AnomalyLog::shared())
            .unwrap_or_else(|report| panic!("{report}; see {see}"));
    }

    s.close_from_host();
}

fn assert_installed(program: &str) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    assert!(
        std::env::split_paths(&path).any(|dir| is_executable(&dir.join(program))),
        "install {program}"
    );
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
