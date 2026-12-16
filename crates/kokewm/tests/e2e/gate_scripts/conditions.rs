// SPDX-License-Identifier: GPL-3.0-or-later
//! The names of M6's conditions' tests exist (m6-plan 付録 C; `m6-conditions.md` 3 章,
//! J-3384): each line of `scripts/m6-conditions.txt` is `condition<TAB>layer<TAB>crate<TAB>name`,
//! and its name is a test of that crate, read from the sources as the tiers' are (no cargo
//! call). A name ending in `*` is a prefix: one test or more starts with it.
//!
//! - L0, L2, L3: `module::path::test` names the test `test` of the crate's `src/` module
//!   `module::path` (the longest prefix of it that is a file; the rest its inline modules),
//!   `tests/file.rs::test` one of an integration test file (at any depth). The test of a
//!   module path is an item of that module itself, not of a module inside it (J-5113). Each
//!   file module of the path is declared in its parent (`mod name;` from `lib.rs` down), under
//!   no `cfg` of a feature the gates do not turn on ([`GATED_FEATURES`]): a test in a file the
//!   build never reaches is not there (T3-5).
//! - e2e: `module::test`, as `scripts/e2e-tiers.sh` names them (`crates/kokewm/tests/e2e/`),
//!   an item of the module's file itself.
//! - xunit: a method of `policy/Koke.Policy.Tests/` (`public … Name(`), crate
//!   `Koke.Policy.Tests`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::workspace;

/// The list of the conditions' tests.
const CONDITIONS: &str = "scripts/m6-conditions.txt";
/// The plan whose 付録 C rows name the conditions' tests.
const PLAN: &str = "docs/design/m6-plan.md";
/// The layers a line may name.
const LAYERS: [&str; 5] = ["L0", "L2", "L3", "e2e", "xunit"];
/// The features the gates' test runs turn on (`scripts/check.sh`'s workspace, with testkit
/// through the e2e crate; `scripts/test-features.sh`'s for `scripts/check-gpu.sh`).
const GATED_FEATURES: [&str; 6] = [
    "testkit",
    "gpu-tests",
    "testing",
    "wsi-client",
    "shell-client",
    "e2e",
];

/// One line of the list.
struct Line<'a> {
    condition: &'a str,
    layer: &'a str,
    krate: &'a str,
    name: &'a str,
}

fn lines(text: &str) -> Vec<Line<'_>> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let fields: Vec<&str> = l.split('\t').collect();
            let [condition, layer, krate, name] = fields[..] else {
                panic!("{CONDITIONS}: not condition<TAB>layer<TAB>crate<TAB>name: {l:?}");
            };
            Line {
                condition,
                layer,
                krate,
                name,
            }
        })
        .collect()
}

/// Whether `text` has a test function named `name` (a prefix when it ends in `*`): a `fn`
/// whose attribute lines above it hold `#[test]`.
fn has_test(text: &str, name: &str) -> bool {
    test_at(text, name, None)
}

/// [`has_test`], the `fn` at `indent` alone if one is given: an item of the module whose
/// items are at that indentation, not of a module inside it.
fn test_at(text: &str, name: &str, indent: Option<usize>) -> bool {
    let (stem, prefix) = match name.strip_suffix('*') {
        Some(stem) => (stem, true),
        None => (name, false),
    };
    let needle = format!("fn {stem}");
    text.match_indices(&needle).any(|(at, _)| {
        let rest = &text[at + needle.len()..];
        let ends = if prefix {
            rest.starts_with(|c: char| c == '_' || c == '(' || c.is_alphanumeric())
        } else {
            rest.starts_with('(')
        };
        let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
        ends && indent.is_none_or(|n| at - line == n) && is_test_fn_at(text, at)
    })
}

