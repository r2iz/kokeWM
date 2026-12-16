// SPDX-License-Identifier: GPL-3.0-or-later
//! The pipeline helper's entry (m7-plan 4.7, G4): `kokewm --make-pipeline` is dispatched
//! before anything else starts. Without kokeWM's answer memfd on fd 3 a helper writes no
//! answer (into whatever fd 3 is): it ends at once with status 2, opening no device for a
//! malformed request. Its run on the GPU is kokewm-core's
//! `app::shaders::pipeline_helper::gpu_tests`.

use std::io::Write as _;
use std::process::{Command, Stdio};

const KOKEWM: &str = env!("CARGO_BIN_EXE_kokewm");

#[test]
fn a_helper_without_its_answer_file_ends_with_status_2() {
    let mut helper = Command::new(KOKEWM)
        .arg("--make-pipeline")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("kokewm starts");
    helper
        .stdin
        .take()
        .expect("its stdin")
        .write_all(b"not a request")
        .expect("the request is written");
    let out = helper.wait_with_output().expect("it ends");
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty(), "the helper writes nothing on stdout");
}
