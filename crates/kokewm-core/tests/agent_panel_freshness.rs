// SPDX-License-Identifier: GPL-3.0-or-later
//! The build's check that the embedded agent panel is what its C# sources make
//! (`panel/freshness.rs`, which `build.rs` runs).

#[path = "../panel/freshness.rs"]
mod freshness;

use std::fs;
use std::path::Path;

use freshness::{GENERATED, Stale, check, source_digest, watched};

const BODY: &str = "const A: u8 = 1;\n";
const NOTICE: &str = "\
// SPDX-License-Identifier: GPL-3.0-or-later
// Generated from crates/kokewm-core/panel/Koke.AgentPanel by scripts/agent-panel.sh regen.
// Do not edit.
";
/// `DigestTests.cs` holds the generator to the same values.
const SOURCE_SHA256: &str = "1b658469dd86f61700b298074ed113052ec8cb4ae3b64364357371bc2fc45a4e";
const BODY_SHA256: &str = "6e6a7d8ceee55ba406e8fe30173a45702cf3d593e61172ab21f4226a2a8a2b4c";

fn put(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("crates/kokewm-core/panel/Directory.Build.props", "p"),
        ("crates/kokewm-core/panel/Koke.AgentPanel/A.cs", "a\n"),
        (
            "crates/kokewm-core/panel/Koke.AgentPanel.Generator/G.cs",
            "g",
        ),
        ("policy/Koke.Policy.Sdk/Animation.cs", "m"),
        ("policy/Koke.Policy.Sdk/Ui/U.cs", "é"),
    ] {
        put(dir.path(), path, text);
    }
    put(dir.path(), GENERATED, &generated(BODY));
    dir
}

fn generated(body: &str) -> String {
    format!("{NOTICE}// source-sha256: {SOURCE_SHA256}\n// body-sha256: {BODY_SHA256}\n{body}")
}

#[test]
fn a_file_made_from_the_sources_passes() {
    let root = tree();
    assert_eq!(source_digest(root.path()).unwrap(), SOURCE_SHA256);
    check(root.path()).unwrap();
}

#[test]
fn a_source_that_changed_appeared_or_went_is_stale() {
    let panel = "crates/kokewm-core/panel/Koke.AgentPanel";
    for (path, text) in [
        (format!("{panel}/A.cs"), "b"),
        (format!("{panel}/Consent/New.cs"), ""),
        ("policy/Koke.Policy.Sdk/Ui/U.cs".to_owned(), "e"),
    ] {
        let root = tree();
        put(root.path(), &path, text);
        assert!(matches!(check(root.path()), Err(Stale::Source)), "{path}");
    }
    let root = tree();
    fs::remove_file(root.path().join(panel).join("A.cs")).unwrap();
    assert!(matches!(check(root.path()), Err(Stale::Source)));
}

#[test]
fn a_file_edited_by_hand_is_refused() {
    let root = tree();
    put(root.path(), GENERATED, &generated("const A: u8 = 2;\n"));
    assert!(matches!(check(root.path()), Err(Stale::Body)));
}

#[test]
fn a_head_the_generator_did_not_write_is_refused() {
    let file = generated(BODY);
    let digests = file.strip_prefix(NOTICE).unwrap();
    for edited in [
        format!("const X: u8 = 0;\n{file}"),
        format!("{NOTICE}const X: u8 = 0;\n{digests}"),
        digests.to_owned(),
    ] {
        let root = tree();
        put(root.path(), GENERATED, &edited);
        assert!(matches!(check(root.path()), Err(Stale::Header)), "{edited}");
    }
    for line in ["// source-sha256: ", "// body-sha256: "] {
        let root = tree();
        let edited = file.replace(line, &format!("const X: u8 = 0;\n{line}"));
        put(root.path(), GENERATED, &edited);
        assert!(check(root.path()).is_err(), "{edited}");
    }
}

#[test]
fn a_file_without_its_digests_or_missing_is_refused() {
    let root = tree();
    put(root.path(), GENERATED, BODY);
    assert!(matches!(check(root.path()), Err(Stale::Header)));
    fs::remove_file(root.path().join(GENERATED)).unwrap();
    assert!(matches!(check(root.path()), Err(Stale::Io(..))));
}

#[test]
fn what_is_no_input_changes_nothing() {
    let root = tree();
    for path in [
        "crates/kokewm-core/panel/Koke.AgentPanel.Tests/T.cs",
        "crates/kokewm-core/panel/Koke.AgentPanel/obj/Debug/Made.cs",
        "crates/kokewm-core/panel/Koke.AgentPanel/A.cs.swp",
        "policy/Koke.Policy.Sdk/World.cs",
    ] {
        put(root.path(), path, "x");
    }
    check(root.path()).unwrap();
}

#[test]
fn the_build_watches_what_there_is_and_the_committed_file_is_fresh() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for path in watched() {
        assert!(root.join(path).exists(), "{path}");
    }
    check(&root).unwrap();
}