/// The body of the inline modules `inline` of `text` (a file's source), each inside the one
/// before, with the indentation of its items (`text` itself at 0 if there are none): as
/// rustfmt lays a module out, its `mod name {` line and its closing `}` at one indentation.
/// `Err` names the first module that is not there.
fn module_body<'t, 'm>(text: &'t str, inline: &[&'m str]) -> Result<(&'t str, usize), &'m str> {
    let mut body = text;
    let mut indent = 0;
    for m in inline {
        let pad = " ".repeat(indent);
        let opens = |line: &str| {
            line.strip_prefix(pad.as_str()).is_some_and(|item| {
                item.strip_prefix("pub(crate) ")
                    .or_else(|| item.strip_prefix("pub "))
                    .unwrap_or(item)
                    == format!("mod {m} {{")
            })
        };
        let start = body
            .split_inclusive('\n')
            .scan(0, |at, line| {
                let here = *at;
                *at += line.len();
                Some((here + line.len(), line.trim_end_matches('\n')))
            })
            .find(|(_, line)| opens(line))
            .map(|(after, _)| after)
            .ok_or(*m)?;
        let rest = &body[start..];
        let close = format!("{pad}}}");
        let end = rest
            .split_inclusive('\n')
            .scan(0, |at, line| {
                let here = *at;
                *at += line.len();
                Some((here, line.trim_end_matches('\n')))
            })
            .find(|(_, line)| *line == close)
            .map_or(rest.len(), |(at, _)| at);
        body = &rest[..end];
        indent += 4;
    }
    Ok((body, indent))
}

/// Whether the `fn` at `at` of `text` begins a line's item and has `#[test]` above it.
fn is_test_fn_at(text: &str, at: usize) -> bool {
    let before = &text[..at];
    let starts_a_line = before.ends_with('\n') || before.ends_with("    ");
    starts_a_line && is_test_above(before)
}

/// The names of the tests of `text`, a Rust source (as [`has_test`] finds them).
fn rust_tests(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices("fn ").filter_map(move |(at, needle)| {
        let rest = &text[at + needle.len()..];
        let end = rest.find(|c: char| !(c == '_' || c.is_ascii_alphanumeric()))?;
        (end > 0 && rest[end..].starts_with('(') && is_test_fn_at(text, at)).then(|| &rest[..end])
    })
}

/// The names of the C# tests of `sources`: public methods with `[Fact]` or `[Theory]` among
/// the attribute lines above them.
fn xunit_tests(sources: &str) -> Vec<&str> {
    let lines: Vec<&str> = sources.lines().map(str::trim).collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(head) = line.strip_prefix("public ").and_then(|l| l.split_once('(')) else {
            continue;
        };
        let attributes = lines[..i]
            .iter()
            .rev()
            .take_while(|l| l.starts_with('[') || l.starts_with("//"));
        if attributes
            .into_iter()
            .any(|l| l.starts_with("[Fact") || l.starts_with("[Theory"))
            && let Some(name) = head.0.split_whitespace().last()
        {
            out.push(name);
        }
    }
    out
}

/// The tests of the workspace: its crates' Rust tests and the C# tests, by name.
fn workspace_tests() -> BTreeSet<String> {
    fn walk(dir: &Path, out: &mut BTreeSet<String>) {
        for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "target") {
                    walk(&path, out);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).unwrap();
                out.extend(rust_tests(&text).map(str::to_owned));
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(&workspace().join("crates"), &mut out);
    out.extend(xunit_tests(&xunit_sources()).into_iter().map(str::to_owned));
    out
}

/// The names in backquotes in the rows of the plan's 付録 C (both of its tables), each with
/// its row's condition and as its last part (`a::b::name` and `Class.Name` give `name` and
/// `Name`); prefixes (`*`) left out.
fn named_in_the_plan(plan: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    for row in plan.lines() {
        let Some(condition) = row
            .strip_prefix("| ")
            .and_then(|r| r.get(..4))
            .filter(|c| c.starts_with("C-") && c[2..].bytes().all(|b| b.is_ascii_digit()))
            .filter(|_| row.get(6..8) == Some(" |"))
        else {
            continue;
        };
        for quoted in row.split('`').skip(1).step_by(2) {
            let parts = quoted.split(|c: char| " ,、{}()".contains(c));
            for part in parts.filter(|p| !p.is_empty() && !p.ends_with('*')) {
                let leaf = part.rsplit("::").next().unwrap_or(part);
                let leaf = leaf.rsplit('.').next().unwrap_or(leaf);
                out.push((condition, leaf));
            }
        }
    }
    out
}

