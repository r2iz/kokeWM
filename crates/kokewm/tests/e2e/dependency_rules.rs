// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/check-deps.sh` on small workspaces of its own (ADR-007 and ADR-014, the M3-0
//! addenda): it fails on a license outside its table, on an adapter crate that reaches
//! tokio or the other adapter's IPC crate, on an `unsafe_code` allowance outside the audited
//! sites, on zbus's default bus addresses, on a clock named in koke-anim, and on the UI
//! crates' rules (ADR-007's M6 addendum: taffy and cosmic-text in their own crates, taffy
//! without `parse`, one version of the font stack), and passes a workspace that keeps the
//! rules.
//!
//! Path crates outside the workspace (`vendor/`) stand in for crates.io crates, so that cargo
//! resolves the fixtures offline; the script reads a path crate's license from its manifest
//! as it reads a registry crate's. The allowance and the calls the script refuses are
//! assembled at run time ([`allowance`], [`bus_call`]), so that this file passes the script
//! itself.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::artifacts::Artifacts;

const SCRIPT: &str = "scripts/check-deps.sh";

/// The repository's root.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The attribute that allows the lint `unsafe_code`, without a reason or with one.
fn allowance(reason: Option<&str>) -> String {
    let lint = "unsafe_code";
    match reason {
        None => format!("#[{}({lint})]", "allow"),
        Some(reason) => format!("#[{}({lint}, reason = \"{reason}\")]", "allow"),
    }
}

/// `<path>::<function>()`, a call of zbus's that connects to a default bus.
fn bus_call(path: &str, function: &str) -> String {
    format!("{path}::{function}{}", "()")
}

/// A crate of a fixture.
struct Crate {
    /// Its directory's name (a vendored crate's under `vendor/`): the name its dependents
    /// give it, with `package = name` when the two differ.
    dir: String,
    name: String,
    version: String,
    /// Empty features it defines.
    features: Vec<String>,
    /// The manifest's `license`. `None`: a member inherits the workspace's
    /// (GPL-3.0-or-later), a vendored crate has a `license-file` only.
    license: Option<String>,
    deps: Vec<String>,
    dev_deps: Vec<String>,
}

/// A workspace for the script, in a test's artifacts: its members under `workspace/crates/`,
/// the vendored crates under `vendor/` (each its own workspace, so that cargo does not take
/// the repository's for theirs), and other files of the workspace.
struct Fixture {
    root: PathBuf,
    members: Vec<Crate>,
    vendored: Vec<Crate>,
    files: Vec<(String, String)>,
}

/// What the script printed: its exit code, and its findings (its stderr lines, without the
/// `check-deps: ` prefix).
#[derive(Debug)]
struct Report {
    output: Output,
    findings: Vec<String>,
}

impl Report {
    /// The rest of each finding that starts with `prefix`, sorted.
    fn after(&self, prefix: &str) -> Vec<&str> {
        let mut rest: Vec<&str> = self
            .findings
            .iter()
            .filter_map(|f| f.strip_prefix(prefix))
            .collect();
        rest.sort_unstable();
        rest
    }

    /// The packages whose license the script refused.
    fn refused_licenses(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .after("license of ")
            .into_iter()
            .filter_map(|rest| rest.split_whitespace().next())
            .collect();
        names.dedup();
        names
    }

    fn has(&self, finding: &str) -> bool {
        self.findings.iter().any(|f| f == finding)
    }
}

impl Fixture {
    fn new(artifacts: &Artifacts) -> Self {
        Self {
            root: artifacts.path("fixture"),
            members: Vec::new(),
            vendored: Vec::new(),
            files: Vec::new(),
        }
    }

    fn member(
        &mut self,
        name: &str,
        license: Option<&str>,
        deps: &[&str],
        dev: &[&str],
    ) -> &mut Self {
        self.members.push(crate_of(name, license, deps, dev));
        self
    }

