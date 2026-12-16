// SPDX-License-Identifier: GPL-3.0-or-later
//! The committed prost code of the wire is what prost-build generates from the `.proto` now
//! (m2-plan 3.39). `KOKE_REGEN=1` writes it instead:
//! `KOKE_REGEN=1 cargo test -p koke-policy --test generated`.

use std::path::Path;

const COMMITTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/wire/kokewm.policy.v1.rs");
const PROTO_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../proto");

#[test]
fn the_committed_wire_code_is_what_prost_build_generates_from_the_proto() {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .expect("a temporary directory under target/");
    prost_build::Config::new()
        .out_dir(dir.path())
        .file_descriptor_set_path(dir.path().join("policy.fds"))
        .compile_protos(
            &[Path::new(PROTO_ROOT).join("kokewm/policy/v1/policy.proto")],
            &[PROTO_ROOT],
        )
        .expect("protoc and prost-build generate the wire code");
    let generated = std::fs::read(dir.path().join("kokewm.policy.v1.rs"))
        .expect("prost-build writes one file per package");

    if std::env::var_os("KOKE_REGEN").is_some_and(|v| v == "1") {
        std::fs::write(COMMITTED, &generated).expect("the committed wire code is written");
        return;
    }
    let committed = std::fs::read(COMMITTED).expect("the committed wire code is readable");
    assert!(
        committed == generated,
        "{COMMITTED} is not what prost-build generates from the .proto; \
         regenerate it with KOKE_REGEN=1 cargo test -p koke-policy --test generated"
    );
}