/// Whether the list's `name` names the test `leaf` (its last part, or a prefix of it).
fn names_leaf(name: &str, leaf: &str) -> bool {
    let last = name.rsplit("::").next().unwrap_or(name);
    let last = last.rsplit('.').next().unwrap_or(last);
    match last.strip_suffix('*') {
        Some(stem) => leaf.starts_with(stem),
        None => last == leaf,
    }
}

/// Whether the attribute lines that end `before` (the text before a `fn`, whose last line is
/// that `fn`'s indentation) hold `#[test]`: the lines above it at its indentation that are
/// attributes or comments, and the deeper ones that continue them.
fn is_test_above(before: &str) -> bool {
    let cut = before.rfind('\n').map_or(0, |i| i + 1);
    let indent = before.len() - cut;
    for line in before[..cut.saturating_sub(1)].lines().rev() {
        let depth = line.len() - line.trim_start().len();
        let line = line.trim();
        if line.is_empty() {
            return false;
        }
        if depth > indent {
            continue;
        }
        if depth < indent {
            return false;
        }
        if line.starts_with("#[test]") {
            return true;
        }
        if !(line.starts_with("#[") || line.starts_with("//") || line.starts_with(")]")) {
            return false;
        }
    }
    false
}

/// The source of the test `name` of `krate` (L0, L2, L3), if its module is there: the file,
/// the body of the module the test must be an item of, the indentation of its items (none
/// for an integration test file's: `tests/file.rs::test` names no module), and the test's
/// name.
fn rust_source(
    krate: &str,
    name: &str,
) -> Result<(PathBuf, String, Option<usize>, String), String> {
    let root = workspace().join("crates").join(krate);
    if let Some((file, test)) = name.split_once("::").filter(|_| name.starts_with("tests/")) {
        let path = root.join(file);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok((path, text, None, test.to_owned()));
    }
    let segments: Vec<&str> = name.split("::").collect();
    let (test, modules) = segments.split_last().ok_or("an empty name")?;
    for k in (0..=modules.len()).rev() {
        let (outer, inline) = modules.split_at(k);
        let files = if outer.is_empty() {
            vec![root.join("src/lib.rs")]
        } else {
            let base = outer.iter().fold(root.join("src"), |p, m| p.join(m));
            vec![base.with_extension("rs"), base.join("mod.rs")]
        };
        let Some(path) = files.into_iter().find(|p| p.exists()) else {
            continue;
        };
        declared(&root, outer)?;
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (body, indent) = module_body(&text, inline)
            .map_err(|m| format!("{}: no inline module {m}", path.display()))?;
        return Ok((path, body.to_owned(), Some(indent), (*test).to_owned()));
    }
    Err(format!("no module of {name} in {}", root.display()))
}