    fn vendored(&mut self, name: &str, license: Option<&str>, deps: &[&str]) -> &mut Self {
        self.vendored.push(crate_of(name, license, deps, &[]));
        self
    }

    /// Adds a vendored crate `name` of `version` at `vendor/<dir>`, defining the empty
    /// features `features`.
    fn vendored_as(
        &mut self,
        dir: &str,
        name: &str,
        version: &str,
        features: &[&str],
    ) -> &mut Self {
        let mut krate = crate_of(name, Some("MIT"), &[], &[]);
        krate.dir = dir.to_owned();
        krate.version = version.to_owned();
        krate.features = features.iter().map(|&f| f.to_owned()).collect();
        self.vendored.push(krate);
        self
    }

    /// Adds the file `path` of the workspace, with `contents` (a member's `src/lib.rs`
    /// replaces the empty one).
    fn file(&mut self, path: &str, contents: String) -> &mut Self {
        self.files.push((path.to_owned(), contents));
        self
    }

    fn workspace(&self) -> PathBuf {
        self.root.join("workspace")
    }

    /// Where a dependency named `name` is: a member's directory or a vendored crate's.
    fn dependency_path(&self, name: &str) -> PathBuf {
        if self.members.iter().any(|m| m.name == name) {
            self.workspace().join("crates").join(name)
        } else {
            self.root.join("vendor").join(name)
        }
    }

    /// The dependency on `dir` (a member, or a vendored crate by its directory), with
    /// `features` turned on.
    fn dependency(&self, dir: &str, features: &[&str]) -> String {
        let path = self.dependency_path(dir);
        let package = self
            .vendored
            .iter()
            .find(|v| v.dir == dir && v.name != dir)
            .map(|v| format!("package = \"{}\", ", v.name))
            .unwrap_or_default();
        let features = if features.is_empty() {
            String::new()
        } else {
            let quoted: Vec<String> = features.iter().map(|f| format!("\"{f}\"")).collect();
            format!(", features = [{}]", quoted.join(", "))
        };
        format!(
            "{dir} = {{ {package}path = \"{}\"{features} }}\n",
            path.display()
        )
    }

    fn dependency_tables(&self, krate: &Crate) -> String {
        let table = |title: &str, deps: &[String]| {
            let mut text = format!("\n[{title}]\n");
            for dep in deps {
                text.push_str(&self.dependency(dep, &[]));
            }
            text
        };
        table("dependencies", &krate.deps) + &table("dev-dependencies", &krate.dev_deps)
    }

    /// Writes the fixture and runs the script on its workspace.
    fn check(&self) -> Report {
        let names: Vec<String> = self
            .members
            .iter()
            .map(|m| format!("\"crates/{}\"", m.name))
            .collect();
        write(
            &self.workspace().join("Cargo.toml"),
            &format!(
                "[workspace]\nresolver = \"3\"\nmembers = [{}]\n\n[workspace.package]\n\
                 version = \"0.1.0\"\nedition = \"2024\"\nlicense = \"GPL-3.0-or-later\"\n\
                 publish = false\n\n[workspace.lints.rust]\nunsafe_code = \"deny\"\n",
                names.join(", ")
            ),
        );
        for member in &self.members {
            let dir = self.workspace().join("crates").join(&member.name);
            let license = match &member.license {
                None => "license.workspace = true".to_owned(),
                Some(license) => format!("license = \"{license}\""),
            };
            write(
                &dir.join("Cargo.toml"),
                &format!(
                    "[package]\nname = \"{}\"\nversion.workspace = true\nedition.workspace = true\n\
                     {license}\npublish.workspace = true\n{}\n[lints]\nworkspace = true\n",
                    member.name,
                    self.dependency_tables(member)
                ),
            );
            write(&dir.join("src/lib.rs"), "");
        }
        for vendored in &self.vendored {
            let dir = self.root.join("vendor").join(&vendored.dir);
            let license = match &vendored.license {
                None => "license-file = \"LICENSE\"".to_owned(),
                Some(license) => format!("license = \"{license}\""),
            };
            let features: String = vendored
                .features
                .iter()
                .map(|f| format!("{f} = []\n"))
                .collect();
            write(
                &dir.join("Cargo.toml"),
                &format!(
                    "[package]\nname = \"{}\"\nversion = \"{}\"\nedition = \"2024\"\n{license}\n\n\
                     [workspace]\n{}\n[features]\n{features}",
                    vendored.name,
                    vendored.version,
                    self.dependency_tables(vendored)
                ),
            );
            write(&dir.join("LICENSE"), "A notice.\n");
            write(&dir.join("src/lib.rs"), "");
        }
        for (path, contents) in &self.files {
            write(&self.workspace().join(path), contents);
        }

        let output = Command::new(repository().join(SCRIPT))
            .arg(self.workspace())
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("cannot run {SCRIPT}: {e}"));
        let findings = String::from_utf8_lossy(&output.stderr)
            .lines()
            .filter_map(|l| l.strip_prefix("check-deps: "))
            .map(str::to_owned)
            .collect();
        Report { output, findings }
    }
}

