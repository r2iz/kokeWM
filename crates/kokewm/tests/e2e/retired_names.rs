// SPDX-License-Identifier: GPL-3.0-or-later
//! The name retired before publication (ADR-031, the section 「名前の付け替え」): kokeWM's old name
//! of the rich paint stays where no reader or policy author meets it (the internal Rust and C#
//! identifiers, modules, files and code comments), but not in what they see:
//! - the MIT sample, the contract and its generated wire code (`policy/samples/`, `proto/`,
//!   `policy/Koke.Policy.Wire/Generated/`, `crates/koke-policy/src/wire/`): in no path and no
//!   line, in any case, but in the generated C#'s descriptor literals and the fixtures' long
//!   base64 values in JSON (encoded bytes, which may hold any four letters by chance);
//! - the current docs (`README.md` and `docs/**.md` but `docs/design/` and `docs/research/`, the
//!   records of their day): no old word of the paint, its primitives or the sample, but in code
//!   spans (the kept identifiers), in the kept descriptive phrases (Microsoft's look, the
//!   author's theme) and in ADR-031's consultation and renaming sections;
//! - the sample's and the fixture's old names: nowhere but in those records and sections.
//!
//! The files are git's, tracked or not ignored (as `scripts/check-spdx.sh` lists them: the
//! gate runs before `git add`), from the workspace root. The old name is assembled at run time
//! ([`old`]), so that this file holds it nowhere whole.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The trees a reader or a policy author sees whole: no path or line holds the old name.
const VISIBLE: [&str; 4] = [
    "policy/samples/",
    "proto/",
    "policy/Koke.Policy.Wire/Generated/",
    "crates/koke-policy/src/wire/",
];
/// The records of their day, which keep the names they were written with.
const HISTORY: [&str; 2] = ["docs/design/", "docs/research/"];
/// The ADR of the rich paint, whose consultation record and renaming section keep the old name.
const ADR_31: &str = "docs/adr/0031-ui-tree-and-text.md";
const KEPT_SECTIONS: [&str; 2] = ["## ユーザーとの相談(2026-10-23)", "## 名前の付け替え("];

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The retired name, from its two halves.
fn old() -> String {
    ["Ae", "ro"].concat()
}

/// A file of the tree: its path from the workspace root and its bytes.
struct File {
    path: String,
    bytes: Vec<u8>,
}

impl File {
    fn text(path: &str, text: &str) -> Self {
        Self {
            path: path.to_owned(),
            bytes: text.as_bytes().to_vec(),
        }
    }
}

/// The old words of the current docs, in lower case: the paint, its nodes, its primitives
/// and the sample.
fn doc_words() -> [String; 7] {
    let o = old().to_lowercase();
    [
        format!("{o} paint"),
        format!("{o} nodes"),
        format!("{o} の塗り"),
        format!("{o} primitive"),
        format!("{o} の primitive"),
        format!("{o} sample"),
        format!("{o} の見本"),
    ]
}

/// The kept descriptive phrases of the current docs, in lower case: Microsoft's look and the
/// author's theme.
fn kept_phrases() -> [String; 2] {
    let o = old().to_lowercase();
    [format!("windows 7 {o}"), format!("{o} のテーマ")]
}

/// The sample's and the fixture's old names.
fn old_names() -> [String; 5] {
    let o = old();
    let l = o.to_lowercase();
    [
        format!("ui-decoration-{l}"),
        format!("UiDecoration{o}"),
        format!("Ui{o}Sample"),
        format!("nested_policy_ui_{l}_sample"),
        format!("ui-{l}"),
    ]
}

/// Whether `text` holds `name` as a name: the fixture's (`ui-` and the old name) not inside a
/// longer name of letters, digits, `_` and `-`; the others anywhere.
fn holds_name(text: &str, name: &str) -> bool {
    if !name.starts_with("ui-") || name.starts_with("ui-decoration-") {
        return text.contains(name);
    }
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    text.match_indices(name).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(part)
            && !text[at + name.len()..].chars().next().is_some_and(part)
    })
}

fn is_base64(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
}

/// `line` with what the visible trees may hold by chance left out: a line of the generated
/// C#'s descriptor data (one base64 string literal) whole, and a fixture's JSON string values
/// of 40 or more base64 characters.
fn encoded_left_out(path: &str, line: &str) -> String {
    if path.starts_with("policy/Koke.Policy.Wire/Generated/") && path.ends_with(".g.cs") {
        let item = line.trim();
        let item = item
            .strip_suffix("));")
            .or_else(|| item.strip_suffix(','))
            .unwrap_or(item);
        if let Some(inner) = item.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
            && is_base64(inner)
        {
            return String::new();
        }
    }
    if path.starts_with("proto/") && path.contains("/testdata/") && path.ends_with(".json") {
        let parts: Vec<&str> = line.split('"').collect();
        return parts
            .iter()
            .enumerate()
            .map(|(i, part)| {
                if i % 2 == 1 && i + 1 < parts.len() && part.len() >= 40 && is_base64(part) {
                    ""
                } else {
                    part
                }
            })
            .collect::<Vec<_>>()
            .join("\"");
    }
    line.to_owned()
}