/// Why the file modules `outer` of the crate at `root` are not all built into its tests (none:
/// they are): each one's `mod name;` among its parent file's items (`src/lib.rs` the first's),
/// under no attribute that names a feature outside [`GATED_FEATURES`].
fn declared(root: &Path, outer: &[&str]) -> Result<(), String> {
    for k in 0..outer.len() {
        let parents = if k == 0 {
            vec![root.join("src/lib.rs")]
        } else {
            let base = outer[..k].iter().fold(root.join("src"), |p, m| p.join(m));
            vec![base.with_extension("rs"), base.join("mod.rs")]
        };
        let Some(parent) = parents.into_iter().find(|p| p.exists()) else {
            return Err(format!("no parent file of module {}", outer[k]));
        };
        let text = fs::read_to_string(&parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        let lines: Vec<&str> = text.lines().collect();
        let item = format!("mod {};", outer[k]);
        let at = lines.iter().position(|line| {
            let line = line.strip_prefix("pub ").unwrap_or(line);
            let line = line
                .strip_prefix("pub(")
                .and_then(|rest| rest.split_once(") ").map(|(_, item)| item))
                .unwrap_or(line);
            line == item
        });
        let Some(at) = at else {
            return Err(format!("{}: no `{item}`", parent.display()));
        };
        let attributes = lines[..at]
            .iter()
            .rev()
            .take_while(|line| line.starts_with("#[") || line.starts_with("//"));
        for attribute in attributes {
            let mut rest = *attribute;
            while let Some(at) = rest.find("feature = \"") {
                rest = &rest[at + "feature = \"".len()..];
                let feature = rest.split('"').next().unwrap_or_default();
                if !GATED_FEATURES.contains(&feature) {
                    return Err(format!(
                        "{}: `{item}` is built only with feature {feature}, which no gate turns on",
                        parent.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The C# tests' sources, together.
fn xunit_sources() -> String {
    fn walk(dir: &Path, out: &mut String) {
        for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                if !matches!(
                    path.file_name().and_then(|n| n.to_str()),
                    Some("bin" | "obj")
                ) {
                    walk(&path, out);
                }
            } else if path.extension().is_some_and(|e| e == "cs") {
                out.push_str(&fs::read_to_string(&path).unwrap());
                out.push('\n');
            }
        }
    }
    let mut out = String::new();
    walk(&workspace().join("policy/Koke.Policy.Tests"), &mut out);
    out
}

/// Whether the C# tests have a test `name` (`Class.Method` or `Method`; a prefix when it
/// ends in `*`): a public method with `[Fact]` or `[Theory]` ([`xunit_tests`]), not a class or
/// another method (CP-M6-R R4-8).
fn has_xunit(sources: &str, name: &str) -> bool {
    xunit_tests(sources)
        .into_iter()
        .any(|test| names_leaf(name, test))
}

/// Why the line's test is not there, if it is not.
fn missing(line: &Line<'_>, xunit: &str) -> Option<String> {
    match line.layer {
        "e2e" => {
            let Some((module, test)) = line.name.split_once("::") else {
                return Some("not module::test".into());
            };
            let path = workspace().join(format!("crates/kokewm/tests/e2e/{module}.rs"));
            match fs::read_to_string(&path) {
                Ok(text) if test_at(&text, test, Some(0)) => None,
                Ok(_) => Some(format!("no such test in {}", path.display())),
                Err(e) => Some(format!("{}: {e}", path.display())),
            }
        }
        "xunit" => (!has_xunit(xunit, line.name)).then(|| "no such C# test".into()),
        _ => match rust_source(line.krate, line.name) {
            Ok((path, body, indent, test)) => (!test_at(&body, &test, indent))
                .then(|| format!("no test {test} in {}", path.display())),
            Err(e) => Some(e),
        },
    }
}

#[test]
fn the_conditions_name_tests_that_exist() {
    let text = fs::read_to_string(workspace().join(CONDITIONS)).expect("the conditions' list");
    let lines = lines(&text);
    assert!(!lines.is_empty());
    let xunit = xunit_sources();
    let mut seen = BTreeSet::new();
    let mut wrong = Vec::new();
    for line in &lines {
        assert!(
            line.condition.len() == 4
                && line.condition.starts_with("C-")
                && line.condition[2..].chars().all(|c| c.is_ascii_digit()),
            "{CONDITIONS}: a condition {:?}",
            line.condition
        );
        assert!(
            LAYERS.contains(&line.layer),
            "{CONDITIONS}: a layer {:?}",
            line.layer
        );
        let krate_is = match line.layer {
            "e2e" => line.krate == "kokewm",
            "xunit" => line.krate == "Koke.Policy.Tests",
            _ => workspace().join("crates").join(line.krate).is_dir(),
        };
        assert!(krate_is, "{CONDITIONS}: {} of {}", line.krate, line.name);
        assert!(
            seen.insert((line.condition, line.name)),
            "{CONDITIONS}: {} names {} twice",
            line.condition,
            line.name
        );
        if let Some(why) = missing(line, &xunit) {
            wrong.push(format!(
                "{} {} {}: {why}",
                line.condition, line.layer, line.name
            ));
        }
    }
    assert!(wrong.is_empty(), "names of no test:\n{}", wrong.join("\n"));
}

/// The list holds every test a row of the plan's 付録 C names (that is a test of the
/// workspace), under the row's condition: the names the rows give are the ones checked.
#[test]
fn the_conditions_list_every_test_the_plan_names() {
    let plan = fs::read_to_string(workspace().join(PLAN)).expect("the plan");
    let text = fs::read_to_string(workspace().join(CONDITIONS)).expect("the conditions' list");
    let listed = lines(&text);
    let tests = workspace_tests();
    let unlisted: BTreeSet<String> = named_in_the_plan(&plan)
        .into_iter()
        .filter(|(_, leaf)| tests.contains(*leaf))
        .filter(|(condition, leaf)| {
            !listed
                .iter()
                .any(|l| l.condition == *condition && names_leaf(l.name, leaf))
        })
        .map(|(condition, leaf)| format!("{condition} {leaf}"))
        .collect();
    assert!(
        unlisted.is_empty(),
        "tests 付録 C names that {CONDITIONS} does not list:\n{}",
        unlisted.into_iter().collect::<Vec<_>>().join("\n")
    );
}

/// The plan's rows, the Rust tests and the C# tests are read as the completeness check needs.
#[test]
fn the_completeness_check_reads_rows_and_tests() {
    let plan = "| C-07 | 3 | x | `a::b::the_first_test`、`Cls.TheSecond`, `{c, d_*}` |\n\
                | C-7 | `not_a_row` |\n| 名 | `nor_this` |\n";
    assert_eq!(
        named_in_the_plan(plan),
        [
            ("C-07", "the_first_test"),
            ("C-07", "TheSecond"),
            ("C-07", "c")
        ]
    );
    let rust = "#[test]\nfn one() {}\nfn helper() {}\nmod tests {\n    #[test]\n    #[ignore]\n    fn two() {}\n}\n";
    assert_eq!(rust_tests(rust).collect::<Vec<_>>(), ["one", "two"]);
    let cs = "    [Fact]\n    public void TheOne()\n    public static int Helper(int x)\n    [Theory]\n    [InlineData(1)]\n    public async Task TheTwo(int x)\n";
    assert_eq!(xunit_tests(cs), ["TheOne", "TheTwo"]);
    assert!(names_leaf("a::b::c_d_*", "c_d_e"));
    assert!(names_leaf("Cls.TheOne", "TheOne"));
    assert!(!names_leaf("a::the_one", "the_one_more"));
}

/// J-5113: a name `a::b::c` finds its test `c` inside the inline module `b` of the file `a`,
/// not in another module of that file: `app::effects::tests::blur_budget_*` is no name (the
/// tests are in `tests.rs`'s `mod blur`), `app::effects::tests::blur::blur_budget_*` is.
#[test]
fn a_name_finds_its_test_in_its_own_module_alone() {
    let line = |name| Line {
        condition: "C-46",
        layer: "L2",
        krate: "kokewm-core",
        name,
    };
    let none = String::new();
    for name in [
        "app::effects::tests::blur_budget_falls_back_on_an_allocation_failure",
        "app::effects::tests::blur_budget_*",
    ] {
        assert!(missing(&line(name), &none).is_some(), "{name}");
    }
    for name in [
        "app::effects::tests::blur::blur_budget_falls_back_on_an_allocation_failure",
        "app::effects::tests::blur::blur_budget_*",
    ] {
        assert_eq!(missing(&line(name), &none), None, "{name}");
    }
}

/// The check finds what it should and nothing else: a test, a prefix, an inline module's,
/// an integration file's; not a function that is no test, nor a test of another name.
#[test]
fn the_conditions_check_tells_a_test_from_what_is_not_one() {
    let text = "mod tests {\n    #[test]\n    #[ignore = \"heavy\"]\n    fn a_test_of_it() {}\n\n    fn a_helper() {}\n}\n";
    assert!(has_test(text, "a_test_of_it"));
    assert!(has_test(text, "a_test_*"));
    assert!(!has_test(text, "a_test"));
    assert!(!has_test(text, "a_helper"));
    assert!(!has_test(text, "b_*"));
    let xunit = "    [Fact]\n    public void TheFrameIsDrawn()\n";
    assert!(has_xunit(xunit, "TheFrameIsDrawn"));
    assert!(has_xunit(xunit, "TheFrame*"));
    assert!(!has_xunit(xunit, "TheFrame"));
    // CP-M6-R R4-8: a class whose constructor takes a fixture is no test, nor a public
    // method without [Fact] or [Theory].
    let class = "public class UiCursorSampleTests(CompilerFixture shared) : IClassFixture<CompilerFixture>\n\
                 {\n    public Decision Decide(World world, Request request) => x;\n    [Fact]\n    \
                 public async Task TheSampleDeclaresItsCursors()\n";
    assert!(!has_xunit(class, "UiCursorSampleTests"));
    assert!(!has_xunit(class, "Decide"));
    assert!(has_xunit(
        class,
        "UiCursorSampleTests.TheSampleDeclaresItsCursors"
    ));
    assert!(has_xunit(class, "TheSample*"));
    let line = |layer, krate, name| Line {
        condition: "C-01",
        layer,
        krate,
        name,
    };
    let none = String::new();
    assert_eq!(
        missing(
            &line(
                "e2e",
                "kokewm",
                "gate_scripts::the_conditions_name_tests_that_exist"
            ),
            &none
        ),
        Some(format!(
            "no such test in {}",
            workspace()
                .join("crates/kokewm/tests/e2e/gate_scripts.rs")
                .display()
        )),
        "a test of a module's own module is not the module's"
    );
    assert_eq!(
        missing(
            &line("L2", "kokewm-core", "app::ui::paint::frames::no_such_test"),
            &none
        )
        .map(|w| w.starts_with("no test no_such_test")),
        Some(true)
    );
    assert_eq!(
        missing(
            &line(
                "L0",
                "koke-ui",
                "tests/largest_tree_budget.rs::a_largest_tree_layout_stays_within_the_loop_budget"
            ),
            &none
        ),
        None
    );
}

/// T3-5: a module file the crate never declares, or declares only under a feature no gate turns
/// on, holds no test the list may name; one declared (under `cfg(test)` too) does.
#[test]
fn a_module_file_is_there_only_when_its_parent_declares_it_for_the_gates() {
    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("conditions-{}", std::process::id()));
    let src = root.join("src");
    fs::create_dir_all(src.join("a")).expect("a crate's tree");
    fs::write(
        src.join("lib.rs"),
        "pub(crate) mod a;\n#[cfg(feature = \"never\")]\nmod b;\n#[cfg(all(test, feature = \"testkit\"))]\nmod d;\n",
    )
    .expect("lib.rs");
    fs::write(src.join("a.rs"), "#[cfg(test)]\nmod tests;\n").expect("a.rs");
    for file in ["a/tests.rs", "a/other.rs", "b.rs", "c.rs", "d.rs"] {
        fs::write(src.join(file), "").expect("a module's file");
    }
    assert_eq!(declared(&root, &["a"]), Ok(()));
    assert_eq!(declared(&root, &["a", "tests"]), Ok(()));
    assert_eq!(declared(&root, &["d"]), Ok(()));
    assert!(declared(&root, &["a", "other"]).is_err(), "not declared");
    assert!(declared(&root, &["c"]).is_err(), "not declared");
    assert!(
        declared(&root, &["b"]).is_err(),
        "a feature no gate turns on"
    );
    fs::remove_dir_all(&root).expect("removed");
}