fn crate_of(name: &str, license: Option<&str>, deps: &[&str], dev_deps: &[&str]) -> Crate {
    let owned = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect();
    Crate {
        dir: name.to_owned(),
        name: name.to_owned(),
        version: "1.0.0".to_owned(),
        features: Vec::new(),
        license: license.map(str::to_owned),
        deps: owned(deps),
        dev_deps: owned(dev_deps),
    }
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().expect("a file in a directory")).expect("the directory");
    fs::write(path, contents).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}

/// kokewm-core's shm.rs with an allowance on each of the functions `names`.
fn shm_with_allowances(names: &[&str]) -> String {
    let mut text = String::from("impl ShmBuffer {\n");
    for name in names {
        text.push_str(&format!(
            "    {}\n    pub(super) fn {name}(&self) {{}}\n",
            allowance(Some("ADR-014: the audited copy"))
        ));
    }
    text + "}\n"
}

/// A workspace that keeps every rule: a pure crate whose dev-dependencies carry the licenses
/// of the table (in the forms crates.io has: `/`, `WITH`, `AND` with parentheses, and the
/// recorded choices of self_cell and r-efi), the binary, the two adapters on their own IPC
/// crates, kokewm-core wiring them, and the two planned unsafe sites (koke-pipewire's
/// `spa_fill` and `ShmBuffer::write_rows`) beside `copy_rows`.
fn conforming(artifacts: &Artifacts) -> Fixture {
    let licenses = [
        ("unicode-ident", "(MIT OR Apache-2.0) AND Unicode-3.0"),
        ("target-lexicon", "Apache-2.0 WITH LLVM-exception"),
        ("bindgen", "BSD-3-Clause"),
        ("arrayref", "BSD-2-Clause"),
        ("libloading", "ISC"),
        ("slotmap", "Zlib"),
        ("adler2", "0BSD OR MIT OR Apache-2.0"),
        ("tiny-keccak", "CC0-1.0"),
        ("memchr", "Unlicense OR MIT"),
        ("cexpr", "Apache-2.0/MIT"),
        ("uds", "Apache-2.0 / MIT"),
        ("self_cell", "Apache-2.0 OR GPL-2.0-only"),
        ("r-efi", "MIT OR Apache-2.0 OR LGPL-2.1-or-later"),
    ];
    let mut fixture = Fixture::new(artifacts);
    let dev: Vec<&str> = licenses.iter().map(|&(name, _)| name).collect();
    fixture
        .member("koke-time", None, &[], &dev)
        .member("kokewm", None, &[], &[])
        .member(
            "koke-dbus",
            None,
            &["koke-time", "zbus", "async-channel"],
            &[],
        )
        .member("koke-pipewire", None, &["pipewire", "libspa"], &[])
        .member(
            "kokewm-core",
            None,
            &["koke-dbus", "koke-pipewire", "png", "sha2"],
            &[],
        )
        .vendored("zbus", Some("MIT"), &[])
        .vendored("async-channel", Some("Apache-2.0 OR MIT"), &[])
        .vendored("pipewire", Some("MIT"), &[])
        .vendored("libspa", Some("MIT"), &[])
        .vendored("png", Some("MIT OR Apache-2.0"), &[])
        .vendored("sha2", Some("MIT OR Apache-2.0"), &[]);
    for (name, license) in licenses {
        fixture.vendored(name, Some(license), &[]);
    }
    fixture
        .file(
            "crates/koke-pipewire/src/lib.rs",
            format!("//! Streams.\n\n{}\nmod spa_fill;\n", allowance(None)),
        )
        .file("crates/koke-pipewire/src/spa_fill.rs", String::new())
        .file(
            "crates/kokewm-core/src/vk_smithay/renderer/shm.rs",
            shm_with_allowances(&["copy_rows", "write_rows"]),
        )
        .file(
            "crates/koke-dbus/src/lib.rs",
            format!(
                "//! Never `{}`: the address is the app's.\n\
                 pub async fn connect(address: &str) -> zbus::Result<zbus::Connection> {{\n    \
                 zbus::connection::Builder::address(address)?.build().await // not {}\n}}\n",
                bus_call("Connection", "session"),
                bus_call("Connection", "system")
            ),
        );
    fixture
}