/// `line` in lower case with its code spans and the kept phrases left out.
fn prose_of(line: &str) -> String {
    let mut prose: String = line
        .split('`')
        .enumerate()
        .map(|(i, part)| if i % 2 == 1 { " " } else { part })
        .collect::<Vec<_>>()
        .join("`")
        .to_lowercase();
    for phrase in kept_phrases() {
        prose = prose.replace(&phrase, " ");
    }
    prose
}

/// Each place of `files` that holds the retired name where it may not be: `path` for a path,
/// `path:line` for a line, sorted.
fn findings(files: &[File]) -> Vec<String> {
    let lower = old().to_lowercase();
    let (words, names) = (doc_words(), old_names());
    let mut found = BTreeSet::new();
    for file in files {
        let path = file.path.as_str();
        let history = HISTORY.iter().any(|h| path.starts_with(h));
        let visible = VISIBLE.iter().any(|v| path.starts_with(v));
        let doc =
            path == "README.md" || (path.starts_with("docs/") && path.ends_with(".md") && !history);
        if (visible && path.to_lowercase().contains(&lower))
            || (!history && names.iter().any(|n| holds_name(path, n)))
        {
            found.insert((path.to_owned(), 0));
        }
        let mut kept_section = false;
        for (n, line) in String::from_utf8_lossy(&file.bytes).split('\n').enumerate() {
            if path == ADR_31 && line.starts_with("## ") {
                kept_section = KEPT_SECTIONS.iter().any(|s| line.starts_with(s));
            }
            let hit = (visible && encoded_left_out(path, line).to_lowercase().contains(&lower))
                || (doc && !kept_section && words.iter().any(|w| prose_of(line).contains(w)))
                || (!history && !kept_section && names.iter().any(|w| holds_name(line, w)));
            if hit {
                found.insert((path.to_owned(), n + 1));
            }
        }
    }
    found
        .into_iter()
        .map(|(path, n)| if n == 0 { path } else { format!("{path}:{n}") })
        .collect()
}