#[test]
fn the_dependency_check_passes_a_workspace_that_keeps_the_rules() {
    let artifacts = Artifacts::new("check_deps_passes");

    let report = conforming(&artifacts).check();

    assert!(report.output.status.success(), "{report:?}");
    assert!(
        String::from_utf8_lossy(&report.output.stdout).contains("check-deps: ok"),
        "{report:?}"
    );
}

/// Every package of Cargo.lock needs a license of the table, or a choice recorded in the
/// script's table that names one of its own licenses. A member is GPL-3.0-or-later.
#[test]
fn the_license_check_fails_on_licenses_outside_the_table() {
    let artifacts = Artifacts::new("check_deps_licenses");
    let mut fixture = Fixture::new(&artifacts);
    fixture
        .member("koke-time", Some("MIT"), &[], &[])
        .member(
            "kokewm",
            None,
            &[],
            &[
                "cssparser",
                "dual-cell",
                "notice",
                "self_cell",
                "gpl-only",
                "memchr",
            ],
        )
        // taffy's optional `parse` feature brings it in (m3-plan 3 の 44).
        .vendored("cssparser", Some("MPL-2.0"), &[])
        // A choice the table does not record.
        .vendored("dual-cell", Some("Apache-2.0 OR GPL-2.0-only"), &[])
        .vendored("notice", None, &[])
        // The recorded choice (Apache-2.0) is not among its licenses any more.
        .vendored("self_cell", Some("GPL-2.0-only"), &[])
        .vendored("gpl-only", Some("GPL-3.0-only"), &[])
        .vendored("memchr", Some("Unlicense OR MIT"), &[]);

    let report = fixture.check();

    assert_eq!(report.output.status.code(), Some(1), "{report:?}");
    assert_eq!(
        report.refused_licenses(),
        [
            "cssparser",
            "dual-cell",
            "gpl-only",
            "koke-time",
            "notice",
            "self_cell"
        ],
        "{report:?}"
    );
}