/// The workspace's files as `scripts/check-spdx.sh` lists them (tracked, or untracked and not
/// ignored), regular files only, the records of [`HISTORY`] left unread (nothing there is
/// refused).
fn workspace_files() -> Vec<File> {
    let root = workspace();
    let out = Command::new("git")
        .args([
            "--no-optional-locks",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(&root)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git ls-files: {out:?}");
    let paths: BTreeSet<String> = String::from_utf8(out.stdout)
        .expect("UTF-8 paths")
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    for listed in [
        "README.md",
        "proto/kokewm/policy/v1/policy.proto",
        "policy/Koke.Policy.Wire/Generated/Policy.g.cs",
        "crates/koke-policy/src/wire/kokewm.policy.v1.rs",
        "docs/architecture.md",
    ] {
        assert!(paths.contains(listed), "git lists {listed}");
    }
    assert!(
        paths.iter().any(|p| p.starts_with("policy/samples/")),
        "git lists the samples"
    );
    paths
        .into_iter()
        .filter(|p| !HISTORY.iter().any(|h| p.starts_with(h)))
        .filter(|p| fs::symlink_metadata(root.join(p)).is_ok_and(|m| m.file_type().is_file()))
        .map(|path| File {
            bytes: fs::read(root.join(&path)).unwrap_or_else(|e| panic!("{path}: {e}")),
            path,
        })
        .collect()
}

#[test]
fn the_workspace_holds_no_retired_name() {
    let found = findings(&workspace_files());
    assert!(
        found.is_empty(),
        "the retired name is in {} places (ADR-031's renaming section names the new ones):\n{}",
        found.len(),
        found.join("\n")
    );
}

#[test]
fn the_visible_trees_refuse_the_name_in_paths_and_lines() {
    let (o, l) = (old(), old().to_lowercase());
    let files = [
        File::text(
            &format!("policy/samples/ui-decoration-{l}/X.cs"),
            &format!("namespace N;\npublic sealed class {o} {{}}\n"),
        ),
        File::text(
            "proto/kokewm/policy/v1/policy.proto",
            &format!("message M {{}}\n// {o} paint.\n"),
        ),
        File::text(
            "crates/koke-policy/src/wire/kokewm.policy.v1.rs",
            &format!("/// {} paint.\npub struct M;\n", o.to_uppercase()),
        ),
        File {
            path: "proto/kokewm/policy/v1/testdata/tier3/x.frames".to_owned(),
            bytes: [&[0u8, 0xff][..], l.as_bytes(), b"\n\x01"].concat(),
        },
        // The internal names stay.
        File::text(
            "crates/kokewm-core/src/elements/ui.rs",
            &format!("    {o}(Box<{o}Element>),\nmod {l};\n"),
        ),
        File::text(
            &format!("crates/kokewm-core/src/elements/ui/{l}.rs"),
            &format!("//! The {o} paint.\n"),
        ),
    ];
    assert_eq!(
        findings(&files),
        [
            "crates/koke-policy/src/wire/kokewm.policy.v1.rs:1",
            &format!("policy/samples/ui-decoration-{l}/X.cs"),
            &format!("policy/samples/ui-decoration-{l}/X.cs:2"),
            "proto/kokewm/policy/v1/policy.proto:2",
            "proto/kokewm/policy/v1/testdata/tier3/x.frames:1",
        ]
    );
}

#[test]
fn a_descriptor_literal_and_a_long_base64_value_are_not_looked_into_but_a_name_is() {
    let (o, l) = (old(), old().to_lowercase());
    let encoded = format!("QUJD{l}REVGR0hJSktMTU5PUFFSU1RVVldYWVowMTIz+/==");
    let files = [
        File::text(
            "policy/Koke.Policy.Wire/Generated/Policy.g.cs",
            &format!(
                "          string.Concat(\n            \"{encoded}\",\n            \"{encoded}\"));\n\
                 public sealed class {o}Descriptor7Holder0123456789012345678901234 {{}}\n"
            ),
        ),
        File::text(
            "proto/kokewm/policy/v1/testdata/tier4/x.json",
            &format!("{{\n \"rgba\": \"{encoded}\",\n \"about\": \"the {l} of it\"\n}}\n"),
        ),
    ];
    assert_eq!(
        findings(&files),
        [
            "policy/Koke.Policy.Wire/Generated/Policy.g.cs:4",
            "proto/kokewm/policy/v1/testdata/tier4/x.json:3",
        ]
    );
}

#[test]
fn the_current_docs_refuse_the_old_words_but_code_spans_kept_phrases_and_records() {
    let o = old();
    let files = [
        File::text(
            "docs/architecture.md",
            &format!(
                "- The {o} paint.\n- `UiElement::{o}` と `elements::ui::{o}` の {o} nodes\n\
                 - `elements::ui::{}` の要素\n- Windows 7 {o} の見た目\n",
                o.to_lowercase()
            ),
        ),
        File::text("README.md", &format!("{o} の見本と {o} の primitive\n")),
        File::text(
            ADR_31,
            &format!(
                "# 31\n{o} の塗り\n## ユーザーとの相談(2026-10-23)\n{o} の塗り\n\
                 ## 名前の付け替え(2026-12-16)\n{o} の塗り → リッチな塗り\n## 結果\n{o} の塗り\n"
            ),
        ),
        File::text(
            "docs/daily-use.md",
            &format!("ガラスのテーマ({o} のテーマなど)\n"),
        ),
        File::text("docs/design/m6-plan.md", &format!("{o} の塗り\n")),
        File::text("docs/research/notes.md", &format!("{o} paint\n")),
        File::text("crates/koke-ui/src/style.rs", &format!("/// {o} paint.\n")),
    ];
    assert_eq!(
        findings(&files),
        [
            "README.md:1",
            &format!("{ADR_31}:2"),
            &format!("{ADR_31}:8"),
            "docs/architecture.md:1",
            "docs/architecture.md:2",
        ]
    );
}

#[test]
fn the_old_sample_and_fixture_names_are_refused_but_in_the_records() {
    let (o, l) = (old(), old().to_lowercase());
    let files = [
        File::text(
            "crates/kokewm/tests/e2e/nested_policy.rs",
            &format!(
                "fn nested_policy_ui_{l}_sample() {{}}\n// ok\n\"ui-decoration-{l}/UiDecoration{o}.cs\"\n"
            ),
        ),
        File::text(
            "scripts/tty-run.sh",
            &format!(
                "  {l}) sample=ui-decoration-{l} ;;\n  glass) sample=ui-decoration-glass ;;\n"
            ),
        ),
        File::text(
            "crates/koke-policy/tests/tier3_fixtures.rs",
            &format!("    \"ui-{l}\",\n    \"ui-{l}-more\",\n    \"x-ui-{l}\",\n"),
        ),
        File::text(
            &format!("policy/Koke.Policy.Tests/Ui{o}SampleTests.cs"),
            "class T {}\n",
        ),
        File::text(
            "docs/design/m6-stage3-freeze.md",
            &format!("| 18 | `ui-{l}` |\n"),
        ),
        File::text(
            ADR_31,
            &format!(
                "## 名前の付け替え(2026-12-16)\n`ui-decoration-{l}` → `ui-decoration-glass`\n"
            ),
        ),
    ];
    assert_eq!(
        findings(&files),
        [
            "crates/koke-policy/tests/tier3_fixtures.rs:1",
            "crates/kokewm/tests/e2e/nested_policy.rs:1",
            "crates/kokewm/tests/e2e/nested_policy.rs:3",
            &format!("policy/Koke.Policy.Tests/Ui{o}SampleTests.cs"),
            "scripts/tty-run.sh:1",
        ]
    );
}