/// An adapter may use its own IPC crate only: koke-dbus reaches tokio through zbus, and
/// koke-pipewire reaches zbus (and tokio) through libspa. kokewm-core reaches zbus through
/// koke-dbus only.
#[test]
fn the_adapter_check_fails_on_tokio_and_the_other_ipc_crate() {
    let artifacts = Artifacts::new("check_deps_adapters");
    let mut fixture = Fixture::new(&artifacts);
    fixture
        .member("koke-time", None, &[], &[])
        .member("kokewm", None, &[], &[])
        .member("koke-dbus", None, &["koke-time", "zbus"], &[])
        .member("koke-pipewire", None, &["pipewire", "libspa"], &[])
        .member("kokewm-core", None, &["koke-dbus", "zbus"], &[])
        .vendored("zbus", Some("MIT"), &["tokio"])
        .vendored("tokio", Some("MIT"), &[])
        .vendored("pipewire", Some("MIT"), &[])
        .vendored("libspa", Some("MIT"), &["zbus"]);

    let report = fixture.check();

    assert_eq!(report.output.status.code(), Some(1), "{report:?}");
    for finding in [
        "koke-dbus must not depend on: tokio",
        "koke-dbus must not depend on: tokio (with --all-features)",
        "koke-pipewire must not depend on: tokio zbus",
        "koke-pipewire must not depend on: tokio zbus (with --all-features)",
        "kokewm-core: external dependency zbus is not allowed",
    ] {
        assert!(report.has(finding), "no {finding:?} in {report:?}");
    }
    assert!(report.refused_licenses().is_empty(), "{report:?}");
}

/// Outside koke-gpu, an allowance is only on the audited declarations, each once:
/// koke-pipewire's private `mod spa_fill;` and kokewm-core's `copy_rows` and `write_rows`.
#[test]
fn the_unsafe_check_fails_outside_the_audited_sites() {
    let artifacts = Artifacts::new("check_deps_unsafe");
    let mut fixture = conforming(&artifacts);
    fixture
        .file(
            "crates/koke-pipewire/src/lib.rs",
            format!("{}\npub mod spa_fill;\n", allowance(None)),
        )
        .file(
            "crates/koke-pipewire/src/stream.rs",
            format!("{}\nfn attach() {{}}\n", allowance(None)),
        )
        .file(
            "crates/kokewm-core/src/vk_smithay/renderer/shm.rs",
            shm_with_allowances(&["copy_rows", "write_rows", "span"]),
        )
        .file(
            "crates/kokewm-core/src/vk_smithay/renderer.rs",
            format!("{}\nmod shm;\n", allowance(Some("ADR-014"))),
        )
        .file(
            "crates/koke-dbus/src/lib.rs",
            format!("#!{}\n", &allowance(None)[1..]),
        );

    let report = fixture.check();

    assert_eq!(report.output.status.code(), Some(1), "{report:?}");
    assert_eq!(
        report.after("unsafe_code is allowed outside crates/koke-gpu: "),
        [
            "crates/koke-dbus/src/lib.rs",
            "crates/koke-pipewire/src/lib.rs",
            "crates/koke-pipewire/src/stream.rs",
            "crates/kokewm-core/src/vk_smithay/renderer.rs",
            "crates/kokewm-core/src/vk_smithay/renderer/shm.rs",
        ],
        "{report:?}"
    );
}

/// zbus's `session()` and `system()` of any type (an alias too) connect to a default bus,
/// in code and in doctests; comments may name them.
#[test]
fn the_address_check_fails_on_zbus_default_buses() {
    let artifacts = Artifacts::new("check_deps_default_bus");
    let mut fixture = conforming(&artifacts);
    fixture.file(
        "crates/koke-dbus/src/bus.rs",
        format!(
            "//! Connects. Never {}.\n\
             /// ```\n\
             /// let c = {}.await?;\n\
             /// ```\n\
             use zbus::Connection as C;\n\
             pub async fn f(address: &str) -> zbus::Result<()> {{\n    \
             let _ = {}.await?;\n    \
             let _ = {}?.build().await?;\n    \
             let _ = C :: {} ( ).await?;\n    \
             let _ = zbus::connection::Builder::address(address)?.build().await?; // not {}\n    \
             /* {} */\n    \
             Ok(())\n}}\n",
            bus_call("Connection", "session"),
            bus_call("zbus::Connection", "session"),
            bus_call("zbus::Connection", "system"),
            bus_call("zbus::connection::Builder", "session"),
            "session",
            bus_call("Connection", "session"),
            bus_call("Connection", "system"),
        ),
    );

    let report = fixture.check();

    assert_eq!(report.output.status.code(), Some(1), "{report:?}");
    let places: Vec<&str> = report
        .after("default bus address at ")
        .into_iter()
        .filter_map(|rest| rest.split_whitespace().next())
        .collect();
    assert_eq!(
        places,
        [
            "crates/koke-dbus/src/bus.rs:3",
            "crates/koke-dbus/src/bus.rs:7",
            "crates/koke-dbus/src/bus.rs:8",
            "crates/koke-dbus/src/bus.rs:9",
        ],
        "{report:?}"
    );
}

/// koke-anim's curves and models are pure functions of the times they are given (ADR-006
/// decision 2; m4-plan 3 の 4): it names no clock, koke-time's or std's, in code or doctests.
/// Comments, and words that only contain a clock's name, pass.
#[test]
fn the_clock_check_fails_when_koke_anim_names_a_clock() {
    let artifacts = Artifacts::new("check_deps_anim_clock");
    let mut fixture = conforming(&artifacts);
    fixture
        .file(
            "crates/koke-anim/src/lib.rs",
            "//! Never reads a Clock or an Instant.\n\
             use koke_time::{Clock, MonoTime};\n\
             pub fn f(c: &dyn Clock) -> MonoTime { c.now() }\n\
             /// ```\n\
             /// let t = koke_time::ManualClock::new(koke_time::MonoTime::ORIGIN);\n\
             /// ```\n\
             pub struct SimClockLike; // a ManualClock in a comment\n"
                .to_owned(),
        )
        .file(
            "crates/koke-anim/src/model.rs",
            "pub fn g() -> std::time::Instant { std::time::Instant::now() }\n".to_owned(),
        );

    let report = fixture.check();

    assert_eq!(report.output.status.code(), Some(1), "{report:?}");
    let places: Vec<&str> = report
        .after("koke-anim names a clock at ")
        .into_iter()
        .filter_map(|rest| rest.split_whitespace().next())
        .collect();
    assert_eq!(
        places,
        [
            "crates/koke-anim/src/lib.rs:2",
            "crates/koke-anim/src/lib.rs:3",
            "crates/koke-anim/src/lib.rs:5",
            "crates/koke-anim/src/model.rs:1",
            "crates/koke-anim/src/model.rs:1",
        ],
        "{report:?}"
    );
}

/// PipeWire's `connect` and `connect_rc` of a context connect to the remote the environment
/// names, else to PipeWire's own default (m3-plan 3 の 47): only `connect_fd` and its `_rc`
/// twin pass, as do a stream's `connect`, and comments.
#[test]
fn the_address_check_fails_on_pipewire_default_remotes() {
    let artifacts = Artifacts::new("check_deps_default_remote");
    let mut fixture = conforming(&artifacts);
    // Built at run time, so that this file holds none of the calls it checks for.
    let call = |method: &str, args: &str| format!("{method}({args})");
    fixture.file(
        "crates/koke-pipewire/src/stream.rs",
        format!(
            "//! Never `context.{}`.\n\
             pub fn f(context: &C, fd: F, stream: &S) {{\n    \
             let _ = context.{};\n    \
             let _ = context.{};\n    \
             let _ = context . {};\n    \
             let _ = context.connect_fd_rc(fd, None); // not .{}\n    \
             let _ = context.connect_fd(fd, None);\n    \
             let _ = stream.{};\n\
             }}\n",
            call("connect", "None"),
            call("connect", "None"),
            call("connect_rc", "Some(properties)"),
            call("connect ", " Some(p) "),
            call("connect_rc", "None"),
            call("connect", "Direction::Output, None, flags, &mut pods"),
        ),
    );

    let report = fixture.check();

    assert_eq!(report.output.status.code(), Some(1), "{report:?}");
    let places: Vec<&str> = report
        .after("default PipeWire remote at ")
        .into_iter()
        .filter_map(|rest| rest.split_whitespace().next())
        .collect();
    assert_eq!(
        places,
        [
            "crates/koke-pipewire/src/stream.rs:3",
            "crates/koke-pipewire/src/stream.rs:4",
            "crates/koke-pipewire/src/stream.rs:5",
        ],
        "{report:?}"
    );
}

/// The manifest of a member `name`, with `extra` after its package table: a features table,
/// or a dependency that turns a feature on.
fn manifest_with(name: &str, extra: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion.workspace = true\nedition.workspace = true\n\
         license.workspace = true\npublish.workspace = true\n\n{extra}\n[lints]\nworkspace = true\n"
    )
}

/// m3-plan 7.2: the S7 GPU hang tool's feature `s7-hang` is koke-render's own. koke-render
/// may define it; any other manifest that names it (a dependency that turns it on, a feature
/// that forwards it, the workspace's) fails the check, so that no other build can reach the
/// tool.
#[test]
fn check_deps_refuses_the_hang_feature_outside_koke_render() {
    let feature = ["s7", "hang"].join("-");
    let artifacts = Artifacts::new("check_deps_hang_feature");
    let mut fixture = conforming(&artifacts);
    fixture.member("koke-render", None, &[], &[]);
    let own = manifest_with("koke-render", &format!("[features]\n{feature} = []\n"));
    fixture.file("crates/koke-render/Cargo.toml", own);

    let report = fixture.check();
    assert!(
        report.output.status.success(),
        "its own feature: {report:?}"
    );

    let render = fixture.dependency_path("koke-render");
    let reaching = manifest_with(
        "kokewm",
        &format!(
            "[dev-dependencies]\nkoke-render = {{ path = \"{}\", features = [\"{feature}\"] }}\n",
            render.display()
        ),
    );
    fixture.file("crates/kokewm/Cargo.toml", reaching);

    let report = fixture.check();
    assert_eq!(report.output.status.code(), Some(1), "{report:?}");
    assert_eq!(
        report.after("the GPU hang tool's feature is koke-render's own: "),
        ["crates/kokewm/Cargo.toml"],
        "{report:?}"
    );
}

/// koke-gpu's format types are converted in kokewm-core's vk_smithay only: kokewm-core and the
/// binary may not name them elsewhere, but the e2e's test client, which reaches koke-gpu
/// through a dev-dependency to make its own dmabufs (m5b-plan 6.1; J-3177), may.
#[test]
fn the_format_type_check_refuses_the_crates_and_leaves_the_e2e_client() {
    let artifacts = Artifacts::new("check_deps_format_types");
    let mut fixture = conforming(&artifacts);
    let names = "use koke_gpu::{Fourcc, Modifier};\npub fn f(_: Fourcc, _: Modifier) {}\n";
    fixture
        .file("crates/kokewm-core/src/app/formats.rs", names.to_owned())
        .file("crates/kokewm/src/main.rs", names.to_owned())
        .file(
            "crates/kokewm/tests/e2e/client_buffers.rs",
            names.to_owned(),
        );

    let report = fixture.check();

    assert_eq!(report.output.status.code(), Some(1), "{report:?}");
    let places: Vec<&str> = report
        .after("koke_gpu format type used outside vk_smithay: ")
        .into_iter()
        .filter_map(|rest| rest.split_whitespace().next())
        .collect();
    assert_eq!(
        places,
        [
            "crates/kokewm-core/src/app/formats.rs",
            "crates/kokewm/src/main.rs"
        ],
        "{report:?}"
    );
}

/// ADR-007's M6 addendum (ADR-031 decisions 2-5): koke-ui and koke-text keep the L0
/// prohibitions and their own external crates (taffy, cosmic-text: no other member may
/// depend on them), taffy's `parse` and `parse_faster` stay off, and the app wires both.
#[test]
fn the_ui_crates_keep_their_own_crates_and_taffy_stays_without_parse() {
    let artifacts = Artifacts::new("check_deps_ui_crates");
    let mut fixture = conforming(&artifacts);
    fixture
        .member("koke-geom", None, &[], &[])
        .member("koke-ui", None, &["taffy", "koke-geom"], &[])
        .member(
            "koke-text",
            None,
            &["cosmic-text", "koke-ui", "koke-geom"],
            &[],
        )
        .vendored_as("taffy", "taffy", "0.12.1", &["parse", "parse_faster"])
        .vendored("cosmic-text", Some("MIT OR Apache-2.0"), &[])
        .vendored("smithay", Some("MIT"), &[]);
    let core = |extra: &[&str]| {
        let mut deps = String::from("[dependencies]\n");
        for dir in [
            "koke-dbus",
            "koke-pipewire",
            "png",
            "sha2",
            "koke-ui",
            "koke-text",
        ]
        .iter()
        .chain(extra)
        {
            deps.push_str(&fixture.dependency(dir, &[]));
        }
        manifest_with("kokewm-core", &deps)
    };
    let wired = core(&[]);
    let reaching = core(&["cosmic-text"]);
    let ui = manifest_with(
        "koke-ui",
        &format!(
            "[dependencies]\n{}{}",
            fixture.dependency("taffy", &["parse"]),
            fixture.dependency("koke-geom", &[])
        ),
    );
    let text = manifest_with(
        "koke-text",
        &format!(
            "[dependencies]\n{}{}",
            fixture.dependency("cosmic-text", &[]),
            fixture.dependency("smithay", &[])
        ),
    );
    fixture.file("crates/kokewm-core/Cargo.toml", wired);

    let report = fixture.check();
    assert!(report.output.status.success(), "{report:?}");

    fixture
        .file("crates/kokewm-core/Cargo.toml", reaching)
        .file("crates/koke-ui/Cargo.toml", ui)
        .file("crates/koke-text/Cargo.toml", text);

    let report = fixture.check();
    assert_eq!(report.output.status.code(), Some(1), "{report:?}");
    for finding in [
        "kokewm-core: external dependency cosmic-text is not allowed",
        "koke-text: external dependency smithay is not allowed",
        "koke-text must not depend on: smithay",
        "taffy feature parse is enabled",
    ] {
        assert!(report.has(finding), "{finding}: {report:?}");
    }
}

/// M6 P0 8.6: the font stack under cosmic-text resolves to one version of skrifa (and of
/// read-fonts and font-types); two in Cargo.lock fail the check.
#[test]
fn the_font_stack_resolves_to_one_version() {
    let artifacts = Artifacts::new("check_deps_font_stack");
    let mut fixture = conforming(&artifacts);
    fixture
        .member("koke-geom", None, &[], &[])
        .member("koke-ui", None, &[], &[])
        .member("koke-text", None, &["cosmic-text"], &[])
        .vendored_as("skrifa-a", "skrifa", "0.40.0", &[])
        .vendored_as("skrifa-b", "skrifa", "0.44.0", &[])
        .vendored("cosmic-text", Some("MIT OR Apache-2.0"), &["skrifa-a"]);

    let report = fixture.check();
    assert!(report.output.status.success(), "one version: {report:?}");

    fixture.vendored("swash", Some("MIT OR Apache-2.0"), &["skrifa-b"]);
    let text = manifest_with(
        "koke-text",
        &format!(
            "[dependencies]\n{}[dev-dependencies]\n{}",
            fixture.dependency("cosmic-text", &[]),
            fixture.dependency("swash", &[])
        ),
    );
    fixture.file("crates/koke-text/Cargo.toml", text);

    let report = fixture.check();
    assert_eq!(report.output.status.code(), Some(1), "{report:?}");
    assert_eq!(
        report.after("the font stack takes one version of "),
        ["skrifa: Cargo.lock has 0.40.0, 0.44.0"],
        "{report:?}"
    );
}
