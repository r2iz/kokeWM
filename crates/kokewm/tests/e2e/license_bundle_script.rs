// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/license-bundle.sh ROOT NUGET_PACKAGES OUT`, the notices bundle of the package
//! (`docs/design/system-install-plan.md`): into an empty OUT it writes `bundle/` (what
//! `scripts/system-install.sh install` puts in `usr/share/licenses/<name>/`) and, beside it,
//! `license-expressions.txt` and `license-symbols.txt`; it fails, naming each, when a notice
//! is missing.
//!
//! Most tests drive it with stand-ins first in `PATH`: a `cargo` that answers `tree` and
//! `metadata` from files the test writes (and notes each call), a `rustc` that names a
//! sysroot of the test's, and a `pkg-config` that names an include directory of the test's
//! SPA headers ([`Spa`]); the crates, the NuGet packages folder, the sysroot and the headers
//! are the test's own, under its artifacts. One test runs the real cargo on a small workspace
//! of path crates for the edges cargo tree keeps; the last ones read the repository's own
//! notices (`data/licenses/`) and bundle the repository itself (the only test that reads the
//! host's SPA headers).

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use crate::artifacts::Artifacts;
use crate::install_session_script::fixture_command;

const SCRIPT: &str = "scripts/license-bundle.sh";
/// How the script asks cargo for the crates the products link or that generate code into them
/// at build time, and for their attributes.
pub(crate) const TREE_CALL: &str = "tree --frozen --target x86_64-unknown-linux-gnu -e \
                                    normal,build -p kokewm -p kokectl --prefix none --format {p}";
pub(crate) const METADATA_CALL: &str =
    "metadata --frozen --format-version 1 --filter-platform x86_64-unknown-linux-gnu";
/// The policy host's lock, whose packages the bundle holds.
const LOCK: &str = "policy/Koke.Policy.Launcher/packages.lock.json";
/// The index of kokeWM's own notices, and their directory.
const KOKEWM_NOTICES: &str = "data/licenses/kokewm";
const INDEX: &str = "data/licenses/kokewm/INDEX.tsv";
/// The stand-in rustc's version line.
const RUSTC_VERSION: &str = "rustc 1.99.0 (stand-in 2026-12-12)";
/// How the script asks pkg-config for the include directory of PipeWire's SPA headers.
pub(crate) const SPA_CALL: &str = "--cflags-only-I libspa-0.2";
/// The file of the bundle's `kokewm/` that the script writes from the SPA headers.
pub(crate) const SPA_HOLDERS: &str = "kokewm/pipewire-spa-holders.txt";
/// The holder of [`Spa::one`]'s header.
const SPA_HOLDER: &str = "Copyright © 2018 A. Holder";
/// A license file's text as the tests' packages hold it.
const MIT_TEXT: &str = "MIT License\n\nCopyright (c) a test's holder\n";

/// A FALLBACK.txt as the tests' fallbacks hold it, the license of its texts `license`.
fn why(license: &str) -> String {
    format!("a-package 1.0.0: a test's fallback.\n\nLicense: {license}\n\nWhy: a test's.\n")
}

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn write(path: &Path, contents: &str, mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// `text` as a JSON string.
fn json(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A package the stand-in `cargo metadata` lists, with the files of its directory.
#[derive(Clone, Debug)]
pub(crate) struct Package {
    name: String,
    version: String,
    license: Option<String>,
    license_file: Option<String>,
    /// Each file's path in the package, contents and mode; a contents of `-> TARGET` makes a
    /// symlink to TARGET.
    files: Vec<(String, String, u32)>,
    member: bool,
    /// The metadata's source; none for a path package (under the repository's `vendor/`, or
    /// outside the repository when `outside`).
    source: Option<String>,
    outside: bool,
}

impl Package {
    /// A crates.io package with a `LICENSE` and the license `license`.
    pub(crate) fn registry(name: &str, version: &str, license: &str) -> Self {
        Self {
            name: name.to_owned(),
            version: version.to_owned(),
            license: Some(license.to_owned()),
            license_file: None,
            files: vec![("LICENSE".to_owned(), MIT_TEXT.to_owned(), 0o644)],
            member: false,
            source: Some("registry+https://github.com/rust-lang/crates.io-index".to_owned()),
            outside: false,
        }
    }

    /// A workspace member (kokeWM's own crate), with no files.
    fn member(name: &str) -> Self {
        Self {
            member: true,
            source: None,
            files: Vec::new(),
            ..Self::registry(name, "0.1.0", "GPL-3.0-or-later")
        }
    }

    /// This package with the files `files` instead of its own.
    fn with_files(mut self, files: &[(&str, &str, u32)]) -> Self {
        self.files = files
            .iter()
            .map(|(path, text, mode)| ((*path).to_owned(), (*text).to_owned(), *mode))
            .collect();
        self
    }

    fn with_source(mut self, source: Option<&str>) -> Self {
        self.source = source.map(str::to_owned);
        self
    }

    fn with_license(mut self, license: Option<&str>) -> Self {
        self.license = license.map(str::to_owned);
        self
    }

    fn with_license_file(mut self, file: &str) -> Self {
        self.license_file = Some(file.to_owned());
        self
    }

    /// This package as a path package outside the repository.
    fn outside_the_repository(mut self) -> Self {
        self.source = None;
        self.outside = true;
        self
    }

    /// Its directory in the bundle (`<name>-<version>`).
    fn entry(&self) -> String {
        format!("{}-{}", self.name, self.version)
    }

    /// Its line in `cargo tree`'s answer.
    fn tree_line(&self, root: &Path) -> String {
        if self.member {
            format!(
                "{} v{} ({})",
                self.name,
                self.version,
                root.join("crates").join(&self.name).display()
            )
        } else {
            format!("{} v{}", self.name, self.version)
        }
    }

    /// Writes its files (registry packages and path packages outside the repository under
    /// `registry`, other path packages under the repository's `vendor/`); its manifest's
    /// path.
    fn lay_out(&self, root: &Path, registry: &Path, n: usize) -> PathBuf {
        let dir = if self.member {
            root.join("crates").join(&self.name)
        } else if self.source.is_some() || self.outside {
            registry.join(format!("{}-{n}", self.entry()))
        } else {
            root.join("vendor").join(self.entry())
        };
        fs::create_dir_all(&dir).unwrap();
        for (path, text, mode) in &self.files {
            let to = dir.join(path);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            match text.strip_prefix("-> ") {
                Some(target) => symlink(target, &to).unwrap(),
                None => write(&to, text, *mode),
            }
        }
        dir.join("Cargo.toml")
    }

    fn id(&self, n: usize) -> String {
        format!(
            "{}#{}@{}-{n}",
            self.source.as_deref().unwrap_or("path"),
            self.name,
            self.version
        )
    }

    fn metadata(&self, manifest: &Path, n: usize) -> String {
        let optional = |value: &Option<String>| value.as_deref().map_or("null".to_owned(), json);
        format!(
            "{{\"name\":{},\"version\":{},\"id\":{},\"license\":{},\"license_file\":{},\
             \"authors\":[\"A. Author <a@example.org>\",\"B. Author\"],\
             \"repository\":\"https://example.org/{}\",\"source\":{},\"manifest_path\":{},\
             \"dependencies\":[],\"targets\":[],\"features\":{{}}}}",
            json(&self.name),
            json(&self.version),
            json(&self.id(n)),
            optional(&self.license),
            optional(&self.license_file),
            self.name,
            optional(&self.source),
            json(manifest.to_str().unwrap()),
        )
    }
}

/// A NuGet package of the policy host's lock and of the packages folder.
#[derive(Clone, Debug)]
pub(crate) struct NugetPackage {
    id: String,
    version: String,
    /// The nuspec's license lines (none: a package of only a licenseUrl).
    license_lines: Vec<String>,
    /// Files of the package's directory but its nuspec: path, contents, mode.
    files: Vec<(String, String, u32)>,
    nuspec: bool,
    /// Whether its nuspec marks it a development dependency.
    development: bool,
}

impl NugetPackage {
    /// A package with a root `LICENSE.txt` (0755, as NuGet's extraction leaves some) and the
    /// license expression `expression`.
    pub(crate) fn new(id: &str, version: &str, expression: &str) -> Self {
        Self {
            id: id.to_owned(),
            version: version.to_owned(),
            license_lines: vec![format!(
                "    <license type=\"expression\">{expression}</license>\r"
            )],
            files: vec![("LICENSE.txt".to_owned(), MIT_TEXT.to_owned(), 0o755)],
            nuspec: true,
            development: false,
        }
    }

    fn with_files(mut self, files: &[(&str, &str, u32)]) -> Self {
        self.files = files
            .iter()
            .map(|(path, text, mode)| ((*path).to_owned(), (*text).to_owned(), *mode))
            .collect();
        self
    }

    fn with_license_lines(mut self, lines: &[&str]) -> Self {
        self.license_lines = lines.iter().map(|l| (*l).to_owned()).collect();
        self
    }

    /// This package with its nuspec marking it a development dependency (as analyzers are).
    fn development_dependency(mut self) -> Self {
        self.development = true;
        self
    }

    fn entry(&self) -> String {
        format!("{}-{}", self.id, self.version)
    }

    fn dir(&self, folder: &Path) -> PathBuf {
        folder
            .join(self.id.to_lowercase())
            .join(self.version.to_lowercase())
    }

    fn nuspec_name(&self) -> String {
        format!("{}.nuspec", self.id.to_lowercase())
    }

    fn nuspec(&self) -> String {
        let development = if self.development {
            "    <developmentDependency>true</developmentDependency>\r\n"
        } else {
            ""
        };
        format!(
            "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<package \
             xmlns=\"http://schemas.microsoft.com/packaging/2013/05/nuspec.xsd\">\r\n  \
             <metadata>\r\n    <id>{}</id>\r\n    <version>{}</version>\r\n{development}{}\n    \
             <licenseUrl>https://example.org/license</licenseUrl>\r\n  </metadata>\r\n\
             </package>\r\n",
            self.id,
            self.version,
            self.license_lines.join("\n")
        )
    }

    /// Writes it into the packages folder `folder`.
    pub(crate) fn lay_out(&self, folder: &Path) {
        let dir = self.dir(folder);
        fs::create_dir_all(&dir).unwrap();
        if self.nuspec {
            write(&dir.join(self.nuspec_name()), &self.nuspec(), 0o755);
        }
        write(
            &dir.join(format!("{}.nupkg", self.id.to_lowercase())),
            "zip",
            0o644,
        );
        for (path, text, mode) in &self.files {
            write(&dir.join(path), text, *mode);
        }
    }
}

/// The policy host's lock of `packages` (each twice, under two frameworks, with the projects
/// it builds between them), in the order given.
fn lock_json(packages: &[NugetPackage]) -> String {
    let entries = |indent: &str| {
        let mut items: Vec<String> = packages
            .iter()
            .map(|p| {
                format!(
                    "{indent}\"{}\": {{\"type\": \"Transitive\", \"resolved\": \"{}\", \
                     \"contentHash\": \"x\"}}",
                    p.id, p.version
                )
            })
            .collect();
        items.push(format!(
            "{indent}\"koke.policy.host\": {{\"type\": \"Project\"}}"
        ));
        items.join(",\n")
    };
    format!(
        "{{\n  \"version\": 2,\n  \"dependencies\": {{\n    \"net11.0\": {{\n{}\n    }},\n    \
         \"net11.0/linux-x64\": {{\n{}\n    }}\n  }}\n}}\n",
        entries("      "),
        entries("      ")
    )
}

/// The Rust sysroot's notices, as rustup lays them out or as Arch's `rust` package does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Rustup,
    Arch,
    None,
}

/// The sysroot of `layout` at `dir`: its notice files, relative to it, and their contents.
fn lay_out_sysroot(dir: &Path, layout: Layout) -> Vec<(&'static str, &'static str)> {
    let files: Vec<(&str, &str)> = match layout {
        Layout::Rustup => vec![
            (
                "share/doc/rust/COPYRIGHT-library.html",
                "<html>std's notices</html>\n",
            ),
            ("share/doc/rust/licenses/MIT.txt", "MIT text\n"),
            ("share/doc/rust/licenses/Unicode-3.0.txt", "Unicode text\n"),
            ("share/doc/rust/COPYRIGHT.html", "not the library's\n"),
        ],
        Layout::Arch => vec![
            ("share/licenses/rust/COPYRIGHT.rustc", "rustc's COPYRIGHT\n"),
            ("share/licenses/rust/LICENSE-MIT.rustc", "MIT text\n"),
        ],
        Layout::None => vec![("share/doc/rust/README.md", "no notices\n")],
    };
    for (path, text) in &files {
        write(&dir.join(path), text, 0o755);
    }
    fs::create_dir_all(dir.join("lib/rustlib")).unwrap();
    files
}

/// A `rustc` at `path` that notes its calls in `calls` and names `sysroot`.
fn rustc_stand_in(path: &Path, sysroot: &Path, calls: &Path) {
    write(
        path,
        &format!(
            "#!/bin/bash\nprintf '%s\\n' \"$*\" >>'{}'\n\
             [[ $* == '--print sysroot' ]] && {{ echo '{}'; exit 0; }}\n\
             [[ $* == --version ]] && {{ echo '{RUSTC_VERSION}'; exit 0; }}\nexit 1\n",
            calls.display(),
            sysroot.display()
        ),
        0o755,
    );
}

/// An SPA header as PipeWire writes one: a comment line of its holder's SPDX tag and one of
/// its license's (put together at run time: the reuse tool reads every line of this file),
/// each left out when none.
fn spa_header(holder: Option<&str>, license: Option<&str>) -> String {
    let mut text = "/* Simple Plugin API */\n".to_owned();
    if let Some(holder) = holder {
        text += &format!("/* SPDX-File{}: {holder} */\n", "CopyrightText");
    }
    if let Some(license) = license {
        text += &format!("/* SPDX-License-{}: {license} */\n", "Identifier");
    }
    text + "\n#ifndef SPA_TEST_H\n#define SPA_TEST_H\n#endif\n"
}

/// A test's SPA headers (PipeWire's, whose holders the bundle gathers) and the `pkg-config`
/// that names their include directory.
#[derive(Clone, Debug)]
pub(crate) struct Spa {
    /// What `pkg-config --cflags-only-I libspa-0.2` prints, `{include}` standing for the
    /// include directory; none: it fails.
    flags: Option<String>,
    /// Each header's path under the include directory, and its text; a text of `-> TARGET`
    /// makes a symlink to TARGET.
    headers: Vec<(String, String)>,
}

impl Spa {
    /// One header, `spa/buffer/buffer.h` (the one kokewm's code calls), MIT, of
    /// [`SPA_HOLDER`].
    pub(crate) fn one() -> Self {
        Self {
            flags: Some("-I{include}".to_owned()),
            headers: vec![(
                "spa/buffer/buffer.h".to_owned(),
                spa_header(Some(SPA_HOLDER), Some("MIT")),
            )],
        }
    }

    /// Writes the headers under `include` (anything there before removed) and, at
    /// `bin/pkg-config`, a pkg-config that notes its arguments in `calls`, answers
    /// [`SPA_CALL`] with the flags, and fails otherwise or without flags. While `CPATH` is
    /// set and `PKG_CONFIG_ALLOW_SYSTEM_CFLAGS` is not 1, its answer is empty: pkgconf leaves
    /// out an `-I` of a directory `CPATH` names, unless that variable is 1 (as pkg-config-rs,
    /// in libspa-sys's build, runs it).
    pub(crate) fn lay_out(&self, include: &Path, bin: &Path, calls: &Path) {
        let _ = fs::remove_dir_all(include);
        fs::create_dir_all(include).unwrap();
        for (path, text) in &self.headers {
            let to = include.join(path);
            match text.strip_prefix("-> ") {
                Some(target) => {
                    fs::create_dir_all(to.parent().unwrap()).unwrap();
                    symlink(target, &to).unwrap();
                }
                None => write(&to, text, 0o644),
            }
        }
        let answer = match &self.flags {
            Some(flags) => format!(
                "echo '{}'\n",
                flags.replace("{include}", include.to_str().unwrap())
            ),
            None => "echo 'Package libspa-0.2 was not found' >&2\nexit 1\n".to_owned(),
        };
        write(
            &bin.join("pkg-config"),
            &format!(
                "#!/bin/bash\nprintf '%s\\n' \"$*\" >>'{}'\n\
                 [[ $* == '{SPA_CALL}' ]] || exit 1\n\
                 [[ -z ${{CPATH:-}} || ${{PKG_CONFIG_ALLOW_SYSTEM_CFLAGS:-}} == 1 ]] || \
                 {{ echo; exit 0; }}\n{answer}",
                calls.display()
            ),
            0o755,
        );
    }
}

/// Copies the repository's notices of kokeWM's own code (`data/licenses/kokewm/` and the
/// license texts of `LICENSES/`, which its index names) into the copy at `root`.
pub(crate) fn copy_kokewm_notices(root: &Path) {
    for dir in [KOKEWM_NOTICES, "LICENSES"] {
        for entry in fs::read_dir(workspace().join(dir)).unwrap() {
            let path = entry.unwrap().path();
            let to = root.join(dir).join(path.file_name().unwrap());
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(&path, to).unwrap();
        }
    }
}

/// The repository's index of kokeWM's own notices: each one's name in the bundle's
/// `kokewm/`, its source in the repository and its license expression.
fn kokewm_index() -> Vec<(String, String, String)> {
    read(&workspace().join(INDEX))
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let fields: Vec<&str> = l.split('\t').collect();
            assert_eq!(fields.len(), 4, "{l:?}");
            (
                fields[0].to_owned(),
                fields[1].to_owned(),
                fields[2].to_owned(),
            )
        })
        .collect()
}

/// What the stand-ins answer for one package of each kind: `cargo tree` and `cargo metadata`
/// (the files the stand-in `cargo` prints), and the NuGet packages that a stand-in restore
/// puts into a packages folder.
pub(crate) struct Answers {
    pub(crate) tree: PathBuf,
    pub(crate) metadata: PathBuf,
    pub(crate) nuget: PathBuf,
}

/// The crate both products link in [`one_of_each`].
pub(crate) const ONE_CRATE: &str = "some-crate-1.0.0";
/// The NuGet package of [`one_of_each`].
pub(crate) const ONE_NUGET: &str = "Test.Package-1.0.0";

/// The inputs of a bundle of one package of each kind, for a test's copy of the repository
/// at `root` with stand-ins in `bin`: the two products and one crate (with a 0755 license
/// file), the lock of one NuGet package (in the packages folder `Answers::nuget`, with a
/// root license file), rustup's sysroot (named by a stand-in `rustc` in `bin`, which notes
/// its calls in `rustc-calls`), one SPA header ([`Spa::one`], under `spa-include`, named by a
/// stand-in `pkg-config` in `bin`, which notes its calls in `pkg-config-calls`), and kokeWM's
/// own notices.
pub(crate) fn one_of_each(artifacts: &Artifacts, root: &Path, bin: &Path) -> Answers {
    let packages = [
        Package::member("kokewm"),
        Package::member("kokectl"),
        Package::registry("some-crate", "1.0.0", "MIT OR Apache-2.0").with_files(&[(
            "LICENSE-MIT",
            MIT_TEXT,
            0o755,
        )]),
    ];
    let registry = artifacts.path("registry");
    let answers = Answers {
        tree: artifacts.path("answers/tree"),
        metadata: artifacts.path("answers/metadata.json"),
        nuget: artifacts.path("answers/nuget"),
    };
    let lines = [
        packages[0].tree_line(root),
        packages[2].tree_line(root),
        String::new(),
        packages[1].tree_line(root),
        format!("{} (*)", packages[2].tree_line(root)),
    ];
    write(&answers.tree, &format!("{}\n", lines.join("\n")), 0o644);
    write(
        &answers.metadata,
        &metadata_json(root, &registry, &packages),
        0o644,
    );
    let nuget = NugetPackage::new("Test.Package", "1.0.0", "BSD-3-Clause");
    nuget.lay_out(&answers.nuget);
    write(&root.join(LOCK), &lock_json(&[nuget]), 0o644);
    let sysroot = artifacts.path("sysroot");
    lay_out_sysroot(&sysroot, Layout::Rustup);
    rustc_stand_in(&bin.join("rustc"), &sysroot, &artifacts.path("rustc-calls"));
    Spa::one().lay_out(
        &artifacts.path("spa-include"),
        bin,
        &artifacts.path("pkg-config-calls"),
    );
    copy_kokewm_notices(root);
    answers
}

/// `cargo metadata`'s answer for `packages` (laid out by this), in their order.
fn metadata_json(root: &Path, registry: &Path, packages: &[Package]) -> String {
    let listed: Vec<String> = packages
        .iter()
        .enumerate()
        .map(|(n, p)| p.metadata(&p.lay_out(root, registry, n), n))
        .collect();
    let members: Vec<String> = packages
        .iter()
        .enumerate()
        .filter(|(_, p)| p.member)
        .map(|(n, p)| json(&p.id(n)))
        .collect();
    format!(
        "{{\"packages\":[{}],\"workspace_members\":[{}],\"workspace_default_members\":[],\
         \"resolve\":null,\"target_directory\":{},\"version\":1,\"workspace_root\":{},\
         \"metadata\":null}}\n",
        listed.join(","),
        members.join(","),
        json(root.join("target").to_str().unwrap()),
        json(root.to_str().unwrap())
    )
}

/// A test's inputs of the bundle: a copy of the repository's parts the bundle reads (at
/// `repo`), packages, a NuGet packages folder (`nuget`), a sysroot, SPA headers (under
/// `spa-include`), and the stand-ins.
struct World {
    artifacts: Artifacts,
    root: PathBuf,
    bin: PathBuf,
    nuget: PathBuf,
    sysroot: PathBuf,
    packages: Vec<Package>,
    /// `cargo tree`'s answer; none: the products' and each package's line.
    tree: Option<Vec<String>>,
    nuget_packages: Vec<NugetPackage>,
    layout: Layout,
    spa: Spa,
}

impl World {
    fn new(test: &str) -> Self {
        let artifacts = Artifacts::new(test);
        let world = Self {
            root: artifacts.path("repo"),
            bin: artifacts.path("bin"),
            nuget: artifacts.path("nuget"),
            sysroot: artifacts.path("sysroot"),
            artifacts,
            packages: vec![
                Package::member("kokewm"),
                Package::member("kokectl"),
                Package::registry("some-crate", "1.0.0", "MIT"),
            ],
            tree: None,
            nuget_packages: vec![NugetPackage::new("Test.Package", "1.0.0", "BSD-3-Clause")],
            layout: Layout::Rustup,
            spa: Spa::one(),
        };
        copy_kokewm_notices(&world.root);
        world
    }

    /// Writes the inputs: the stand-ins' answers, the packages, the lock, the packages
    /// folder, the sysroot and the SPA headers.
    fn lay_out(&self) {
        let _ = fs::remove_dir_all(self.artifacts.path("registry"));
        let _ = fs::remove_dir_all(self.root.join("vendor"));
        let _ = fs::remove_dir_all(&self.nuget);
        let _ = fs::remove_dir_all(&self.sysroot);
        let tree = self.tree.clone().unwrap_or_else(|| {
            self.packages
                .iter()
                .map(|p| p.tree_line(&self.root))
                .collect()
        });
        write(
            &self.artifacts.path("answers/tree"),
            &format!("{}\n", tree.join("\n")),
            0o644,
        );
        write(
            &self.artifacts.path("answers/metadata.json"),
            &metadata_json(&self.root, &self.artifacts.path("registry"), &self.packages),
            0o644,
        );
        for package in &self.nuget_packages {
            package.lay_out(&self.nuget);
        }
        fs::create_dir_all(&self.nuget).unwrap();
        write(
            &self.root.join(LOCK),
            &lock_json(&self.nuget_packages),
            0o644,
        );
        lay_out_sysroot(&self.sysroot, self.layout);
        rustc_stand_in(
            &self.bin.join("rustc"),
            &self.sysroot,
            &self.artifacts.path("rustc-calls"),
        );
        self.spa.lay_out(
            &self.spa_include(),
            &self.bin,
            &self.artifacts.path("pkg-config-calls"),
        );
        write(
            &self.bin.join("cargo"),
            &format!(
                "#!/bin/bash\nprintf '%s|PWD=%s\\n' \"$*\" \"$PWD\" >>'{calls}'\n\
                 [[ $1 == tree ]] && exec cat '{tree}'\n\
                 [[ $1 == metadata ]] && exec cat '{metadata}'\nexit 101\n",
                calls = self.artifacts.path("cargo-calls").display(),
                tree = self.artifacts.path("answers/tree").display(),
                metadata = self.artifacts.path("answers/metadata.json").display(),
            ),
            0o755,
        );
    }

    /// A fallback of the repository's (`data/licenses/<kind>/<entry>/`) of `files`.
    fn fallback(&self, kind: &str, entry: &str, files: &[(&str, &str)]) {
        for (path, text) in files {
            write(
                &self
                    .root
                    .join("data/licenses")
                    .join(kind)
                    .join(entry)
                    .join(path),
                text,
                0o644,
            );
        }
    }

    /// The review of the license files the crate `entry` keeps below its root
    /// (`data/licenses/crates/<entry>/EXTRA.tsv`): its `rows` after a comment.
    fn extra(&self, entry: &str, rows: &[&str]) {
        let text = format!("# {entry}: a test's review.\n{}\n", rows.join("\n"));
        self.fallback("crates", entry, &[("EXTRA.tsv", &text)]);
    }

    fn out(&self) -> PathBuf {
        self.artifacts.path("out")
    }

    /// The include directory of the test's SPA headers.
    fn spa_include(&self) -> PathBuf {
        self.artifacts.path("spa-include")
    }

    /// The script into `out` (removed first) under the umask 077, from the artifacts (not
    /// the repository), the stand-ins first in `PATH`, with the variables `vars`.
    fn run(&self, vars: &[(&str, &OsStr)]) -> Output {
        self.lay_out();
        let _ = fs::remove_dir_all(self.out());
        let _ = fs::remove_file(self.artifacts.path("cargo-calls"));
        let _ = fs::remove_file(self.artifacts.path("pkg-config-calls"));
        self.run_script(
            &[
                self.root.as_os_str(),
                self.nuget.as_os_str(),
                self.out().as_os_str(),
            ],
            vars,
        )
    }

    fn run_script(&self, args: &[&OsStr], vars: &[(&str, &OsStr)]) -> Output {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![self.bin.clone()];
        paths.extend(std::env::split_paths(&path));
        let out = fixture_command("bash", &[])
            .arg("-c")
            .arg("umask 077 && exec \"$@\"")
            .arg("bash")
            .arg(workspace().join(SCRIPT))
            .args(args)
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("HOME", self.artifacts.path("home"))
            .envs(vars.iter().copied())
            .current_dir(self.artifacts.dir())
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("cannot run {SCRIPT}: {e}"));
        self.artifacts.write(
            "run.txt",
            format!(
                "{:?}\n{}\n{}",
                out.status,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        );
        out
    }

    /// Puts first in `PATH` a `program` that runs the system's one (which prints what it
    /// prints) and then fails (1) when its arguments (as `$*`, one line) or `$PWD` hold the
    /// text of the variable `var`: as a `find` fails on a directory it cannot read part of
    /// (`chmod` would not do it for a test run as root). With `var` unset or empty it is the
    /// system's.
    fn failing(&self, program: &str, var: &str) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let real = std::env::split_paths(&path)
            .map(|dir| dir.join(program))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| panic!("no {program} in PATH"));
        write(
            &self.bin.join(program),
            &format!(
                "#!/bin/bash\n'{}' \"$@\"\nstatus=$?\nmark=${{{var}-}}\n\
                 [[ -n $mark && ( \"$*\" == *\"$mark\"* || $PWD == *\"$mark\"* ) ]] && exit 1\n\
                 exit \"$status\"\n",
                real.display()
            ),
            0o755,
        );
    }

    fn bundle(&self, path: &str) -> PathBuf {
        self.out().join("bundle").join(path)
    }

    fn notes(&self, name: &str) -> Vec<String> {
        fs::read_to_string(self.artifacts.path(name))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// A file's mode and contents, or a directory's mode, or another kind of file.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Dir(u32),
    File(u32, Vec<u8>),
    Other,
}

/// Every path under `dir`, relative to it (links not followed).
fn nodes(dir: &Path) -> BTreeMap<String, Node> {
    fn walk(base: &Path, dir: &Path, into: &mut BTreeMap<String, Node>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let relative = path
                .strip_prefix(base)
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            let meta = fs::symlink_metadata(&path).unwrap();
            let mode = meta.permissions().mode() & 0o7777;
            if meta.file_type().is_symlink() {
                into.insert(relative, Node::Other);
            } else if meta.is_dir() {
                into.insert(relative, Node::Dir(mode));
                walk(base, &path, into);
            } else if meta.is_file() {
                into.insert(relative, Node::File(mode, fs::read(&path).unwrap()));
            } else {
                into.insert(relative, Node::Other);
            }
        }
    }
    let mut out = BTreeMap::new();
    if dir.exists() {
        walk(dir, dir, &mut out);
    }
    out
}

/// The files under `dir`, relative to it.
fn files(dir: &Path) -> Vec<String> {
    nodes(dir)
        .into_iter()
        .filter(|(_, node)| matches!(node, Node::File(..)))
        .map(|(path, _)| path)
        .collect()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// The script failed (1) and said each of `said` on its standard error.
fn assert_fails_saying(out: &Output, said: &[&str]) {
    let text = stderr(out);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    for part in said {
        assert!(text.contains(part), "not said: {part}\n{text}");
    }
}

fn assert_passes(out: &Output) {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
}

/// Of one package of each kind, the bundle holds: `crates/<name>-<version>/` with the
/// crate's license file as published (byte for byte) and its `Cargo-license.txt` (the
/// manifest's license, authors, repository and source); `nuget/<id>-<version>/` with the
/// nuspec whole and the package's root notice; `rust-std/` with rustup's notices of the
/// standard library; `kokewm/` with kokeWM's own notices as their index names them and the
/// holders of the SPA headers that pkg-config names (`pipewire-spa-holders.txt`); and an
/// index `README.txt`. Beside it, `license-expressions.txt` and `license-symbols.txt`. The
/// workspace members (the products) are not in it. Every directory is 0755 and every file
/// 0644 under the umask 077, also of a source with exec bits, and no generated file names a
/// path of the host's. cargo is asked offline, from the repository, and pkg-config for
/// libspa-0.2's include directory.
#[test]
fn the_bundle_holds_each_kind_of_notice_with_its_modes() {
    let mut world = World::new("license_bundle_layout");
    world.packages[2] =
        Package::registry("some-crate", "1.0.0", "MIT OR Apache-2.0").with_files(&[
            ("LICENSE-MIT", MIT_TEXT, 0o755),
            ("README.md", "no\n", 0o644),
        ]);
    world.nuget_packages = vec![
        NugetPackage::new("Test.Package", "1.0.0", "BSD-3-Clause").with_files(&[
            ("LICENSE.txt", "BSD text\n", 0o755),
            ("ThirdPartyNotices.rtf", "{\\rtf notices}\n", 0o755),
            ("lib/net8.0/Test.Package.dll", "dll", 0o644),
        ]),
    ];

    let out = world.run(&[]);

    assert_passes(&out);
    let index = kokewm_index();
    let mut expected = vec![
        "README.txt".to_owned(),
        "crates/some-crate-1.0.0/Cargo-license.txt".to_owned(),
        "crates/some-crate-1.0.0/LICENSE-MIT".to_owned(),
        "nuget/Test.Package-1.0.0/LICENSE.txt".to_owned(),
        "nuget/Test.Package-1.0.0/ThirdPartyNotices.rtf".to_owned(),
        "nuget/Test.Package-1.0.0/test.package.nuspec".to_owned(),
        "rust-std/COPYRIGHT-library.html".to_owned(),
        "rust-std/licenses/MIT.txt".to_owned(),
        "rust-std/licenses/Unicode-3.0.txt".to_owned(),
        SPA_HOLDERS.to_owned(),
    ];
    expected.extend(index.iter().map(|(name, _, _)| format!("kokewm/{name}")));
    expected.sort();
    assert_eq!(files(&world.out().join("bundle")), expected);
    assert_eq!(
        files(&world.out()),
        [
            "license-expressions.txt".to_owned(),
            "license-symbols.txt".to_owned()
        ]
        .into_iter()
        .chain(expected.iter().map(|f| format!("bundle/{f}")))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
    );
    for (path, node) in nodes(&world.out()) {
        match node {
            Node::Dir(0o755) | Node::File(0o644, _) => {}
            other => panic!("{path}: {other:?}"),
        }
    }
    let registry = world.artifacts.path("registry/some-crate-1.0.0-2");
    assert_eq!(
        fs::read(world.bundle("crates/some-crate-1.0.0/LICENSE-MIT")).unwrap(),
        fs::read(registry.join("LICENSE-MIT")).unwrap()
    );
    let package = world.nuget.join("test.package/1.0.0");
    for file in [
        "test.package.nuspec",
        "LICENSE.txt",
        "ThirdPartyNotices.rtf",
    ] {
        assert_eq!(
            fs::read(world.bundle(&format!("nuget/Test.Package-1.0.0/{file}"))).unwrap(),
            fs::read(package.join(file)).unwrap(),
            "{file}"
        );
    }
    assert_eq!(
        fs::read(world.bundle("rust-std/COPYRIGHT-library.html")).unwrap(),
        fs::read(world.sysroot.join("share/doc/rust/COPYRIGHT-library.html")).unwrap()
    );
    for (name, source, _) in &index {
        assert_eq!(
            fs::read(world.bundle(&format!("kokewm/{name}"))).unwrap(),
            fs::read(workspace().join(source)).unwrap(),
            "{name}"
        );
    }
    assert_eq!(
        read(&world.bundle("crates/some-crate-1.0.0/Cargo-license.txt")),
        "name: some-crate\nversion: 1.0.0\nlicense: MIT OR Apache-2.0\nlicense-file: -\n\
         authors: A. Author <a@example.org>, B. Author\nrepository: https://example.org/some-crate\n\
         source: registry+https://github.com/rust-lang/crates.io-index\n"
    );
    let readme = read(&world.bundle("README.txt"));
    for line in [
        "  crates/some-crate-1.0.0  MIT OR Apache-2.0",
        "  nuget/Test.Package-1.0.0  BSD-3-Clause",
        &format!("  rust-std  {RUSTC_VERSION}, rustup's layout"),
    ] {
        assert!(readme.lines().any(|l| l == line), "{line}\n{readme}");
    }
    for (name, _, expression) in &index {
        let start = format!("  kokewm/{name}  {expression}  ");
        assert!(
            readme.lines().any(|l| l.starts_with(&start)),
            "{start}\n{readme}"
        );
    }
    let start = format!("  {SPA_HOLDERS}  MIT  ");
    assert!(
        readme.lines().any(|l| l.starts_with(&start)),
        "{start}\n{readme}"
    );
    assert!(
        readme.contains(&format!("kokeWM's own ({}):", index.len() + 1)),
        "{readme}"
    );
    let head = readme[..readme.find("\nCrates (").unwrap()]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        head.contains(
            "kokeWM's GPL-licensed code carries one additional permission under section 7 of \
             the GNU GPL version 3, for policies and shaders that interface with kokeWM only \
             through its MIT side for policy authors: kokewm/kokeWM-policy-exception.txt \
             states it and its terms."
        ),
        "the README does not name the section 7 permission: {head}"
    );
    assert!(
        head.contains(
            "kokewm/ kokeWM's own license texts of LICENSES/ (policy-MIT.txt, \
             kokeWM-policy-exception.txt), the notices of code kokeWM ported or carries in its \
             own files, the holders of PipeWire's SPA headers"
        ),
        "the README's kokewm/ legend does not name kokeWM's own license texts: {head}"
    );
    assert!(
        head.contains(
            "and the text of the GNU LGPL version 2.1 of KDE's server-decoration protocol, \
             from which wayland-protocols-misc generates code kokewm carries \
             (kde-server-decoration.txt; the protocol's holder is in that crate's \
             PROTOCOL-COPYRIGHT.txt)"
        ),
        "the README's kokewm/ legend does not name the LGPL text of KDE's server-decoration \
         protocol: {head}"
    );
    for member in ["kokewm", "kokectl"] {
        let listed = format!("  crates/{member}-");
        assert!(!readme.contains(&listed), "{member} is listed: {readme}");
    }
    let host = [
        world.artifacts.dir().to_str().unwrap().to_owned(),
        "/home/".to_owned(),
    ];
    for generated in [
        world.bundle("README.txt"),
        world.bundle("crates/some-crate-1.0.0/Cargo-license.txt"),
        world.bundle(SPA_HOLDERS),
        world.out().join("license-expressions.txt"),
        world.out().join("license-symbols.txt"),
    ] {
        let text = read(&generated);
        for path in &host {
            assert!(
                !text.contains(path.as_str()),
                "{}: {text}",
                generated.display()
            );
        }
    }
    let root = world.root.display();
    assert_eq!(
        world.notes("cargo-calls"),
        [
            format!("{METADATA_CALL}|PWD={root}"),
            format!("{TREE_CALL}|PWD={root}")
        ]
    );
    assert_eq!(world.notes("rustc-calls"), ["--print sysroot", "--version"]);
    assert_eq!(world.notes("pkg-config-calls"), [SPA_CALL]);
}

/// The script's arguments: three (2 otherwise), and OUT a directory that is empty or not
/// there yet (2 for one that holds anything, which it leaves as it is).
#[test]
fn the_bundle_takes_an_empty_output_directory() {
    let world = World::new("license_bundle_arguments");
    world.lay_out();
    let out = world.out();
    fs::create_dir_all(&out).unwrap();
    write(&out.join("left.txt"), "a former bundle\n", 0o644);
    let root = world.root.as_os_str();
    let nuget = world.nuget.as_os_str();
    for args in [
        vec![],
        vec![root, nuget],
        vec![root, nuget, out.as_os_str(), out.as_os_str()],
        vec![root, nuget, out.as_os_str()],
    ] {
        let done = world.run_script(&args, &[]);
        assert_eq!(done.status.code(), Some(2), "{args:?}: {done:?}");
    }
    assert_eq!(files(&out), ["left.txt"]);

    fs::remove_file(out.join("left.txt")).unwrap();
    assert_passes(&world.run_script(&[root, nuget, out.as_os_str()], &[]));
}

/// Without jq the script fails (1), naming it, before it asks cargo anything.
#[test]
fn without_jq_the_bundle_fails_naming_it() {
    let world = World::new("license_bundle_jq");
    world.lay_out();
    let tools = world.artifacts.path("tools");
    fs::create_dir_all(&tools).unwrap();
    for tool in ["cargo", "rustc"] {
        symlink(world.bin.join(tool), tools.join(tool)).unwrap();
    }

    let out = fixture_command("/usr/bin/bash", &[])
        .arg(workspace().join(SCRIPT))
        .args([&world.root, &world.nuget, &world.out()])
        .env("PATH", &tools)
        .stdin(Stdio::null())
        .output()
        .unwrap();

    assert_fails_saying(&out, &["jq"]);
    assert!(world.notes("cargo-calls").is_empty());
}

/// The crates are cargo tree's (the real cargo's, on a workspace of path crates offline):
/// those the products reach over normal and build edges, through a workspace member too, on
/// x86_64-unknown-linux-gnu, so a proc-macro and a build-dependency and what each reaches
/// too; not the members themselves, nor a dev-dependency, nor a dependency of another
/// platform's.
#[test]
fn the_crates_are_the_normal_and_build_closure_of_the_products_without_the_workspace() {
    let world = World::new("license_bundle_real_cargo");
    world.lay_out();
    let root = &world.root;
    let vendored = |name: &str, extra: &str, deps: &[&str]| {
        let dir = root.join("vendor").join(name);
        let deps: String = deps
            .iter()
            .map(|d| format!("{d} = {{ path = \"../{d}\" }}\n"))
            .collect();
        write(
            &dir.join("Cargo.toml"),
            &format!(
                "[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\
                 license = \"MIT\"\n{extra}\n[dependencies]\n{deps}\n[workspace]\n"
            ),
            0o644,
        );
        write(&dir.join("src/lib.rs"), "", 0o644);
        write(&dir.join("LICENSE"), &format!("{name}'s license\n"), 0o644);
    };
    for name in [
        "plain",
        "shared",
        "via-member",
        "dev-only",
        "build-child",
        "macro-child",
        "windows-only",
    ] {
        vendored(name, "", &[]);
    }
    vendored("build-only", "", &["build-child"]);
    vendored("macro", "[lib]\nproc-macro = true\n", &["macro-child"]);
    let member = |name: &str, tables: &str| {
        let dir = root.join("crates").join(name);
        write(
            &dir.join("Cargo.toml"),
            &format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\
                 license = \"GPL-3.0-or-later\"\n\n{tables}"
            ),
            0o644,
        );
        write(&dir.join("src/lib.rs"), "", 0o644);
    };
    member(
        "kokewm",
        "[dependencies]\nplain = { path = \"../../vendor/plain\" }\n\
         macro = { path = \"../../vendor/macro\" }\nkoke-mid = { path = \"../koke-mid\" }\n\n\
         [dev-dependencies]\ndev-only = { path = \"../../vendor/dev-only\" }\n\n\
         [build-dependencies]\nbuild-only = { path = \"../../vendor/build-only\" }\n\n\
         [target.'cfg(windows)'.dependencies]\nwindows-only = { path = \"../../vendor/windows-only\" }\n",
    );
    member(
        "kokectl",
        "[dependencies]\nshared = { path = \"../../vendor/shared\" }\n",
    );
    member(
        "koke-mid",
        "[dependencies]\nvia-member = { path = \"../../vendor/via-member\" }\n\
         shared = { path = \"../../vendor/shared\" }\n",
    );
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/kokewm\", \"crates/kokectl\", \"crates/koke-mid\"]\n\
         resolver = \"3\"\nexclude = [\"vendor\"]\n",
        0o644,
    );
    // The real cargo and rustc: the stand-ins out of PATH, the toolchain the test runs under.
    fs::remove_file(world.bin.join("cargo")).unwrap();
    fs::remove_file(world.bin.join("rustc")).unwrap();
    let kept: Vec<(&str, std::ffi::OsString)> =
        ["HOME", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN"]
            .into_iter()
            .filter_map(|key| std::env::var_os(key).map(|value| (key, value)))
            .collect();
    let lock = fixture_command("cargo", &[])
        .args(["generate-lockfile", "--offline"])
        .envs(kept.iter().map(|(k, v)| (*k, v)))
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(lock.status.success(), "{lock:?}");
    let _ = fs::remove_dir_all(world.out());

    let vars: Vec<(&str, &OsStr)> = kept.iter().map(|(k, v)| (*k, v.as_os_str())).collect();
    let out = world.run_script(
        &[
            world.root.as_os_str(),
            world.nuget.as_os_str(),
            world.out().as_os_str(),
        ],
        &vars,
    );

    assert_passes(&out);
    let crates: Vec<String> = fs::read_dir(world.bundle("crates"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(
        crates,
        [
            "build-child-1.0.0",
            "build-only-1.0.0",
            "macro-1.0.0",
            "macro-child-1.0.0",
            "plain-1.0.0",
            "shared-1.0.0",
            "via-member-1.0.0"
        ]
    );
    assert_eq!(
        read(&world.bundle("crates/plain-1.0.0/LICENSE")),
        "plain's license\n"
    );
    assert!(
        read(&world.bundle("crates/plain-1.0.0/Cargo-license.txt"))
            .lines()
            .any(|l| l == "source: path (vendor/plain)"),
        "{}",
        read(&world.bundle("crates/plain-1.0.0/Cargo-license.txt"))
    );
}

/// The license files of a crate are those of its root, whatever their case (LICENSE*,
/// LICENCE*, COPYING*, COPYRIGHT*, NOTICE*, UNLICENSE*, AUTHORS*, THIRD-PARTY* and
/// THIRD_PARTY*), a name with a space and a link to a file too (copied as a file), and the
/// file its manifest's `license_file` names, also below the root (kept at its path, with no
/// review). Nothing else: no README; a license file below the root only as its review takes
/// it (the next test).
#[test]
fn license_files_are_found_in_any_case_and_where_the_manifest_points() {
    let mut world = World::new("license_bundle_patterns");
    world
        .packages
        .push(Package::registry("many", "1.0.0", "MIT").with_files(&[
            ("LICENSE-MIT", "mit\n", 0o644),
            ("license.md", "md\n", 0o644),
            ("Licence", "british\n", 0o644),
            ("Copying", "copying\n", 0o644),
            ("COPYRIGHT", "copyright\n", 0o644),
            ("notice.txt", "notice\n", 0o644),
            ("UNLICENSE", "unlicense\n", 0o644),
            ("AUTHORS", "authors\n", 0o644),
            ("THIRD-PARTY-NOTICES", "third\n", 0o644),
            ("third_party_licenses.txt", "third\n", 0o644),
            ("LICENSE copy.txt", "spaced\n", 0o644),
            ("COPYING.link", "-> LICENSE-MIT", 0o644),
            ("README.md", "readme\n", 0o644),
            ("src/LICENSE", "below\n", 0o644),
            ("licenses-dir/LICENSE", "below\n", 0o644),
        ]));
    world.extra(
        "many-1.0.0",
        &[
            "take\tsrc/LICENSE\tMIT\tWhat src/ holds.",
            "skip\tlicenses-dir/LICENSE\t-\tNot built.",
        ],
    );
    world.packages.push(
        Package::registry("pointed", "2.0.0", "LicenseRef-Terms")
            .with_license(None)
            .with_license_file("legal/LICENSE.terms")
            .with_files(&[
                ("legal/LICENSE.terms", "terms\n", 0o644),
                ("README.md", "r\n", 0o644),
            ]),
    );

    let out = world.run(&[]);

    assert_passes(&out);
    let many = world.bundle("crates/many-1.0.0");
    assert_eq!(
        files(&many),
        [
            "AUTHORS",
            "COPYING.link",
            "COPYRIGHT",
            "Cargo-license.txt",
            "Copying",
            "LICENSE copy.txt",
            "LICENSE-MIT",
            "Licence",
            "THIRD-PARTY-NOTICES",
            "UNLICENSE",
            "license.md",
            "notice.txt",
            "src/LICENSE",
            "third_party_licenses.txt",
        ]
    );
    assert_eq!(read(&many.join("COPYING.link")), "mit\n");
    assert_eq!(
        files(&world.bundle("crates/pointed-2.0.0")),
        ["Cargo-license.txt", "legal/LICENSE.terms"]
    );
    assert!(
        read(&world.bundle("crates/pointed-2.0.0/Cargo-license.txt"))
            .lines()
            .any(|l| l == "license-file: legal/LICENSE.terms")
    );
}

/// A license file a crate keeps below its root (a name of the root's kinds, or a file in a
/// directory named `LICENSE*` or `LICENCE*`, as `LICENSES/`; not a source file in a
/// directory such as `third_party/` or `notices/`) fails the bundle, named, unless the crate's
/// review, `data/licenses/crates/<name>-<version>/EXTRA.tsv`, takes or skips it (lines of
/// four fields between tabs: `take` or `skip`, the path in the crate, its license (`-` when
/// skipped), why). A file taken is copied at its path beside the crate's own and listed with
/// its license in the index and in `license-expressions.txt`; one skipped is not copied. The
/// review is no fallback (the crate's root files stay its license) and is not copied. A
/// review that names what the crate does not hold, a line of another form, a license that is
/// not an expression, or a review of a crate the bundle does not hold fails, named.
#[test]
fn license_files_below_a_crates_root_follow_its_review() {
    let deep = || {
        Package::registry("deep", "1.0.0", "MIT").with_files(&[
            ("LICENSE", MIT_TEXT, 0o644),
            ("src/tables/LICENSE-UNICODE", "unicode\n", 0o644),
            ("tests/fonts/LICENSE.txt", "fonts\n", 0o644),
            ("LICENSES/Apache-2.0.txt", "apache\n", 0o644),
            ("src/lib.rs", "", 0o644),
            ("src/third_party/vendored.rs", "", 0o644),
            ("notices/table.rs", "", 0o644),
        ])
    };
    let rows = [
        "take\tsrc/tables/LICENSE-UNICODE\tUnicode-DFS-2016\tThe tables' data.",
        "skip\ttests/fonts/LICENSE.txt\t-\tThe tests' fonts, not built.",
        "take\tLICENSES/Apache-2.0.txt\tApache-2.0\tA part's.",
    ];
    let mut world = World::new("license_bundle_below_root");
    world.packages.push(deep());

    let out = world.run(&[]);

    assert_fails_saying(
        &out,
        &[
            "crates/deep-1.0.0",
            "src/tables/LICENSE-UNICODE",
            "tests/fonts/LICENSE.txt",
            "LICENSES/Apache-2.0.txt",
            "data/licenses/crates/deep-1.0.0/EXTRA.tsv",
        ],
    );
    let said = stderr(&out);
    assert!(
        !said.contains("vendored.rs") && !said.contains("table.rs"),
        "a source file in a directory named like a notice is no license file\n{said}"
    );

    world.extra("deep-1.0.0", &rows);
    let out = world.run(&[]);
    assert_passes(&out);
    assert_eq!(
        files(&world.bundle("crates/deep-1.0.0")),
        [
            "Cargo-license.txt",
            "LICENSE",
            "LICENSES/Apache-2.0.txt",
            "src/tables/LICENSE-UNICODE",
        ]
    );
    let expressions = read(&world.out().join("license-expressions.txt"));
    for line in [
        "crates/deep-1.0.0\tMIT",
        "crates/deep-1.0.0/src/tables/LICENSE-UNICODE\tUnicode-DFS-2016",
        "crates/deep-1.0.0/LICENSES/Apache-2.0.txt\tApache-2.0",
    ] {
        assert!(
            expressions.lines().any(|l| l == line),
            "{line}\n{expressions}"
        );
    }
    let symbols = read(&world.out().join("license-symbols.txt"));
    assert!(
        symbols.lines().any(|l| l == "Unicode-DFS-2016"),
        "{symbols}"
    );
    let readme = read(&world.bundle("README.txt"));
    for line in [
        "  crates/deep-1.0.0  MIT",
        "    src/tables/LICENSE-UNICODE  Unicode-DFS-2016",
    ] {
        assert!(readme.lines().any(|l| l == line), "{line}\n{readme}");
    }
    assert!(!readme.contains("tests/fonts"), "{readme}");

    let mut wrong = Vec::new();
    for (case, extra, said) in [
        (
            "gone",
            "take\tsrc/gone/LICENSE\tMIT\tWhat it held.",
            "src/gone/LICENSE",
        ),
        ("not-below", "take\tLICENSE\tMIT\tThe root's.", "EXTRA.tsv"),
        ("form", "keep\tsrc/lib.rs\tMIT\tA word.", "EXTRA.tsv line 5"),
        ("three", "take\tsrc/lib.rs\tMIT", "EXTRA.tsv line 5"),
        (
            "license",
            "take\tsrc/lib.rs\tMIT OR\tA license cut short.",
            "MIT OR",
        ),
    ] {
        let mut world = World::new(&format!("license_bundle_below_root_{case}"));
        world.packages.push(deep());
        let mut lines = rows.to_vec();
        lines.push(extra);
        world.extra("deep-1.0.0", &lines);

        let out = world.run(&[]);

        if out.status.code() != Some(1) || !stderr(&out).contains(said) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    let world = World::new("license_bundle_below_root_ghost");
    world.extra("ghost-1.0.0", &["skip\tsrc/LICENSE\t-\tA crate gone."]);
    let out = world.run(&[]);
    if out.status.code() != Some(1)
        || !stderr(&out).contains("data/licenses/crates/ghost-1.0.0/EXTRA.tsv")
    {
        wrong.push(format!("ghost: {out:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The `<copyright>` blocks of a crate's XML files (as Wayland's protocol definitions hold
/// them) go into a `PROTOCOL-COPYRIGHT.txt` the bundle writes beside the crate's own files:
/// after a paragraph that says what it is, a heading `==> PATH <==` for each file that holds
/// a block (its path in the crate, a space kept; in the order of `LC_ALL=C`), then each
/// block's text as the file holds it, but for its tags (and the markers of a CDATA section
/// right inside them), the text that shares a tag's line set apart (a line of its own, or
/// none when it is only spaces), and the common indentation of its other lines; entities are
/// left as written, a line of spaces is empty, CRLF is read as LF, and a line `--` parts two
/// blocks of one file. The XML files are found by name in any case, also through links to
/// directories and to files (at their paths in the crate). An XML file without a block (or
/// with a self-closing `<copyright />` alone) adds nothing, and a crate without one has no
/// such file. Its license is recorded as NOASSERTION, under its crate in the index ("1 XML
/// file" or "N XML files"). A file with a `<copyright>` that is not closed, a `</copyright>`
/// that was not opened or one block in another, a file awk cannot read through, and a crate
/// whose directory in the bundle already holds a `PROTOCOL-COPYRIGHT.txt` (its
/// `license_file`), fail the bundle, named.
#[test]
fn a_crates_xml_copyright_blocks_are_gathered_into_its_protocol_notice() {
    fn protocols(extra: &[(&str, &str, u32)]) -> Package {
        let mut files = vec![
            ("LICENSE", MIT_TEXT, 0o644),
            (
                "protocols/two blocks.xml",
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<protocol name=\"two\">\n  \
                 <copyright>\n    Copyright © 2008 First Holder\n    Copyright © 2010 Second \
                 Holder &amp; Co.\n  \n    Permission is granted, as a test's text.\n      An \
                 indented line keeps its own indentation.\n  </copyright>\n  \
                 <copyright>Copyright 2020 Third Holder</copyright>\n  <interface \
                 name=\"two_one\" version=\"1\"/>\n</protocol>\n",
                0o644,
            ),
            (
                "crlf.xml",
                "<protocol name=\"crlf\">\r\n  <copyright>\r\n    Copyright 2019 CRLF \
                 Holder\r\n\r\n    Its terms.\r\n  </copyright>\r\n</protocol>\r\n",
                0o644,
            ),
            (
                "cdata.xml",
                "<protocol name=\"cdata\">\n  <copyright><![CDATA[\n    Copyright 2015 CDATA \
                 Holder\n\n    Its terms, in a CDATA section.\n  ]]></copyright>\n</protocol>\n",
                0o644,
            ),
            (
                "tag-line.xml",
                "<protocol name=\"tag_line\">\n  <copyright>Copyright 2021 Tag Line Holder\n    \
                 and the lines after it,\n      one indented.\n  </copyright>\n</protocol>\n",
                0o644,
            ),
            (
                "plain.xml",
                "<protocol name=\"plain\">\n  <interface name=\"plain\" version=\"1\"/>\n\
                 </protocol>\n",
                0o644,
            ),
        ];
        files.extend_from_slice(extra);
        Package::registry("protocols", "1.0.0", "MIT").with_files(&files)
    }
    let mut world = World::new("license_bundle_protocol_notices");
    world.packages.push(protocols(&[]));

    let out = world.run(&[]);

    assert_passes(&out);
    let dir = world.bundle("crates/protocols-1.0.0");
    assert_eq!(
        files(&dir),
        ["Cargo-license.txt", "LICENSE", "PROTOCOL-COPYRIGHT.txt"]
    );
    assert_eq!(
        files(&world.bundle("crates/some-crate-1.0.0")),
        ["Cargo-license.txt", "LICENSE"]
    );
    let text = read(&dir.join("PROTOCOL-COPYRIGHT.txt"));
    let (head, body) = text
        .split_once("\n\n==> ")
        .unwrap_or_else(|| panic!("no heading: {text}"));
    assert!(
        head.contains("protocols 1.0.0") && head.contains("<copyright>"),
        "{head}"
    );
    assert_eq!(
        format!("==> {body}"),
        "==> cdata.xml <==\n\nCopyright 2015 CDATA Holder\n\nIts terms, in a CDATA section.\n\n\
         ==> crlf.xml <==\n\nCopyright 2019 CRLF Holder\n\nIts terms.\n\n\
         ==> protocols/two blocks.xml <==\n\nCopyright © 2008 First Holder\nCopyright © 2010 \
         Second Holder &amp; Co.\n\nPermission is granted, as a test's text.\n  An indented line \
         keeps its own indentation.\n\n--\n\nCopyright 2020 Third Holder\n\n\
         ==> tag-line.xml <==\n\nCopyright 2021 Tag Line Holder\nand the lines after it,\n  one \
         indented.\n"
    );
    assert!(
        matches!(
            nodes(&dir).get("PROTOCOL-COPYRIGHT.txt"),
            Some(Node::File(0o644, _))
        ),
        "{:?}",
        nodes(&dir)
    );
    let expressions = read(&world.out().join("license-expressions.txt"));
    assert!(
        expressions.lines().any(|l| l
            == "crates/protocols-1.0.0/PROTOCOL-COPYRIGHT.txt (protocol notices)\tNOASSERTION"),
        "{expressions}"
    );
    let readme = read(&world.bundle("README.txt"));
    let crate_line = readme
        .lines()
        .position(|l| l == "  crates/protocols-1.0.0  MIT")
        .unwrap_or_else(|| panic!("{readme}"));
    assert_eq!(
        readme.lines().nth(crate_line + 1),
        Some("    PROTOCOL-COPYRIGHT.txt  NOASSERTION  (the <copyright> blocks of 4 XML files)"),
        "{readme}"
    );

    // A file reached through a link to a directory or to a file, and one named in upper
    // case, are read at their paths in the crate; a self-closing <copyright /> holds no
    // block; the index says "1 XML file" of a crate of one.
    let mut world = World::new("license_bundle_protocol_notices_linked");
    let elsewhere = world.artifacts.path("elsewhere");
    let block = |holder: &str| {
        format!("<protocol>\n  <copyright>\n    Copyright {holder}\n  </copyright>\n</protocol>\n")
    };
    write(
        &elsewhere.join("dir/inner.xml"),
        &block("2001 Linked Directory Holder"),
        0o644,
    );
    write(
        &elsewhere.join("file.xml"),
        &block("2002 Linked File Holder"),
        0o644,
    );
    let dir_link = format!("-> {}", elsewhere.join("dir").display());
    let file_link = format!("-> {}", elsewhere.join("file.xml").display());
    let upper = block("2003 Upper Case Holder");
    let one = block("2004 One Holder");
    world.packages.extend([
        Package::registry("linked", "1.0.0", "MIT").with_files(&[
            ("LICENSE", MIT_TEXT, 0o644),
            ("protocols/dir", &dir_link, 0o644),
            ("protocols/file.xml", &file_link, 0o644),
            ("protocols/UPPER.XML", &upper, 0o644),
            (
                "self-closing.xml",
                "<protocol>\n  <copyright />\n</protocol>\n",
                0o644,
            ),
        ]),
        Package::registry("one", "1.0.0", "MIT")
            .with_files(&[("LICENSE", MIT_TEXT, 0o644), ("one.xml", &one, 0o644)]),
    ]);

    let out = world.run(&[]);

    assert_passes(&out);
    let text = read(&world.bundle("crates/linked-1.0.0/PROTOCOL-COPYRIGHT.txt"));
    let (_, body) = text
        .split_once("\n\n==> ")
        .unwrap_or_else(|| panic!("no heading: {text}"));
    assert_eq!(
        format!("==> {body}"),
        "==> protocols/UPPER.XML <==\n\nCopyright 2003 Upper Case Holder\n\n\
         ==> protocols/dir/inner.xml <==\n\nCopyright 2001 Linked Directory Holder\n\n\
         ==> protocols/file.xml <==\n\nCopyright 2002 Linked File Holder\n"
    );
    let readme = read(&world.bundle("README.txt"));
    for (entry, count) in [("linked-1.0.0", "3 XML files"), ("one-1.0.0", "1 XML file")] {
        let crate_line = readme
            .lines()
            .position(|l| l == format!("  crates/{entry}  MIT"))
            .unwrap_or_else(|| panic!("{entry}: {readme}"));
        assert_eq!(
            readme.lines().nth(crate_line + 1),
            Some(
                format!(
                    "    PROTOCOL-COPYRIGHT.txt  NOASSERTION  (the <copyright> blocks of {count})"
                )
                .as_str()
            ),
            "{readme}"
        );
    }

    let mut wrong = Vec::new();
    for (case, extra, said) in [
        (
            "unclosed",
            vec![(
                "broken.xml",
                "<protocol>\n  <copyright>\n    Copyright 2000 Cut Short\n</protocol>\n",
                0o644,
            )],
            "crates/protocols-1.0.0: broken.xml: ",
        ),
        (
            "unopened",
            vec![(
                "stray.xml",
                "<protocol>\n  </copyright>\n</protocol>\n",
                0o644,
            )],
            "crates/protocols-1.0.0: stray.xml: ",
        ),
        (
            "nested",
            vec![(
                "nested.xml",
                "<copyright>\n  <copyright>Copyright 2000 Inner</copyright>\n</copyright>\n",
                0o644,
            )],
            "crates/protocols-1.0.0: nested.xml: ",
        ),
        (
            "own",
            vec![("PROTOCOL-COPYRIGHT.txt", "the crate's own\n", 0o644)],
            "crates/protocols-1.0.0: PROTOCOL-COPYRIGHT.txt",
        ),
        (
            "unread",
            vec![],
            "crates/protocols-1.0.0: cannot read cdata.xml",
        ),
    ] {
        let mut world = World::new(&format!("license_bundle_protocol_notices_{case}"));
        let mut package = protocols(&extra);
        if case == "own" {
            package = package.with_license_file("PROTOCOL-COPYRIGHT.txt");
        }
        world.packages.push(package);
        // An awk that fails after it has read its file (its program names CDATA), as on a
        // read error part way.
        world.failing("awk", "AWK_FAILS_ON");
        let mark = if case == "unread" { "CDATA" } else { "" };

        let out = world.run(&[("AWK_FAILS_ON", OsStr::new(mark))]);

        if out.status.code() != Some(1) || !stderr(&out).contains(said) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A crate whose published files hold no license text (no LICEN[CS]E*, COPYING* or
/// UNLICENSE*, nor a `license_file`; an AUTHORS or a NOTICE alone is no license) fails the
/// bundle, named, unless the repository has its fallback, `data/licenses/crates/<name>-
/// <version>/`: then the crate's directory holds the fallback's files (its FALLBACK.txt that
/// says where the text comes from, and the text) besides what the crate ships, and the index
/// lists it among the fallbacks. A fallback without its FALLBACK.txt, with nothing beside it,
/// or whose FALLBACK.txt does not give the license of its texts (a `License:` line, recorded
/// in `license-expressions.txt`), fails.
#[test]
fn a_crate_without_a_license_file_needs_its_fallback() {
    let mut world = World::new("license_bundle_fallback");
    world.packages.push(
        Package::registry("bare", "1.0.0", "MIT")
            .with_files(&[("AUTHORS", "authors\n", 0o644), ("NOTICE", "n\n", 0o644)]),
    );

    let out = world.run(&[]);

    assert_fails_saying(
        &out,
        &["crates/bare-1.0.0", "data/licenses/crates/bare-1.0.0"],
    );

    world.fallback(
        "crates",
        "bare-1.0.0",
        &[("LICENSE-MIT.txt", "fallback mit\n")],
    );
    let out = world.run(&[]);
    assert_fails_saying(&out, &["data/licenses/crates/bare-1.0.0", "FALLBACK.txt"]);

    fs::remove_file(
        world
            .root
            .join("data/licenses/crates/bare-1.0.0/LICENSE-MIT.txt"),
    )
    .unwrap();
    let fallback_why = why("MIT");
    world.fallback("crates", "bare-1.0.0", &[("FALLBACK.txt", &fallback_why)]);
    let out = world.run(&[]);
    assert_fails_saying(&out, &["data/licenses/crates/bare-1.0.0"]);

    world.fallback(
        "crates",
        "bare-1.0.0",
        &[
            ("FALLBACK.txt", "why, with no license\n"),
            ("LICENSE-MIT.txt", "fallback mit\n"),
        ],
    );
    let out = world.run(&[]);
    assert_fails_saying(&out, &["data/licenses/crates/bare-1.0.0", "License:"]);

    world.fallback("crates", "bare-1.0.0", &[("FALLBACK.txt", &fallback_why)]);
    let out = world.run(&[]);
    assert_passes(&out);
    let expressions = read(&world.out().join("license-expressions.txt"));
    assert!(
        expressions
            .lines()
            .any(|l| l == "crates/bare-1.0.0 (fallback)\tMIT"),
        "{expressions}"
    );
    assert_eq!(
        files(&world.bundle("crates/bare-1.0.0")),
        [
            "AUTHORS",
            "Cargo-license.txt",
            "FALLBACK.txt",
            "LICENSE-MIT.txt",
            "NOTICE"
        ]
    );
    assert_eq!(
        read(&world.bundle("crates/bare-1.0.0/LICENSE-MIT.txt")),
        "fallback mit\n"
    );
    let readme = read(&world.bundle("README.txt"));
    assert!(
        readme
            .lines()
            .any(|l| l == "  crates/bare-1.0.0  MIT  (fallback)"),
        "{readme}"
    );
}

/// A text of a fallback may be a link to a file (here to a text kept beside the fallbacks):
/// the bundle holds the file it names, as it does a crate's linked license file. Anything
/// else in a fallback that is not a directory (a link that leads nowhere, a link to a
/// directory) fails the bundle, named, and so does anything in `data/licenses/kokewm/` that
/// its index does not name, a link too.
#[test]
fn a_fallbacks_linked_text_is_its_file_and_nothing_else_is_passed_over() {
    let mut world = World::new("license_bundle_fallback_links");
    world.packages.push(
        Package::registry("bare", "1.0.0", "MIT OR Apache-2.0")
            .with_files(&[("NOTICE", "n\n", 0o644)]),
    );
    world.fallback(
        "crates",
        "bare-1.0.0",
        &[
            ("FALLBACK.txt", &why("MIT OR Apache-2.0")),
            ("LICENSE-MIT", "fallback mit\n"),
        ],
    );
    let fallback = world.root.join("data/licenses/crates/bare-1.0.0");
    write(
        &world.root.join("data/licenses/shared/LICENSE-APACHE"),
        "shared apache\n",
        0o644,
    );
    symlink(
        "../../shared/LICENSE-APACHE",
        fallback.join("LICENSE-APACHE"),
    )
    .unwrap();

    let out = world.run(&[]);

    let mut wrong = Vec::new();
    let held = files(&world.bundle("crates/bare-1.0.0"));
    let linked = fs::read_to_string(world.bundle("crates/bare-1.0.0/LICENSE-APACHE"));
    if out.status.code() != Some(0)
        || held
            != [
                "Cargo-license.txt",
                "FALLBACK.txt",
                "LICENSE-APACHE",
                "LICENSE-MIT",
                "NOTICE",
            ]
        || linked.as_deref().ok() != Some("shared apache\n")
    {
        wrong.push(format!("linked: {held:?} {linked:?} {out:?}"));
    }
    for (case, link, target, said) in [
        (
            "nowhere",
            fallback.join("LICENSE-GONE"),
            "../../shared/gone",
            "data/licenses/crates/bare-1.0.0: LICENSE-GONE",
        ),
        (
            "directory",
            fallback.join("LICENSES"),
            "../../shared",
            "data/licenses/crates/bare-1.0.0: LICENSES",
        ),
        (
            "own",
            world.root.join("data/licenses/kokewm/extra.txt"),
            "wlroots.txt",
            "data/licenses/kokewm/extra.txt: not in",
        ),
    ] {
        symlink(target, &link).unwrap();

        let out = world.run(&[]);

        fs::remove_file(&link).unwrap();
        if out.status.code() != Some(1) || !stderr(&out).contains(said) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A fallback that no package takes fails the bundle, named: after a version bump (the
/// fallback's version is gone and the new version, without a license file, has none; both
/// are named) and when the package ships its own license file now, also when the directory
/// holds the crate's review (EXTRA.tsv) too. So does anything in `data/licenses/crates/` or
/// `data/licenses/nuget/` that is not a directory.
#[test]
fn a_fallback_no_package_takes_fails() {
    let mut world = World::new("license_bundle_stale_fallback");
    let fallback_why = why("MIT");
    world.fallback(
        "crates",
        "bare-1.0.0",
        &[
            ("FALLBACK.txt", &fallback_why),
            ("LICENSE-MIT.txt", "mit\n"),
        ],
    );
    world
        .packages
        .push(Package::registry("bare", "1.0.1", "MIT").with_files(&[("README.md", "r\n", 0o644)]));

    let out = world.run(&[]);

    assert_fails_saying(
        &out,
        &["crates/bare-1.0.1", "data/licenses/crates/bare-1.0.0"],
    );

    world.packages.pop();
    world
        .packages
        .push(Package::registry("bare", "1.0.0", "MIT"));
    let out = world.run(&[]);
    assert_fails_saying(&out, &["data/licenses/crates/bare-1.0.0"]);
    assert!(
        !stderr(&out).contains("license-bundle: crates/bare-1.0.0"),
        "{out:?}"
    );

    world.packages.pop();
    world
        .packages
        .push(Package::registry("bare", "1.0.0", "MIT").with_files(&[
            ("LICENSE", MIT_TEXT, 0o644),
            ("src/LICENSE", "below\n", 0o644),
        ]));
    world.extra("bare-1.0.0", &["skip\tsrc/LICENSE\t-\tNot built."]);
    let out = world.run(&[]);
    assert_fails_saying(
        &out,
        &[
            "data/licenses/crates/bare-1.0.0",
            "a fallback no package takes",
        ],
    );

    let mut wrong = Vec::new();
    for stray in [
        "data/licenses/crates/stray-1.0.0",
        "data/licenses/nuget/Stray.Package-1.0.0.txt",
    ] {
        let world = World::new("license_bundle_stray_fallback");
        write(&world.root.join(stray), "not a directory\n", 0o644);

        let out = world.run(&[]);

        if out.status.code() != Some(1) || !stderr(&out).contains(stray) {
            wrong.push(format!("{stray}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The bundle fails, naming the package, when it cannot place a line of cargo tree: a line
/// it cannot read, a name and version that cargo metadata lists twice (two sources) or not
/// at all.
#[test]
fn the_bundle_fails_on_a_crate_it_cannot_place() {
    let mut wrong = Vec::new();
    for (case, said) in [
        ("unreadable", "cannot read"),
        ("twice", "dup 1.0.0"),
        ("missing", "ghost 1.0.0"),
    ] {
        let mut world = World::new(&format!("license_bundle_place_{case}"));
        let mut tree: Vec<String> = world
            .packages
            .iter()
            .map(|p| p.tree_line(&world.root))
            .collect();
        match case {
            "unreadable" => tree.push("├── not a package line".to_owned()),
            "twice" => {
                world
                    .packages
                    .push(Package::registry("dup", "1.0.0", "MIT"));
                world.packages.push(
                    Package::registry("dup", "1.0.0", "MIT")
                        .with_source(Some("git+https://example.org/dup#0123")),
                );
                tree.push("dup v1.0.0".to_owned());
            }
            _ => tree.push("ghost v1.0.0".to_owned()),
        }
        world.tree = Some(tree);

        let out = world.run(&[]);

        if out.status.code() != Some(1) || !stderr(&out).contains(said) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The bundle fails when cargo tree's answer is not that of the products: no line at all,
/// one of the two products missing, or no crate but the workspace's members.
#[test]
fn the_bundle_fails_on_a_tree_without_the_products_or_their_crates() {
    let mut wrong = Vec::new();
    for (case, said) in [
        ("empty", "kokewm"),
        ("no-kokectl", "kokectl"),
        ("members-only", "no crate"),
    ] {
        let mut world = World::new(&format!("license_bundle_tree_{case}"));
        let lines = |packages: &[Package], root: &Path| -> Vec<String> {
            packages.iter().map(|p| p.tree_line(root)).collect()
        };
        world.tree = Some(match case {
            "empty" => Vec::new(),
            "no-kokectl" => lines(
                &[world.packages[0].clone(), world.packages[2].clone()],
                &world.root,
            ),
            _ => lines(&world.packages[..2], &world.root),
        });

        let out = world.run(&[]);

        if out.status.code() != Some(1) || !stderr(&out).contains(said) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The bundle fails (1), naming what it could not list, when a `find` that lists what it
/// copies or checks fails part way (as on a directory it cannot read part of): the license
/// files of a crate's root (one text listed of a crate whose OR has two is not enough), the
/// license files below it, its XML files (for their `<copyright>` blocks), a NuGet package's
/// root notices, the standard library's notices
/// (rustup's `licenses/` and Arch's `share/licenses/rust/`), a fallback's files, kokeWM's own
/// notices, the SPA headers, the repository's fallbacks and reviews, OUT when it checks that
/// OUT is empty,
/// and the bundle when it scans it last for what is neither a file nor a directory; and when
/// `env` fails as it lists the environment (for the variables that would have libspa-sys's
/// build read other SPA headers). The stand-ins print all that the system's `find` and `env`
/// print, and only then fail.
#[test]
fn the_bundle_fails_when_it_cannot_list_what_it_reads() {
    let mut world = World::new("license_bundle_unlisted");
    world
        .packages
        .push(Package::registry("deep", "1.0.0", "MIT").with_files(&[
            ("LICENSE", MIT_TEXT, 0o644),
            ("src/LICENSE-DATA", "data\n", 0o644),
        ]));
    world.extra("deep-1.0.0", &["take\tsrc/LICENSE-DATA\tMIT\tThe data's."]);
    world.packages.push(
        Package::registry("two", "1.0.0", "MIT OR Apache-2.0").with_files(&[
            ("LICENSE-MIT", MIT_TEXT, 0o644),
            ("LICENSE-APACHE", "Apache License\n", 0o644),
        ]),
    );
    world
        .packages
        .push(Package::registry("bare", "1.0.0", "MIT").with_files(&[]));
    world.fallback(
        "crates",
        "bare-1.0.0",
        &[("FALLBACK.txt", &why("MIT")), ("LICENSE-MIT.txt", "mit\n")],
    );
    world.failing("find", "FIND_FAILS_ON");
    world.failing("env", "ENV_FAILS_ON");
    assert_passes(&world.run(&[]));

    let mut wrong = Vec::new();
    for (case, mark, said) in [
        (
            "root",
            "-maxdepth 1 ( -iname licen[cs]e* -o -iname copying* -o -iname copyright*",
            "crates/two-1.0.0: cannot list its root license files",
        ),
        ("below", "-mindepth 2", "crates/deep-1.0.0: cannot list"),
        (
            "xml",
            "-iname *.xml",
            "crates/deep-1.0.0: cannot list its XML files",
        ),
        (
            "nuget",
            "thirdpartynotices*",
            "nuget/Test.Package-1.0.0: cannot list its root notices",
        ),
        (
            "rustup",
            "doc/rust/licenses -mindepth",
            "rust-std: cannot list",
        ),
        (
            "arch",
            "share/licenses/rust -mindepth",
            "rust-std: cannot list",
        ),
        (
            "fallback",
            "bare-1.0.0 ! -type d",
            "data/licenses/crates/bare-1.0.0: cannot list",
        ),
        (
            "own",
            "data/licenses/kokewm ! -type d",
            "data/licenses/kokewm: cannot list",
        ),
        (
            "spa",
            "-name *.h",
            "kokewm/pipewire-spa-holders.txt: cannot list the SPA headers",
        ),
        (
            "environment",
            "-0",
            "kokewm/pipewire-spa-holders.txt: cannot list the environment",
        ),
        (
            "fallbacks",
            "-maxdepth 1 -print0",
            "cannot list data/licenses/",
        ),
        ("out", "out -mindepth 1 -print -quit", "cannot read OUT"),
        ("scan", "! -type f -printf %P", "cannot scan"),
    ] {
        world.layout = if case == "arch" {
            Layout::Arch
        } else {
            Layout::Rustup
        };
        // The environment's listing is env's; every other one is a find.
        let var = if case == "environment" {
            "ENV_FAILS_ON"
        } else {
            "FIND_FAILS_ON"
        };
        let vars = [(var, OsStr::new(mark))];
        let out = if case == "out" {
            world.lay_out();
            let _ = fs::remove_dir_all(world.out());
            fs::create_dir_all(world.out()).unwrap();
            world.run_script(
                &[
                    world.root.as_os_str(),
                    world.nuget.as_os_str(),
                    world.out().as_os_str(),
                ],
                &vars,
            )
        } else {
            world.run(&vars)
        };

        if out.status.code() != Some(1) || !stderr(&out).contains(said) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A path crate's `Cargo-license.txt` names its place relative to the repository, or that it
/// is outside it, and never the host's path; a generated file that would name the
/// repository's path (here the toolchain's version line, a crate's protocol notice whose
/// `<copyright>` block names it, and the SPA headers' holders when a header's holder tag
/// names it) fails the bundle, named, and so does a check that cannot read what the bundle
/// wrote.
#[test]
fn generated_files_name_no_host_path() {
    let mut world = World::new("license_bundle_host_paths");
    world.packages.extend([
        Package::registry("inside", "1.0.0", "MIT").with_source(None),
        Package::registry("away", "1.0.0", "MIT").outside_the_repository(),
    ]);

    let out = world.run(&[]);

    assert_passes(&out);
    for (entry, source) in [
        ("inside-1.0.0", "source: path (vendor/inside-1.0.0)"),
        ("away-1.0.0", "source: path (outside the repository)"),
    ] {
        let text = read(&world.bundle(&format!("crates/{entry}/Cargo-license.txt")));
        assert!(text.lines().any(|l| l == source), "{text}");
    }

    let rustc = world.artifacts.path("other/rustc");
    write(
        &rustc,
        &format!(
            "#!/bin/bash\n[[ $* == '--print sysroot' ]] && {{ echo '{}'; exit 0; }}\n\
             echo 'rustc 1.99.0 (built in {}/target)'\n",
            world.sysroot.display(),
            world.root.display()
        ),
        0o755,
    );
    let _ = fs::remove_dir_all(world.out());
    let out = world.run_script(
        &[
            world.root.as_os_str(),
            world.nuget.as_os_str(),
            world.out().as_os_str(),
        ],
        &[("RUSTC", rustc.as_os_str())],
    );
    assert_fails_saying(&out, &["a host's path", "README.txt"]);

    let mut world = World::new("license_bundle_host_paths_protocol");
    let block = format!(
        "<protocol name=\"here\">\n  <copyright>\n    Copyright 2020 A Holder, of {}/here\n  \
         </copyright>\n</protocol>\n",
        world.root.display()
    );
    world.packages.push(
        Package::registry("here", "1.0.0", "MIT")
            .with_files(&[("LICENSE", MIT_TEXT, 0o644), ("here.xml", &block, 0o644)]),
    );
    let out = world.run(&[]);
    assert_fails_saying(
        &out,
        &["a host's path", "crates/here-1.0.0/PROTOCOL-COPYRIGHT.txt"],
    );

    let mut world = World::new("license_bundle_host_paths_spa");
    let holder = format!(
        "Copyright © 2020 A Holder, of {}/here",
        world.root.display()
    );
    world.spa.headers.push((
        "spa/utils/here.h".to_owned(),
        spa_header(Some(&holder), Some("MIT")),
    ));
    let out = world.run(&[]);
    assert_fails_saying(&out, &["a host's path", SPA_HOLDERS]);

    // A grep that cannot read what the bundle wrote (2) is no grep that found nothing (1).
    let world = World::new("license_bundle_host_paths_unread");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let grep = std::env::split_paths(&path)
        .map(|dir| dir.join("grep"))
        .find(|candidate| candidate.is_file())
        .expect("no grep in PATH");
    write(
        &world.bin.join("grep"),
        &format!(
            "#!/bin/bash\n[[ \"$*\" == *'-l -F'* ]] && exit 2\nexec '{}' \"$@\"\n",
            grep.display()
        ),
        0o755,
    );
    let out = world.run(&[]);
    assert_fails_saying(&out, &["cannot read what it wrote"]);
}

/// NuGet: each package of the lock but the projects, once whatever the frameworks, from
/// the packages folder by its id and version in lower case, into `nuget/<id>-<version>/` as
/// the lock names it: the nuspec whole and the root notices (LICENSE*, NOTICE*,
/// ThirdPartyNotices*, COPYING*), the file a `<license type="file">` names, and the fallback
/// of a package with no license text. The bundle fails, naming the package, when the package
/// is not in the folder, has no nuspec, has no license text and no fallback, names a license
/// file it does not hold, or has a license element the script cannot read.
#[test]
fn nuget_packages_bring_their_nuspec_and_notices() {
    let mut world = World::new("license_bundle_nuget");
    world.nuget_packages = vec![
        NugetPackage::new("Root.Notices", "2.0.0-Beta.1", "MIT").with_files(&[
            ("LICENSE.md", "mit\n", 0o644),
            ("ThirdPartyNotices.txt", "notices\n", 0o644),
            ("NOTICE", "notice\n", 0o644),
            ("docs/LICENSE", "below\n", 0o644),
        ]),
        NugetPackage::new("File.License", "1.0.0", "x")
            .with_license_lines(&["    <license type=\"file\">docs/TERMS.md</license>"])
            .with_files(&[("docs/TERMS.md", "terms\n", 0o644)]),
        NugetPackage::new("Url.Only", "1.0.0", "x")
            .with_license_lines(&[])
            .with_files(&[("License.txt", "old\n", 0o644)]),
        NugetPackage::new("No.Notice", "3.0.0", "BSD-3-Clause").with_files(&[]),
    ];
    let fallback_why = why("BSD-3-Clause");
    world.fallback(
        "nuget",
        "No.Notice-3.0.0",
        &[("FALLBACK.txt", &fallback_why), ("LICENSE", "bsd\n")],
    );

    let out = world.run(&[]);

    assert_passes(&out);
    assert_eq!(
        files(&world.bundle("nuget")),
        [
            "File.License-1.0.0/docs/TERMS.md",
            "File.License-1.0.0/file.license.nuspec",
            "No.Notice-3.0.0/FALLBACK.txt",
            "No.Notice-3.0.0/LICENSE",
            "No.Notice-3.0.0/no.notice.nuspec",
            "Root.Notices-2.0.0-Beta.1/LICENSE.md",
            "Root.Notices-2.0.0-Beta.1/NOTICE",
            "Root.Notices-2.0.0-Beta.1/ThirdPartyNotices.txt",
            "Root.Notices-2.0.0-Beta.1/root.notices.nuspec",
            "Url.Only-1.0.0/License.txt",
            "Url.Only-1.0.0/url.only.nuspec",
        ]
    );
    let expressions = read(&world.out().join("license-expressions.txt"));
    for line in [
        "nuget/Root.Notices-2.0.0-Beta.1\tMIT",
        "nuget/No.Notice-3.0.0\tBSD-3-Clause",
        "nuget/File.License-1.0.0\tNOASSERTION",
        "nuget/Url.Only-1.0.0\tNOASSERTION",
    ] {
        assert!(
            expressions.lines().any(|l| l == line),
            "{line}\n{expressions}"
        );
    }

    let mut wrong = Vec::new();
    let cases: [(&str, NugetPackage); 6] = [
        (
            "absent",
            NugetPackage::new("Absent.Package", "1.0.0", "MIT"),
        ),
        (
            "no-nuspec",
            NugetPackage {
                nuspec: false,
                ..NugetPackage::new("No.Nuspec", "1.0.0", "MIT")
            },
        ),
        (
            "no-notice",
            NugetPackage::new("Bare.Package", "1.0.0", "MIT").with_files(&[]),
        ),
        (
            "file-gone",
            NugetPackage::new("Gone.File", "1.0.0", "x")
                .with_license_lines(&["    <license type=\"file\">LICENSE.txt</license>"])
                .with_files(&[("NOTICE", "n\n", 0o644)]),
        ),
        (
            "two-licenses",
            NugetPackage::new("Two.Licenses", "1.0.0", "MIT").with_license_lines(&[
                "    <license type=\"expression\">MIT</license>",
                "    <license type=\"expression\">BSD-3-Clause</license>",
            ]),
        ),
        (
            "unread",
            NugetPackage::new("Odd.License", "1.0.0", "MIT").with_license_lines(&[
                "    <license version=\"1.0.0\" type=\"expression\">MIT</license>",
            ]),
        ),
    ];
    for (case, package) in cases {
        let mut world = World::new(&format!("license_bundle_nuget_{case}"));
        let entry = package.entry();
        world.nuget_packages = vec![package.clone()];
        world.lay_out();
        if case == "absent" {
            fs::remove_dir_all(package.dir(&world.nuget)).unwrap();
        }
        let _ = fs::remove_dir_all(world.out());
        let out = world.run_script(
            &[
                world.root.as_os_str(),
                world.nuget.as_os_str(),
                world.out().as_os_str(),
            ],
            &[],
        );
        if out.status.code() != Some(1) || !stderr(&out).contains(&format!("nuget/{entry}")) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A NuGet package's own license text is a root LICEN[CS]E*, COPYING* or UNLICENSE*, or the
/// file its `<license type="file">` names; a NOTICE* or a ThirdPartyNotices* alone is none
/// (it is copied all the same). A package without one fails the bundle, named, unless the
/// repository has its fallback or its record, `data/licenses/nuget/<id>-<version>/
/// NOTICES.tsv` (one line of four fields between tabs, as a crate's review): `own`, the root
/// notice that holds the package's own license, that license (listed in
/// `license-expressions.txt` as `nuget/<id>-<version>/<file>`), why; or `unshipped`, `-`, `-`,
/// why, for a package the policy host does not ship, which the bundle checks (its nuspec
/// marks it a development dependency, and it holds no `lib/`, `runtimes/`, `contentFiles/`
/// or `content/`; its `buildTransitive/` is not looked into). The index marks either; the
/// record is not copied. A record that names a file the package does not hold, says a
/// package is not shipped when it may be, is of another form, or is of no package that
/// needs it (a version bump, a package that ships a license text now) fails, named.
#[test]
fn a_nuget_package_needs_its_own_license_text_or_its_record() {
    const OWN: &str = "# A test's record.\nown\tThirdPartyNotices.rtf\tMIT\tIts MIT is in it.\n";
    const UNSHIPPED: &str = "# A test's record.\nunshipped\t-\t-\tAn analyzer, not shipped.\n";
    let mut world = World::new("license_bundle_nuget_records");
    world.nuget_packages = vec![
        NugetPackage::new("Own.Notices", "5.0.0", "MIT").with_files(&[
            ("ThirdPartyNotices.rtf", "{\\rtf its own MIT}\n", 0o644),
            ("lib/net8.0/Own.Notices.dll", "dll", 0o644),
        ]),
        NugetPackage::new("Dev.Only", "5.0.0-1.2", "MIT")
            .development_dependency()
            .with_files(&[
                ("ThirdPartyNotices.txt", "others' notices\n", 0o644),
                ("analyzers/dotnet/cs/Dev.Only.dll", "dll", 0o644),
                ("buildTransitive/Dev.Only.targets", "<Project />\n", 0o644),
            ]),
    ];
    world.fallback("nuget", "Own.Notices-5.0.0", &[("NOTICES.tsv", OWN)]);
    world.fallback("nuget", "Dev.Only-5.0.0-1.2", &[("NOTICES.tsv", UNSHIPPED)]);

    let out = world.run(&[]);

    assert_passes(&out);
    assert_eq!(
        files(&world.bundle("nuget")),
        [
            "Dev.Only-5.0.0-1.2/ThirdPartyNotices.txt",
            "Dev.Only-5.0.0-1.2/dev.only.nuspec",
            "Own.Notices-5.0.0/ThirdPartyNotices.rtf",
            "Own.Notices-5.0.0/own.notices.nuspec",
        ]
    );
    let expressions = read(&world.out().join("license-expressions.txt"));
    for line in [
        "nuget/Own.Notices-5.0.0\tMIT",
        "nuget/Own.Notices-5.0.0/ThirdPartyNotices.rtf\tMIT",
        "nuget/Dev.Only-5.0.0-1.2\tMIT",
    ] {
        assert!(
            expressions.lines().any(|l| l == line),
            "{line}\n{expressions}"
        );
    }
    let readme = read(&world.bundle("README.txt"));
    let mut wrong = Vec::new();
    for line in [
        "  nuget/Own.Notices-5.0.0  MIT  (its license in ThirdPartyNotices.rtf)",
        "  nuget/Dev.Only-5.0.0-1.2  MIT  (not shipped: a development dependency without lib/, \
         runtimes/, contentFiles/ or content/)",
    ] {
        if !readme.lines().any(|l| l == line) {
            wrong.push(format!("not in the index: {line}\n{readme}"));
        }
    }

    let notices = &[("ThirdPartyNotices.txt", "others' notices\n", 0o644)];
    for (case, package, record, said) in [
        (
            "notice-only",
            NugetPackage::new("Notice.Only", "1.0.0", "Apache-2.0").with_files(&[
                ("NOTICE", "attribution\n", 0o644),
                ("ThirdPartyNotices.txt", "others' notices\n", 0o644),
            ]),
            None,
            "nuget/Notice.Only-1.0.0",
        ),
        (
            "shipped-lib",
            NugetPackage::new("Dev.Lib", "1.0.0", "MIT")
                .development_dependency()
                .with_files(&[notices[0], ("lib/net8.0/Dev.Lib.dll", "dll", 0o644)]),
            Some(("Dev.Lib-1.0.0", UNSHIPPED)),
            "nuget/Dev.Lib-1.0.0",
        ),
        (
            "shipped-runtimes",
            NugetPackage::new("Dev.Native", "1.0.0", "MIT")
                .development_dependency()
                .with_files(&[notices[0], ("runtimes/linux-x64/native/a.so", "so", 0o644)]),
            Some(("Dev.Native-1.0.0", UNSHIPPED)),
            "nuget/Dev.Native-1.0.0",
        ),
        (
            "shipped-content-files",
            NugetPackage::new("Dev.Content", "1.0.0", "MIT")
                .development_dependency()
                .with_files(&[notices[0], ("contentFiles/any/any/a.json", "{}", 0o644)]),
            Some(("Dev.Content-1.0.0", UNSHIPPED)),
            "nuget/Dev.Content-1.0.0: data/licenses/nuget/Dev.Content-1.0.0/NOTICES.tsv says the \
             package is not shipped, but it holds contentFiles/",
        ),
        (
            "shipped-content",
            NugetPackage::new("Dev.Legacy", "1.0.0", "MIT")
                .development_dependency()
                .with_files(&[notices[0], ("content/a.json", "{}", 0o644)]),
            Some(("Dev.Legacy-1.0.0", UNSHIPPED)),
            "nuget/Dev.Legacy-1.0.0: data/licenses/nuget/Dev.Legacy-1.0.0/NOTICES.tsv says the \
             package is not shipped, but it holds content/",
        ),
        (
            "not-development",
            NugetPackage::new("Plain.Analyzer", "1.0.0", "MIT")
                .with_files(&[notices[0], ("analyzers/a.dll", "dll", 0o644)]),
            Some(("Plain.Analyzer-1.0.0", UNSHIPPED)),
            "nuget/Plain.Analyzer-1.0.0",
        ),
        (
            "own-gone",
            NugetPackage::new("Own.Gone", "1.0.0", "MIT").with_files(notices),
            Some(("Own.Gone-1.0.0", OWN)),
            "ThirdPartyNotices.rtf",
        ),
        (
            "form",
            NugetPackage::new("Own.Form", "1.0.0", "MIT").with_files(&[(
                "ThirdPartyNotices.rtf",
                "{\\rtf}\n",
                0o644,
            )]),
            Some(("Own.Form-1.0.0", "own\tThirdPartyNotices.rtf\tMIT\n")),
            "NOTICES.tsv line 1",
        ),
        (
            "has-text",
            NugetPackage::new("Test.Package", "1.0.0", "MIT"),
            Some(("Test.Package-1.0.0", OWN)),
            "data/licenses/nuget/Test.Package-1.0.0/NOTICES.tsv",
        ),
        (
            "version",
            NugetPackage::new("Test.Package", "1.0.0", "MIT"),
            Some(("Test.Package-0.9.0", OWN)),
            "data/licenses/nuget/Test.Package-0.9.0/NOTICES.tsv",
        ),
    ] {
        let mut world = World::new(&format!("license_bundle_nuget_records_{case}"));
        world.nuget_packages = vec![package];
        if let Some((entry, text)) = record {
            world.fallback("nuget", entry, &[("NOTICES.tsv", text)]);
        }

        let out = world.run(&[]);

        if out.status.code() != Some(1) || !stderr(&out).contains(said) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The bundle fails (1), naming the lock, when the lock lists no package but the projects
/// (one whose packages are gone) or nothing at all (an empty file).
#[test]
fn the_bundle_fails_on_a_lock_of_no_package() {
    let mut world = World::new("license_bundle_empty_lock");
    world.nuget_packages = Vec::new();

    let out = world.run(&[]);

    assert_fails_saying(&out, &[LOCK, "no package"]);

    world.lay_out();
    write(&world.root.join(LOCK), "", 0o644);
    let _ = fs::remove_dir_all(world.out());
    let out = world.run_script(
        &[
            world.root.as_os_str(),
            world.nuget.as_os_str(),
            world.out().as_os_str(),
        ],
        &[],
    );
    assert_fails_saying(&out, &[LOCK, "no package"]);
}

/// The standard library's notices come from the sysroot `${RUSTC:-rustc} --print sysroot`
/// names: rustup's `share/doc/rust/COPYRIGHT-library.html` with its `licenses/`, else Arch's
/// `share/licenses/rust/`; with neither the bundle fails, naming both. `RUSTC` is asked
/// instead of `rustc` when given.
#[test]
fn the_standard_librarys_notices_come_from_rustups_or_arches_layout() {
    let mut world = World::new("license_bundle_rust_std");
    world.layout = Layout::Arch;

    let out = world.run(&[]);

    assert_passes(&out);
    assert_eq!(
        files(&world.bundle("rust-std")),
        ["COPYRIGHT.rustc", "LICENSE-MIT.rustc"]
    );
    let readme = read(&world.bundle("README.txt"));
    assert!(
        readme
            .lines()
            .any(|l| l == format!("  rust-std  {RUSTC_VERSION}, Arch's rust package")),
        "{readme}"
    );

    world.layout = Layout::None;
    let out = world.run(&[]);
    assert_fails_saying(
        &out,
        &["rust-std", "COPYRIGHT-library.html", "share/licenses/rust"],
    );

    world.layout = Layout::Rustup;
    world.lay_out();
    let other = world.artifacts.path("other-sysroot");
    lay_out_sysroot(&other, Layout::Arch);
    let other_rustc = world.artifacts.path("other/rustc");
    rustc_stand_in(
        &other_rustc,
        &other,
        &world.artifacts.path("other-rustc-calls"),
    );
    write(&world.bin.join("rustc"), "#!/bin/sh\nexit 1\n", 0o755);
    let _ = fs::remove_dir_all(world.out());
    let out = world.run_script(
        &[
            world.root.as_os_str(),
            world.nuget.as_os_str(),
            world.out().as_os_str(),
        ],
        &[("RUSTC", other_rustc.as_os_str())],
    );
    assert_passes(&out);
    assert_eq!(
        files(&world.bundle("rust-std")),
        ["COPYRIGHT.rustc", "LICENSE-MIT.rustc"]
    );
}

/// kokeWM's own notices follow their index, `data/licenses/kokewm/INDEX.tsv` (the name in
/// the bundle, the source in the repository, the license, what it covers): a source that is
/// not there, a file of the directory the index does not name, or a line that is not four
/// fields fails the bundle, named.
#[test]
fn kokewms_own_notices_follow_their_index() {
    let mut wrong = Vec::new();
    for (case, said) in [
        ("unlisted", "data/licenses/kokewm/stray.txt"),
        ("gone", "data/licenses/kokewm/gone.txt"),
        ("short", "INDEX.tsv"),
    ] {
        let world = World::new(&format!("license_bundle_index_{case}"));
        let index = world.root.join(INDEX);
        let mut text = read(&index);
        match case {
            "unlisted" => write(
                &world.root.join(KOKEWM_NOTICES).join("stray.txt"),
                "s\n",
                0o644,
            ),
            "gone" => text.push_str("gone.txt\tdata/licenses/kokewm/gone.txt\tMIT\tA notice.\n"),
            _ => text.push_str("short.txt\tMIT\n"),
        }
        write(&index, &text, 0o644);

        let out = world.run(&[]);

        if out.status.code() != Some(1) || !stderr(&out).contains(said) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The text the script writes into [`SPA_HOLDERS`] from `read` headers, of `holders` and with
/// the headers `untagged` listed.
fn spa_holders_text(read: usize, holders: &[&str], untagged: &[&str]) -> String {
    let mut text = format!(
        "The holders of PipeWire's SPA headers, whose inline functions libspa-sys compiles into\n\
         kokewm: each distinct SPDX-FileCopyrightText, and each distinct line that begins with\n\
         \"Copyright\", of the headers under spa/ of the include directory pkg-config names for\n\
         libspa-0.2, as kokeWM's license bundle read them when the package was built, in the \
         order\nof LC_ALL=C. Each header that declares its license declares MIT; the MIT text is \
         PipeWire's\nCOPYING, pipewire-spa.txt beside this file.\n\
         Headers read: {read}.\n\n"
    );
    for holder in holders {
        text += &format!("{holder}\n");
    }
    text += "\n";
    if untagged.is_empty() {
        text += "Every header has an SPDX-FileCopyrightText and an SPDX-License-Identifier.\n";
    } else {
        text += "Headers without an SPDX-FileCopyrightText or an SPDX-License-Identifier \
                 (their lines that\nbegin with \"Copyright\" are among the holders above; the \
                 license of one without an\nSPDX-License-Identifier is not checked, PipeWire's \
                 COPYING says MIT):\n";
        for header in untagged {
            text += &format!("  {header}\n");
        }
    }
    text
}

/// The bundle's `kokewm/pipewire-spa-holders.txt`, which the script writes from PipeWire's
/// SPA headers (whose inline functions libspa-sys compiles into kokewm) beside their MIT text
/// (`pipewire-spa.txt`, PipeWire's COPYING): a paragraph that says what it is and how many
/// headers it read, then each distinct holder's tag value and each distinct line that begins
/// (after a comment's marks) with "Copyright", from that word, of every `*.h` under `spa/` of
/// the first directory pkg-config names for libspa-0.2 that holds `spa/buffer/buffer.h`
/// (pkg-config's `\ ` read as a space in the directory's path), also through links to
/// directories and to files (without a comment's end or a CR at the line's end), in the order
/// of LC_ALL=C, then the headers without a holder's tag (or with an empty one) or without a
/// license's, or that every header has both. A file under `spa/` that is no header, a header
/// outside `spa/`, another directory pkg-config names (before the one that holds `buffer.h`,
/// or after it) and a "copyright" that does not begin its line are not read. It is 0644, its
/// license is recorded as MIT, and the index lists it with kokeWM's own. The variables that
/// libspa-sys's build does not read in place of pkg-config's (`PKG_CONFIG_PATH` and
/// system-deps' `SYSTEM_DEPS_LINK`, for one) do not stop it, nor does a `CPATH` that names
/// the include directory (pkgconf would leave its `-I` out, but the script runs pkg-config
/// with `PKG_CONFIG_ALLOW_SYSTEM_CFLAGS=1`, as pkg-config-rs does).
#[test]
fn the_spa_headers_holders_are_gathered_beside_their_mit_text() {
    let mit = |holder| spa_header(Some(holder), Some("MIT"));
    let other = |holder| spa_header(Some(holder), Some("LGPL-2.1-or-later"));
    let mut world = World::new("license_bundle_spa");
    world.spa = Spa {
        flags: Some("-I{include}/elsewhere -I{include} -I{include}/later".to_owned()),
        headers: [
            ("spa/buffer/buffer.h", mit(SPA_HOLDER)),
            (
                "spa/utils/string.h",
                mit("Copyright © 2021 B. Holder, Inc."),
            ),
            ("spa/utils/again.h", mit(SPA_HOLDER)),
            ("spa/param/later.h", mit("Copyright © 2020 A. Holder")),
            (
                "spa/param/crlf.h",
                mit("Copyright © 2022 CRLF Holder").replace('\n', "\r\n"),
            ),
            (
                "spa/param/both.h",
                format!(
                    "/* Copyright © 2017 Plain Beside A Tag */\n{}",
                    mit(SPA_HOLDER)
                ),
            ),
            ("spa/utils/untagged.h", spa_header(None, None)),
            (
                "spa/utils/no-license.h",
                spa_header(Some("Copyright © 2019 D. Holder"), None),
            ),
            (
                "spa/utils/empty-holder.h",
                spa_header(Some(""), Some("MIT")),
            ),
            (
                "spa/utils/plain.h",
                format!(
                    "/*\n * Copyright © 2024 Plain Holder\n * The above copyright notice, and \
                     the Copyright of no one.\n */\n{}",
                    spa_header(None, Some("MIT"))
                ),
            ),
            (
                "linked-dir/deep.h",
                mit("Copyright © 2023 Linked Directory Holder"),
            ),
            ("spa/linked", "-> ../linked-dir".to_owned()),
            ("linked-file.h", mit("Copyright © 2024 Linked File Holder")),
            ("spa/utils/file-link.h", "-> ../../linked-file.h".to_owned()),
            ("spa/README.txt", other("Copyright © 2000 No Header")),
            ("outside.h", other("Copyright © 2000 Outside")),
            (
                "elsewhere/spa/utils/lgpl.h",
                other("Copyright © 2000 Elsewhere"),
            ),
            ("later/spa/buffer/buffer.h", other("Copyright © 2000 Later")),
        ]
        .into_iter()
        .map(|(path, text)| (path.to_owned(), text))
        .collect(),
    };

    let out = world.run(&[]);

    assert_passes(&out);
    assert_eq!(
        read(&world.bundle(SPA_HOLDERS)),
        spa_holders_text(
            12,
            &[
                "Copyright © 2017 Plain Beside A Tag",
                SPA_HOLDER,
                "Copyright © 2019 D. Holder",
                "Copyright © 2020 A. Holder",
                "Copyright © 2021 B. Holder, Inc.",
                "Copyright © 2022 CRLF Holder",
                "Copyright © 2023 Linked Directory Holder",
                "Copyright © 2024 Linked File Holder",
                "Copyright © 2024 Plain Holder",
            ],
            &[
                "spa/utils/empty-holder.h",
                "spa/utils/no-license.h",
                "spa/utils/plain.h",
                "spa/utils/untagged.h",
            ],
        )
    );
    assert!(
        matches!(
            nodes(&world.bundle("kokewm")).get("pipewire-spa-holders.txt"),
            Some(Node::File(0o644, _))
        ),
        "{:?}",
        nodes(&world.bundle("kokewm"))
    );
    let expressions = read(&world.out().join("license-expressions.txt"));
    assert!(
        expressions
            .lines()
            .any(|l| l == format!("{SPA_HOLDERS}\tMIT")),
        "{expressions}"
    );
    let readme = read(&world.bundle("README.txt"));
    let start = format!("  {SPA_HOLDERS}  MIT  ");
    assert!(
        readme.lines().any(|l| l.starts_with(&start)),
        "{start}\n{readme}"
    );

    let world = World::new("license_bundle_spa_one");
    assert_passes(&world.run(&[
        ("PKG_CONFIG_PATH", OsStr::new("/elsewhere/lib/pkgconfig")),
        ("SYSTEM_DEPS_LINK", OsStr::new("static")),
    ]));
    assert_eq!(
        read(&world.bundle(SPA_HOLDERS)),
        spa_holders_text(1, &[SPA_HOLDER], &[])
    );

    // pkg-config writes a space in a path as "\ ".
    let mut world = World::new("license_bundle_spa_space");
    world.spa = Spa {
        flags: Some("-I{include}/with\\ space".to_owned()),
        headers: vec![("with space/spa/buffer/buffer.h".to_owned(), mit(SPA_HOLDER))],
    };
    assert_passes(&world.run(&[]));
    assert_eq!(
        read(&world.bundle(SPA_HOLDERS)),
        spa_holders_text(1, &[SPA_HOLDER], &[])
    );

    let world = World::new("license_bundle_spa_cpath");
    let include = world.spa_include();
    assert_passes(&world.run(&[("CPATH", include.as_os_str())]));
    assert_eq!(
        read(&world.bundle(SPA_HOLDERS)),
        spa_holders_text(1, &[SPA_HOLDER], &[])
    );
}

/// The SPA headers fail the bundle, named, only when the environment sets a variable that
/// libspa-sys's build reads in place of what pkg-config reads here (pkg-config-rs's
/// `HOST_`/`TARGET_` and target-suffixed forms of `PKG_CONFIG`, `PKG_CONFIG_PATH`,
/// `PKG_CONFIG_LIBDIR` and `PKG_CONFIG_SYSROOT_DIR`, the suffix's `-` or `_`; system-deps'
/// `SYSTEM_DEPS_LIBSPA_*` and `SYSTEM_DEPS_LIBPIPEWIRE_*`), when pkg-config (`PKG_CONFIG`
/// when set, as libspa-sys's build takes it) fails or names no directory that holds
/// `spa/buffer/buffer.h` (an empty answer, a directory without headers, headers without that
/// one), when a header declares a license other than MIT (its whole value: also MIT joined to
/// another, and a second tag beside an MIT one; also one reached through a link to a
/// directory, and with `spa/` itself a link), when a line of a header begins with "Copyright"
/// but names no holder (no letter A-Z or a-z after the word and a `(C)`: a year alone, a
/// colon, the word alone, a holder on the next line, which is not read; also beside a
/// holder's tag), when the headers cannot be listed whole (a link that loops), or when awk
/// cannot read them through; and the bundle fails when the index names a file of the list's
/// name, or holds no `pipewire-spa.txt`, the MIT text the list goes beside.
#[test]
fn the_bundle_fails_on_spa_headers_it_cannot_take() {
    let mit = |holder| spa_header(Some(holder), Some("MIT"));
    let mut wrong = Vec::new();
    for (case, said) in [
        (
            "lgpl",
            "spa/utils/lgpl.h declares the license 'LGPL-2.1-or-later'",
        ),
        (
            "and",
            "spa/utils/and.h declares the license 'MIT AND Other-License'",
        ),
        (
            "second",
            "spa/utils/second.h declares the license 'GPL-2.0-only'",
        ),
        (
            "pkg-config",
            "pkg-config --cflags-only-I libspa-0.2' failed",
        ),
        (
            "PKG_CONFIG",
            "other/pkg-config --cflags-only-I libspa-0.2' failed",
        ),
        ("empty", "holds spa/buffer/buffer.h"),
        ("none", "holds spa/buffer/buffer.h"),
        ("no-buffer", "holds spa/buffer/buffer.h"),
        ("unread", "cannot read the SPA headers"),
        (
            "named",
            "kokewm/pipewire-spa-holders.txt: data/licenses/kokewm/INDEX.tsv names it",
        ),
        ("no-text", "kokewm/pipewire-spa.txt, the MIT text"),
        (
            "linked",
            "spa/utils/linked/lgpl.h declares the license 'LGPL-2.1-or-later'",
        ),
        (
            "linked-spa",
            "spa/utils/lgpl.h declares the license 'LGPL-2.1-or-later'",
        ),
        ("loop", "cannot list the SPA headers"),
        (
            "HOST_PKG_CONFIG_PATH",
            "the environment sets HOST_PKG_CONFIG_PATH",
        ),
        (
            "TARGET_PKG_CONFIG",
            "the environment sets TARGET_PKG_CONFIG",
        ),
        (
            "PKG_CONFIG_PATH_x86_64-unknown-linux-gnu",
            "the environment sets PKG_CONFIG_PATH_x86_64-unknown-linux-gnu",
        ),
        (
            "PKG_CONFIG_SYSROOT_DIR_x86_64_unknown_linux_gnu",
            "the environment sets PKG_CONFIG_SYSROOT_DIR_x86_64_unknown_linux_gnu",
        ),
        (
            "SYSTEM_DEPS_LIBSPA_INCLUDE",
            "the environment sets SYSTEM_DEPS_LIBSPA_INCLUDE",
        ),
        (
            "SYSTEM_DEPS_LIBPIPEWIRE_INCLUDE",
            "the environment sets SYSTEM_DEPS_LIBPIPEWIRE_INCLUDE",
        ),
        (
            "wrapped",
            "spa/utils/wrapped.h has a line that begins with \"Copyright\" but names no \
             holder ('Copyright © 2024'",
        ),
        (
            "bare",
            "spa/utils/bare.h has a line that begins with \"Copyright\" but names no holder \
             ('Copyright'",
        ),
        (
            "colon",
            "spa/utils/colon.h has a line that begins with \"Copyright\" but names no holder \
             ('Copyright:'",
        ),
        (
            "c-year",
            "spa/utils/c-year.h has a line that begins with \"Copyright\" but names no holder \
             ('Copyright (C) 2023-2024'",
        ),
    ] {
        let mut world = World::new(&format!("license_bundle_spa_{case}"));
        let mut vars: Vec<(&str, std::ffi::OsString)> = Vec::new();
        match case {
            "lgpl" => world.spa.headers.push((
                "spa/utils/lgpl.h".to_owned(),
                spa_header(
                    Some("Copyright © 2015 L. Holder"),
                    Some("LGPL-2.1-or-later"),
                ),
            )),
            "and" => world.spa.headers.push((
                "spa/utils/and.h".to_owned(),
                spa_header(
                    Some("Copyright © 2015 A. Holder"),
                    Some("MIT AND Other-License"),
                ),
            )),
            "second" => world.spa.headers.push((
                "spa/utils/second.h".to_owned(),
                format!(
                    "{}/* SPDX-License-{}: GPL-2.0-only */\n",
                    mit("Copyright © 2015 S. Holder"),
                    "Identifier"
                ),
            )),
            "pkg-config" => world.spa.flags = None,
            "PKG_CONFIG" => {
                let program = world.artifacts.path("other/pkg-config");
                write(&program, "#!/bin/bash\nexit 1\n", 0o755);
                vars.push(("PKG_CONFIG", program.into_os_string()));
            }
            "empty" => world.spa.flags = Some(String::new()),
            "none" => world.spa.headers.clear(),
            "no-buffer" => {
                world.spa.headers = vec![(
                    "spa/utils/string.h".to_owned(),
                    mit("Copyright © 2021 B. Holder"),
                )];
            }
            "unread" => {
                // An awk that fails after it has read the headers (only the SPA headers' awk
                // is given their paths), as on a read error part way.
                world.failing("awk", "AWK_FAILS_ON");
                vars.push(("AWK_FAILS_ON", "spa/buffer/buffer.h".into()));
            }
            "named" => {
                let index = world.root.join(INDEX);
                let text = read(&index)
                    + "pipewire-spa-holders.txt\tdata/licenses/kokewm/pipewire-spa-holders.txt\t\
                       MIT\tA notice of the same name.\n";
                write(&index, &text, 0o644);
                write(
                    &world
                        .root
                        .join(KOKEWM_NOTICES)
                        .join("pipewire-spa-holders.txt"),
                    "a notice\n",
                    0o644,
                );
            }
            "linked" => {
                world.spa.headers.extend([
                    (
                        "lgpl-dir/lgpl.h".to_owned(),
                        spa_header(
                            Some("Copyright © 2015 L. Holder"),
                            Some("LGPL-2.1-or-later"),
                        ),
                    ),
                    (
                        "spa/utils/linked".to_owned(),
                        "-> ../../lgpl-dir".to_owned(),
                    ),
                ]);
            }
            "linked-spa" => {
                world.spa.headers = vec![
                    ("real-spa/buffer/buffer.h".to_owned(), mit(SPA_HOLDER)),
                    (
                        "real-spa/utils/lgpl.h".to_owned(),
                        spa_header(
                            Some("Copyright © 2015 L. Holder"),
                            Some("LGPL-2.1-or-later"),
                        ),
                    ),
                    ("spa".to_owned(), "-> real-spa".to_owned()),
                ];
            }
            "loop" => world
                .spa
                .headers
                .push(("spa/utils/loop".to_owned(), "-> ..".to_owned())),
            "no-text" => {
                let index = world.root.join(INDEX);
                let text: String = read(&index)
                    .lines()
                    .filter(|l| !l.starts_with("pipewire-spa.txt\t"))
                    .map(|l| format!("{l}\n"))
                    .collect();
                write(&index, &text, 0o644);
                fs::remove_file(world.root.join(KOKEWM_NOTICES).join("pipewire-spa.txt")).unwrap();
            }
            variable if variable.contains("PKG_CONFIG") || variable.starts_with("SYSTEM_DEPS_") => {
                vars.push((variable, "/elsewhere".into()));
            }
            "wrapped" | "bare" | "colon" | "c-year" => {
                let lines = match case {
                    "wrapped" => "/*\n * Copyright © 2024\n * Example Corp.\n */\n",
                    "bare" => "/*\n * Copyright\n * 2024 Bare Holder\n */\n",
                    "colon" => "/* Copyright: */\n",
                    _ => "// Copyright (C) 2023-2024\n",
                };
                world.spa.headers.push((
                    format!("spa/utils/{case}.h"),
                    lines.to_owned() + &mit("Copyright © 2024 Tagged Holder"),
                ));
            }
            _ => unreachable!("{case}"),
        }
        let vars: Vec<(&str, &OsStr)> = vars.iter().map(|(k, v)| (*k, v.as_os_str())).collect();

        let out = world.run(&vars);

        if out.status.code() != Some(1) || !stderr(&out).contains(said) {
            wrong.push(format!("{case}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// `license-expressions.txt` holds each entry's license expression whole (`OR`, `AND`,
/// `WITH` and parentheses kept; the old `MIT/Apache-2.0` read as `MIT OR Apache-2.0`, as
/// cargo reads it; none as `NOASSERTION`, as a crate's protocol notice too, its entry a name
/// with a space), and `license-symbols.txt` each identifier once; a step of the latter that
/// fails fails the bundle, named (no truncated list passes).
/// An expression of another form fails, named: a list, an operator at either end or two in
/// a row, two identifiers in a row, parentheses that do not pair, an operator in lower case,
/// a `WITH` without its license or exception or after parentheses.
#[test]
fn the_license_lists_keep_whole_expressions_and_their_identifiers() {
    let mut world = World::new("license_bundle_expressions");
    world.packages.extend([
        Package::registry("dual", "1.0.0", "MIT OR Apache-2.0"),
        Package::registry("tables", "1.0.0", "(MIT OR Apache-2.0) AND Unicode-3.0").with_files(&[
            ("LICENSE-MIT", MIT_TEXT, 0o644),
            ("LICENSE-UNICODE", "unicode\n", 0o644),
        ]),
        Package::registry("llvm", "1.0.0", "Apache-2.0 WITH LLVM-exception OR MIT"),
        Package::registry("slash", "1.0.0", "MIT/Apache-2.0"),
        Package::registry("none", "1.0.0", "x").with_license(None),
        Package::registry("proto", "1.0.0", "MIT").with_files(&[
            ("LICENSE", MIT_TEXT, 0o644),
            (
                "proto.xml",
                "<copyright>Copyright 2020 A Holder</copyright>\n",
                0o644,
            ),
        ]),
    ]);

    let out = world.run(&[]);

    assert_passes(&out);
    let expressions = read(&world.out().join("license-expressions.txt"));
    let mut expected: Vec<String> = [
        "crates/dual-1.0.0\tMIT OR Apache-2.0",
        "crates/llvm-1.0.0\tApache-2.0 WITH LLVM-exception OR MIT",
        "crates/none-1.0.0\tNOASSERTION",
        "crates/proto-1.0.0\tMIT",
        "crates/proto-1.0.0/PROTOCOL-COPYRIGHT.txt (protocol notices)\tNOASSERTION",
        "crates/slash-1.0.0\tMIT OR Apache-2.0",
        "crates/some-crate-1.0.0\tMIT",
        "crates/tables-1.0.0\t(MIT OR Apache-2.0) AND Unicode-3.0",
        "nuget/Test.Package-1.0.0\tBSD-3-Clause",
        "rust-std\tMIT OR Apache-2.0",
        "kokewm/pipewire-spa-holders.txt\tMIT",
    ]
    .map(str::to_owned)
    .to_vec();
    expected.extend(
        kokewm_index()
            .into_iter()
            .map(|(name, _, expression)| format!("kokewm/{name}\t{expression}")),
    );
    expected.sort();
    assert_eq!(expressions.lines().collect::<Vec<_>>(), expected);
    let symbols = read(&world.out().join("license-symbols.txt"));
    let mut expected: Vec<&str> = vec![
        "Apache-2.0",
        "BSD-3-Clause",
        "LLVM-exception",
        "MIT",
        "NOASSERTION",
        "Unicode-3.0",
    ];
    let index = kokewm_index();
    for (_, _, expression) in &index {
        for word in expression.split_whitespace() {
            if !["OR", "AND", "WITH"].contains(&word) && !expected.contains(&word) {
                expected.push(word);
            }
        }
    }
    expected.sort_unstable();
    assert_eq!(symbols.lines().collect::<Vec<_>>(), expected);

    // A step of the identifiers' list that fails (here a cut that fails after its output)
    // fails the bundle, named.
    world.failing("cut", "CUT_FAILS_ON");
    let out = world.run(&[("CUT_FAILS_ON", OsStr::new("-f 2"))]);
    assert_fails_saying(&out, &["cannot write", "license-symbols.txt"]);

    let mut wrong = Vec::new();
    for odd in [
        "MIT, Apache-2.0",
        "MIT OR",
        "OR MIT",
        "MIT OR OR Apache-2.0",
        "MIT Apache-2.0",
        "(MIT OR Apache-2.0",
        "MIT OR Apache-2.0)",
        "()",
        "mit or apache-2.0",
        "MIT or Apache-2.0",
        "MIT and Unicode-3.0",
        "Apache-2.0 with LLVM-exception",
        "Apache-2.0 WITH",
        "WITH LLVM-exception",
        "(MIT OR Apache-2.0) WITH LLVM-exception",
        "Apache-2.0 WITH LLVM-exception WITH Other-exception",
    ] {
        let mut world = World::new("license_bundle_expressions_odd");
        world.packages.push(Package::registry("odd", "1.0.0", odd));

        let out = world.run(&[]);

        let text = stderr(&out);
        if out.status.code() != Some(1)
            || !text.contains(&format!("crates/odd-1.0.0: its license '{odd}'"))
        {
            wrong.push(format!("{odd}: {out:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A crate whose license joins parts with `AND` needs a license text of its own for each
/// part: a file whose name (in any case) holds one of the part's licenses' names
/// (`Unicode-3.0`: `unicode`, `Apache-2.0`: `apache`), taken from its root, its
/// `license_file` or its review's files below its root. Otherwise the bundle fails, naming
/// the crate and the part, unless the crate's fallback gives what is missing; then it is
/// taken besides the crate's files. A license without `AND` takes any license file.
#[test]
fn each_part_of_a_crates_and_needs_its_text() {
    const TABLES: &str = "(MIT OR Apache-2.0) AND Unicode-3.0";
    let mut world = World::new("license_bundle_and");
    world
        .packages
        .push(Package::registry("tables", "1.0.0", TABLES).with_files(&[(
            "LICENSE-MIT",
            MIT_TEXT,
            0o644,
        )]));
    world.packages.push(
        Package::registry("pair", "1.0.0", "MIT AND BSD-3-Clause")
            .with_files(&[("LICENSE", MIT_TEXT, 0o644)]),
    );
    world.packages.push(
        Package::registry("either", "1.0.0", "MIT OR Apache-2.0")
            .with_files(&[("LICENSE", MIT_TEXT, 0o644)]),
    );

    let out = world.run(&[]);

    assert_fails_saying(&out, &["data/licenses/crates/tables-1.0.0"]);
    let text = stderr(&out);
    let said = |entry: &str, part: &str| {
        text.lines().any(|l| {
            l.contains(&format!("crates/{entry}: ")) && l.contains(&format!(" for {part}, "))
        })
    };
    assert!(said("tables-1.0.0", "Unicode-3.0"), "{text}");
    assert!(!said("tables-1.0.0", "MIT or Apache-2.0"), "{text}");
    assert!(said("pair-1.0.0", "MIT"), "{text}");
    assert!(said("pair-1.0.0", "BSD-3-Clause"), "{text}");
    assert!(!text.contains("crates/either-1.0.0"), "{text}");

    world.packages.pop();
    world.packages.pop();
    world.packages.pop();
    for (case, files, extra) in [
        (
            "root",
            vec![
                ("LICENSE-MIT", MIT_TEXT, 0o644),
                ("license-unicode.txt", "unicode\n", 0o644),
            ],
            None,
        ),
        (
            "below",
            vec![
                ("LICENSE-MIT", MIT_TEXT, 0o644),
                ("src/data/LICENSE-UNICODE", "unicode\n", 0o644),
            ],
            Some("take\tsrc/data/LICENSE-UNICODE\tUnicode-3.0\tThe data's."),
        ),
    ] {
        let mut world = World::new(&format!("license_bundle_and_{case}"));
        world
            .packages
            .push(Package::registry("tables", "1.0.0", TABLES).with_files(&files));
        if let Some(row) = extra {
            world.extra("tables-1.0.0", &[row]);
        }
        let out = world.run(&[]);
        assert_passes(&out);
    }

    world
        .packages
        .push(Package::registry("tables", "1.0.0", TABLES).with_files(&[(
            "LICENSE-MIT",
            MIT_TEXT,
            0o644,
        )]));
    let fallback_why = why("Unicode-3.0");
    world.fallback(
        "crates",
        "tables-1.0.0",
        &[
            ("FALLBACK.txt", &fallback_why),
            ("LICENSE-UNICODE.txt", "unicode\n"),
        ],
    );
    let out = world.run(&[]);
    assert_passes(&out);
    assert_eq!(
        files(&world.bundle("crates/tables-1.0.0")),
        [
            "Cargo-license.txt",
            "FALLBACK.txt",
            "LICENSE-MIT",
            "LICENSE-UNICODE.txt"
        ]
    );
    let readme = read(&world.bundle("README.txt"));
    assert!(
        readme
            .lines()
            .any(|l| l == format!("  crates/tables-1.0.0  {TABLES}  (fallback)")),
        "{readme}"
    );
}

/// The bundle is the same, byte for byte and mode for mode, whatever the order cargo lists
/// the packages in and the lock lists its packages in.
#[test]
fn the_bundle_does_not_depend_on_the_order_of_its_inputs() {
    let mut world = World::new("license_bundle_order");
    world.packages.extend([
        Package::registry("alpha", "1.0.0", "MIT"),
        Package::registry("zeta", "2.0.0", "Apache-2.0"),
        Package::registry("mid", "0.5.0", "ISC"),
    ]);
    world
        .nuget_packages
        .push(NugetPackage::new("A.Package", "1.0.0", "MIT"));
    world
        .nuget_packages
        .push(NugetPackage::new("Z.Package", "1.0.0", "MIT"));
    let out = world.run(&[]);
    assert_passes(&out);
    let first = nodes(&world.out());

    world.packages.reverse();
    world.nuget_packages.reverse();
    let out = world.run(&[]);

    assert_passes(&out);
    assert_eq!(nodes(&world.out()), first);
}

/// The repository's notices of kokeWM's own code are the blocks their sources carry, whole,
/// from the line after the one that introduces each to the end of its paragraphs: wlroots'
/// (the format table of koke-gpu's `format.rs`), Compiz's (the wobbly model of koke-anim's
/// `wobbly.rs` and of the policy's `Wobbly.cs`, the same block in both), and lockless's
/// statement in Smithay's `user_data.rs` with the MIT text it names (that of
/// `LICENSES/MIT.txt` without its copyright line). Each file of `data/licenses/kokewm/` and of
/// `LICENSES/` is in the index, and each source the index names is one of them.
#[test]
fn the_static_notices_are_the_blocks_of_their_sources() {
    /// The lines of `path` (their comment markers `//`, ` * ` taken off) after the one that
    /// is `after` and the empty ones that follow it, up to the one that is `last`; the line
    /// after `last` is empty or the comment's end.
    fn block(path: &str, after: &str, last: &str) -> String {
        let text = read(&workspace().join(path));
        let lines: Vec<String> = text
            .lines()
            .map(|line| {
                let line = line.trim_start();
                let line = line
                    .strip_prefix("//")
                    .or_else(|| line.strip_prefix('*'))
                    .unwrap_or(line);
                line.strip_prefix(' ').unwrap_or(line).to_owned()
            })
            .collect();
        let marker = lines
            .iter()
            .position(|l| l == after)
            .unwrap_or_else(|| panic!("{path}: no {after:?}"));
        let start = marker
            + 1
            + lines[marker + 1..]
                .iter()
                .position(|l| !l.is_empty())
                .unwrap_or_else(|| panic!("{path}: nothing after {after:?}"));
        let end = start
            + lines[start..]
                .iter()
                .position(|l| l == last)
                .unwrap_or_else(|| panic!("{path}: no {last:?}"));
        let next = lines.get(end + 1).map_or("", String::as_str);
        assert!(
            next.is_empty() || next == "/",
            "{path}: {next:?} follows {last:?}"
        );
        lines[start..=end].join("\n") + "\n"
    }
    let notice = |name: &str| read(&workspace().join(KOKEWM_NOTICES).join(name));

    assert_eq!(
        notice("wlroots.txt"),
        block(
            "crates/koke-gpu/src/format.rs",
            "wlroots' notice:",
            "SOFTWARE."
        )
    );
    let compiz = |path| {
        block(
            path,
            "under this notice:",
            "Spring model implemented by Kristian Hogsberg.",
        )
    };
    assert_eq!(
        notice("compiz-wobbly.txt"),
        compiz("crates/koke-anim/src/wobbly.rs")
    );
    assert_eq!(
        notice("compiz-wobbly.txt"),
        compiz("policy/Koke.Policy.Defaults/Wobbly.cs")
    );
    let mit = read(&workspace().join("LICENSES/MIT.txt"));
    let permission = &mit[mit.find("Permission is hereby granted").unwrap()..];
    assert_eq!(
        notice("lockless.txt"),
        format!(
            "{}\n{permission}",
            block(
                "third_party/smithay/src/utils/user_data.rs",
                "detail of the UserDataMap.",
                "Copyright © Diggory Blake <diggsey@googlemail.com>",
            )
        )
    );

    let index = kokewm_index();
    let mut sources: Vec<String> = index.iter().map(|(_, source, _)| source.clone()).collect();
    sources.sort();
    let mut listed: Vec<String> = files(&workspace().join(KOKEWM_NOTICES))
        .into_iter()
        .filter(|f| f != "INDEX.tsv")
        .map(|f| format!("{KOKEWM_NOTICES}/{f}"))
        .collect();
    listed.extend(
        files(&workspace().join("LICENSES"))
            .into_iter()
            .map(|f| format!("LICENSES/{f}")),
    );
    listed.sort();
    assert_eq!(sources, listed);
}

/// Each file of the repository's `LICENSES/` (kokeWM's own license texts: the MIT text of the
/// policy author's side and the additional permission under GPLv3 section 7) is the source of
/// a row of the index of kokeWM's own notices, so that the package carries it (ADR-001's
/// 2026-12-10 addendum, item 6). The script itself checks only that each file of
/// `data/licenses/kokewm/` is indexed.
#[test]
fn every_license_text_of_the_repository_is_in_the_index() {
    let sources: Vec<String> = kokewm_index()
        .into_iter()
        .map(|(_, source, _)| source)
        .collect();
    let texts = files(&workspace().join("LICENSES"));
    assert!(!texts.is_empty());

    let missing: Vec<String> = texts
        .into_iter()
        .map(|f| format!("LICENSES/{f}"))
        .filter(|f| !sources.contains(f))
        .collect();

    assert!(
        missing.is_empty(),
        "files of LICENSES/ that no row of {INDEX} names: {missing:?}"
    );
}

/// The first words of an MIT text kokeWM wrote for a crate that ships none.
const WRITTEN_BY_KOKEWM: &str = "Not a file of the crate: kokeWM wrote it";

/// The crate `entry` (`<name>-<version>`) in the local cargo registry (`$CARGO_HOME`, else
/// `~/.cargo`), when it is there.
fn registry_crate(entry: &str) -> Option<PathBuf> {
    let home = std::env::var_os("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cargo")))?;
    fs::read_dir(home.join("registry/src"))
        .ok()?
        .filter_map(|index| Some(index.ok()?.path().join(entry)))
        .find(|dir| dir.join("Cargo.toml").is_file())
}

/// Each directory of the repository's `data/licenses/crates/` and `data/licenses/nuget/` is a
/// fallback, a crate's review of its license files below its root (EXTRA.tsv), or both, or
/// a NuGet package's record (NOTICES.tsv) alone. A fallback's FALLBACK.txt names the package,
/// gives the license of its texts on one `License:` line, and says why and where from, and a
/// text is beside it. An MIT text kokeWM wrote for a crate (LICENSE-MIT.txt) starts with a
/// paragraph that says so, then the MIT text of `LICENSES/MIT.txt` with a copyright line for
/// each author the crate declares, as its Cargo.toml in the local cargo registry declares
/// them: every such crate is one of the lock's (an unused fallback fails the bundle), so its
/// Cargo.toml must be there, and the comparison covers each of them.
#[test]
fn the_repositorys_fallbacks_say_where_they_come_from() {
    let mit = read(&workspace().join("LICENSES/MIT.txt"));
    let permission = &mit[mit.find("Permission is hereby granted").unwrap()..];
    let mut seen = 0;
    let mut written = Vec::new();
    let mut compared = Vec::new();
    for kind in ["crates", "nuget"] {
        for entry in fs::read_dir(workspace().join("data/licenses").join(kind)).unwrap() {
            let dir = entry.unwrap().path();
            let name = dir.file_name().unwrap().to_str().unwrap().to_owned();
            let held = files(&dir);
            if !held.contains(&"FALLBACK.txt".to_owned()) {
                assert!(
                    (kind == "crates" && held == ["EXTRA.tsv"])
                        || (kind == "nuget" && held == ["NOTICES.tsv"]),
                    "{name}: {held:?}"
                );
                continue;
            }
            let texts = held
                .iter()
                .filter(|f| *f != "FALLBACK.txt" && *f != "EXTRA.tsv" && *f != "NOTICES.tsv")
                .count();
            assert!(texts >= 1, "{name}: {held:?}");
            let why = read(&dir.join("FALLBACK.txt"));
            let (package, version) = name.rsplit_once('-').unwrap();
            assert!(
                why.starts_with(&format!("{package} {version}: ")),
                "{name}: {why}"
            );
            for word in ["Why:", "Source:"] {
                assert!(why.contains(word), "{name}: {word}\n{why}");
            }
            let licenses = why.lines().filter(|l| l.starts_with("License: ")).count();
            assert_eq!(licenses, 1, "{name}: {why}");
            if held.contains(&"LICENSE-MIT.txt".to_owned()) {
                let text = read(&dir.join("LICENSE-MIT.txt"));
                let (said, rest) = text
                    .split_once("\n\nMIT License\n\n")
                    .unwrap_or_else(|| panic!("{name}: {text}"));
                assert!(said.starts_with(WRITTEN_BY_KOKEWM), "{name}: {text}");
                let holders = rest
                    .strip_suffix(permission)
                    .unwrap_or_else(|| panic!("{name}: {text}"));
                let holders: Vec<&str> = holders.lines().filter(|l| !l.is_empty()).collect();
                for line in &holders {
                    assert!(line.starts_with("Copyright (c) "), "{name}: {line}");
                }
                written.push(name.clone());
                if let Some(registry) = registry_crate(&name) {
                    let manifest: toml::Table =
                        toml::from_str(&read(&registry.join("Cargo.toml"))).unwrap();
                    let authors: Vec<String> = manifest["package"]
                        .get("authors")
                        .and_then(toml::Value::as_array)
                        .map(|a| {
                            a.iter()
                                .map(|v| format!("Copyright (c) {}", v.as_str().unwrap()))
                                .collect()
                        })
                        .unwrap_or_default();
                    assert_eq!(holders, authors, "{name}");
                    compared.push(name.clone());
                }
            }
            seen += 1;
        }
    }
    assert!(seen > 0);
    eprintln!("authors compared with the local registry: {compared:?}");
    assert_eq!(
        compared, written,
        "an MIT text kokeWM wrote for a crate of the lock whose Cargo.toml is not in the local \
         cargo registry: its holders are not compared"
    );
}

/// The repository's fallbacks and notices that copy a file of this disk are that file, byte
/// for byte: gbm-sys's LICENSE (gbm 0.18.0's) and its gbm.h notice (the leading comment of
/// gbm-sys 0.4.0's `include/gbm.h`, its markers taken off), from the local cargo registry,
/// where the lock's crates must be (both are in Cargo.lock); harfrust's LICENSE (harfrust
/// 0.12.0's, a later release of the same repository, which Cargo.lock does not hold), when
/// the registry has it; and, where the disk holds the Arch package's version they cite, the
/// Apache-2.0 texts of profiling and profiling-procmacros (licenses 20240728-1), harfrust's
/// COPYING-HarfBuzz (harfbuzz 15.2.0-1), Google.Protobuf's LICENSE (protobuf 36.1-1), the
/// MIT text of PipeWire's SPA headers (libpipewire 1.6.12-1's COPYING: the package that holds
/// the headers and libspa-0.2.pc, a PKGBUILD's depends) and the LGPL 2.1 text of KDE's
/// server-decoration protocol (licenses 20240728-1). The copies of a version this disk does
/// not hold are said, not compared.
#[test]
fn the_repositorys_copied_notices_are_the_files_they_cite() {
    let installed = |package: &str| Path::new("/var/lib/pacman/local").join(package).is_dir();
    let mut pairs: Vec<(String, Vec<u8>)> = Vec::new();
    let mut skipped = Vec::new();
    for (copy, source, package) in [
        (
            "data/licenses/crates/profiling-1.0.18/LICENSE-APACHE.txt",
            "/usr/share/licenses/spdx/Apache-2.0.txt",
            "licenses-20240728-1",
        ),
        (
            "data/licenses/crates/profiling-procmacros-1.0.18/LICENSE-APACHE.txt",
            "/usr/share/licenses/spdx/Apache-2.0.txt",
            "licenses-20240728-1",
        ),
        (
            "data/licenses/crates/harfrust-0.5.2/COPYING-HarfBuzz",
            "/usr/share/licenses/harfbuzz/COPYING",
            "harfbuzz-15.2.0-1",
        ),
        (
            "data/licenses/nuget/Google.Protobuf-3.36.2/LICENSE",
            "/usr/share/licenses/protobuf/LICENSE",
            "protobuf-36.1-1",
        ),
        (
            "data/licenses/kokewm/pipewire-spa.txt",
            "/usr/share/licenses/libpipewire/COPYING",
            "libpipewire-1:1.6.12-1",
        ),
        (
            "data/licenses/kokewm/kde-server-decoration.txt",
            "/usr/share/licenses/spdx/LGPL-2.1-or-later.txt",
            "licenses-20240728-1",
        ),
    ] {
        if installed(package) {
            pairs.push((copy.to_owned(), fs::read(source).unwrap_or_default()));
        } else {
            skipped.push(format!("{copy} ({package} is not installed)"));
        }
    }
    let locked = |entry: &str| {
        registry_crate(entry).unwrap_or_else(|| {
            panic!("{entry}, a crate of Cargo.lock, is not in the local cargo registry")
        })
    };
    let gbm = locked("gbm-0.18.0");
    pairs.push((
        "data/licenses/crates/gbm-sys-0.4.0/LICENSE".to_owned(),
        fs::read(gbm.join("LICENSE")).unwrap_or_default(),
    ));
    let sys = locked("gbm-sys-0.4.0");
    let header = read(&sys.join("include/gbm.h"));
    let notice: Vec<&str> = header
        .lines()
        .skip(1)
        .take_while(|l| *l != " */")
        .map(|l| {
            l.strip_prefix(" * ")
                .unwrap_or(if l == " *" { "" } else { l })
        })
        .collect();
    pairs.push((
        "data/licenses/crates/gbm-sys-0.4.0/NOTICE-gbm.h.txt".to_owned(),
        format!("{}\n", notice.join("\n")).into_bytes(),
    ));
    match registry_crate("harfrust-0.12.0") {
        Some(later) => pairs.push((
            "data/licenses/crates/harfrust-0.5.2/LICENSE".to_owned(),
            fs::read(later.join("LICENSE")).unwrap_or_default(),
        )),
        None => skipped.push(
            "data/licenses/crates/harfrust-0.5.2/LICENSE (harfrust 0.12.0 is not in the local \
             cargo registry)"
                .to_owned(),
        ),
    }
    assert!(!pairs.is_empty());

    let wrong: Vec<&String> = pairs
        .iter()
        .filter(|(copy, source)| fs::read(workspace().join(copy)).ok().as_ref() != Some(source))
        .map(|(copy, _)| copy)
        .collect();
    assert!(wrong.is_empty(), "not the files they cite: {wrong:#?}");
    eprintln!(
        "compared: {:?}\nnot compared: {skipped:?}",
        pairs.iter().map(|(copy, _)| copy).collect::<Vec<_>>()
    );
}

/// The paths (relative to `dir`, in byte order) of the XML files under `dir` (by name in any
/// case; files and links to files, also below links to directories, as `find -L` sees them)
/// that hold a `<copyright>` element.
fn xml_files_with_copyright(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, into: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
                walk(base, &path, into);
                continue;
            }
            let xml = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xml"));
            if !xml || !fs::metadata(&path).is_ok_and(|m| m.is_file()) {
                continue;
            }
            let text = fs::read(&path).unwrap();
            let opens = text.windows(11).any(|w| {
                w.starts_with(b"<copyright") && matches!(w[10], b'>' | b' ' | b'\t' | b'\r' | b'\n')
            });
            if opens {
                into.push(
                    path.strip_prefix(base)
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .to_owned(),
                );
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// The repository's own bundle is complete: the real cargo tree and metadata of this
/// workspace (offline), the NuGet packages folder the gates read (`NUGET_PACKAGES`, else
/// `~/.nuget/packages`) and the toolchain the test runs under. So every crate the products
/// link has a license file or its fallback, and no fallback is left over. A crate has a
/// `PROTOCOL-COPYRIGHT.txt` with a heading for each of its XML files that hold a
/// `<copyright>` element and for no other (its files read from the local cargo registry, or
/// from the repository for a path crate), and Wayland's crates of protocols have one; the
/// test prints those crates and the holders their blocks name. The holders of PipeWire's SPA
/// headers are those of the host's headers (as `pkg-config` names their directory, read
/// here on their own by the bundle's rules: their number and the distinct holder's tag values
/// and "Copyright" lines, which hold Wim Taymans), recorded as MIT; the test prints them, and
/// asserts no list of its own, so that a PipeWire update does not fail it. KDE's
/// server-decoration protocol, whose block in wayland-protocols-misc's
/// `PROTOCOL-COPYRIGHT.txt` names LGPL-2.1-or-later, has the text of the GNU LGPL version 2.1
/// as one entry of kokeWM's own (`kokewm/`) under that license, which `README.txt` says is
/// the protocol's and `license-symbols.txt` lists.
#[test]
fn the_repositorys_bundle_is_complete() {
    let artifacts = Artifacts::new("license_bundle_repository");
    let home = std::env::var_os("HOME").expect("HOME");
    let nuget = std::env::var_os("NUGET_PACKAGES")
        .filter(|v| !v.is_empty())
        .map_or_else(|| Path::new(&home).join(".nuget/packages"), PathBuf::from);
    let out = artifacts.path("out");
    let kept: Vec<(&str, std::ffi::OsString)> =
        ["HOME", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN"]
            .into_iter()
            .filter_map(|key| std::env::var_os(key).map(|value| (key, value)))
            .collect();

    let done = fixture_command(workspace().join(SCRIPT), &[])
        .args([workspace().as_os_str(), nuget.as_os_str(), out.as_os_str()])
        .envs(kept.iter().map(|(k, v)| (*k, v)))
        .stdin(Stdio::null())
        .output()
        .unwrap();

    artifacts.write("run.txt", format!("{done:?}"));
    assert_passes(&done);
    let bundle = out.join("bundle");
    let crates = fs::read_dir(bundle.join("crates")).unwrap().count();
    assert!(crates > 100, "{crates}");
    let nuget_entries = fs::read_dir(bundle.join("nuget")).unwrap().count();
    let lock = read(&workspace().join(LOCK));
    assert!(
        nuget_entries > 0 && lock.contains("Google.Protobuf"),
        "{nuget_entries}"
    );
    for (path, node) in nodes(&out) {
        match node {
            Node::Dir(0o755) | Node::File(0o644, _) => {}
            other => panic!("{path}: {other:?}"),
        }
    }
    let readme = read(&bundle.join("README.txt"));
    assert!(!readme.contains(workspace().canonicalize().unwrap().to_str().unwrap()));
    assert!(
        !readme.contains(Path::new(&home).to_str().unwrap()),
        "{readme}"
    );

    let mut noticed = Vec::new();
    let mut holders = std::collections::BTreeSet::new();
    let mut entries: Vec<PathBuf> = fs::read_dir(bundle.join("crates"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for dir in entries {
        let entry = dir.file_name().unwrap().to_str().unwrap().to_owned();
        let manifest = read(&dir.join("Cargo-license.txt"));
        let source = manifest
            .lines()
            .find_map(|l| l.strip_prefix("source: "))
            .unwrap_or_else(|| panic!("{entry}: {manifest}"));
        let files = match source.strip_prefix("path (") {
            Some(path) => workspace().join(path.strip_suffix(')').unwrap()),
            None => registry_crate(&entry)
                .unwrap_or_else(|| panic!("{entry} is not in the local cargo registry")),
        };
        let notice = dir.join("PROTOCOL-COPYRIGHT.txt");
        let text = fs::read(&notice)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let headings: Vec<String> = text
            .lines()
            .filter_map(|l| l.strip_prefix("==> ")?.strip_suffix(" <=="))
            .map(str::to_owned)
            .collect();
        assert_eq!(headings, xml_files_with_copyright(&files), "{entry}");
        if headings.is_empty() {
            continue;
        }
        noticed.push(format!("{entry} ({})", headings.len()));
        for line in text.lines().map(str::trim) {
            let Some(rest) = line
                .strip_prefix("Copyright")
                .or_else(|| line.split_once("CopyrightText:").map(|(_, r)| r))
            else {
                continue;
            };
            let rest = rest.trim_start_matches([' ', ':']);
            let rest = ["©", "(c)", "(C)"]
                .iter()
                .fold(rest, |r, mark| r.strip_prefix(mark).unwrap_or(r));
            let holder = rest
                .trim_start_matches(|c: char| c.is_ascii_digit() || " ,-–".contains(c))
                .trim_end();
            if !holder.is_empty() {
                holders.insert(holder.to_owned());
            }
        }
    }
    eprintln!("protocol notices: {noticed:?}\nholders: {holders:#?}");
    for name in [
        "wayland-client",
        "wayland-server",
        "wayland-protocols",
        "wayland-protocols-wlr",
        "wayland-protocols-misc",
        "wayland-protocols-plasma",
    ] {
        assert!(
            noticed
                .iter()
                .any(|n| n.split_once(' ').unwrap().0.rsplit_once('-').unwrap().0 == name),
            "{name}: {noticed:?}"
        );
    }
    assert!(holders.contains("Kristian Høgsberg"), "{holders:#?}");

    let (read_headers, spa_holders) = host_spa_holders();
    let text = read(&bundle.join("kokewm/pipewire-spa-holders.txt"));
    let mut parts = text.split("\n\n");
    let head = parts.next().unwrap();
    let listed: Vec<String> = parts
        .next()
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    eprintln!("SPA headers read: {read_headers}\nSPA holders: {listed:#?}");
    assert!(
        head.ends_with(&format!("\nHeaders read: {read_headers}.")),
        "{text}"
    );
    assert_eq!(
        listed,
        spa_holders.into_iter().collect::<Vec<_>>(),
        "{text}"
    );
    assert!(listed.iter().any(|l| l.contains("Wim Taymans")), "{text}");
    let expressions = read(&out.join("license-expressions.txt"));
    assert!(
        expressions
            .lines()
            .any(|l| l == format!("{SPA_HOLDERS}\tMIT")),
        "{expressions}"
    );

    let misc = fs::read_dir(bundle.join("crates"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|dir| {
            dir.file_name()
                .and_then(OsStr::to_str)
                .and_then(|n| n.rsplit_once('-'))
                .is_some_and(|(name, _)| name == "wayland-protocols-misc")
        })
        .expect("the bundle holds no wayland-protocols-misc");
    let protocols = read(&misc.join("PROTOCOL-COPYRIGHT.txt"));
    let block = protocols
        .split("==> ")
        .find(|part| part.starts_with("protocols/server-decoration.xml <=="))
        .unwrap_or_else(|| panic!("no block of server-decoration.xml: {protocols}"));
    assert!(
        block.contains("SPDX-License-Identifier: LGPL-2.1-or-later"),
        "{block}"
    );
    let symbols = read(&out.join("license-symbols.txt"));
    let lgpl: Vec<&str> = expressions
        .lines()
        .filter_map(|l| l.strip_suffix("\tLGPL-2.1-or-later"))
        .filter(|entry| {
            entry.starts_with("kokewm/")
                && readme.lines().any(|l| {
                    l.starts_with(&format!("  {entry}  LGPL-2.1-or-later  "))
                        && l.contains("server-decoration.xml")
                })
        })
        .collect();
    assert!(
        lgpl.len() == 1 && symbols.lines().any(|l| l == "LGPL-2.1-or-later"),
        "the bundle names no LGPL-2.1-or-later for KDE's server-decoration protocol \
         (protocols/server-decoration.xml of wayland-protocols-misc): no one kokewm/ entry of \
         that license whose README.txt line names the protocol, or none in license-symbols.txt\n\
         {expressions}"
    );
    let text = read(&bundle.join(lgpl[0]));
    assert!(
        text.starts_with("GNU LESSER GENERAL PUBLIC LICENSE\n\nVersion 2.1, February 1999\n"),
        "{} is not the text of the GNU LGPL version 2.1",
        lgpl[0]
    );
}

/// The host's SPA headers, read on their own: the first directory that `pkg-config
/// --cflags-only-I libspa-0.2` names (as the bundle runs it, with
/// `PKG_CONFIG_ALLOW_SYSTEM_CFLAGS=1` and none of the caller's variables but `PATH` and
/// `LANG`; a `\` escapes the character after it, as pkg-config writes a space in a path) and
/// that holds `spa/buffer/buffer.h`; the number of `*.h` under its `spa/` (files and links to
/// files, also below links to directories), and the distinct values of their holders' tags
/// and of their lines that begin, after a comment's marks, with "Copyright" and a character
/// that is no letter, from that word (without a comment's end, a CR at the line's end and the
/// spaces around them), in byte order.
fn host_spa_holders() -> (usize, std::collections::BTreeSet<String>) {
    fn walk(
        dir: &Path,
        tag: &str,
        read: &mut usize,
        into: &mut std::collections::BTreeSet<String>,
    ) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
                walk(&path, tag, read, into);
                continue;
            }
            let header = path.extension().is_some_and(|e| e == "h");
            if !header || !fs::metadata(&path).is_ok_and(|m| m.is_file()) {
                continue;
            }
            *read += 1;
            let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
            for line in text.lines() {
                let line = line.trim_end_matches('\r').replace('\t', " ");
                let value = match line.split_once(tag) {
                    Some((_, value)) => value,
                    None => {
                        let rest = line.trim_start_matches([' ', '/', '*', '#']);
                        let plain = rest.strip_prefix("Copyright").is_some_and(|after| {
                            after
                                .chars()
                                .next()
                                .is_some_and(|c| !c.is_ascii_alphabetic())
                        });
                        if !plain {
                            continue;
                        }
                        rest
                    }
                };
                let value = value.trim_matches(' ');
                let value = value
                    .strip_suffix("*/")
                    .unwrap_or(value)
                    .trim_end_matches(' ');
                if !value.is_empty() {
                    into.insert(value.to_owned());
                }
            }
        }
    }
    /// pkg-config's words: split at spaces, a `\` taking the character after it as it is.
    fn words(flags: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut word = String::new();
        let mut chars = flags.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => word.extend(chars.next()),
                c if c.is_whitespace() => {
                    if !word.is_empty() {
                        words.push(std::mem::take(&mut word));
                    }
                }
                c => word.push(c),
            }
        }
        if !word.is_empty() {
            words.push(word);
        }
        words
    }
    let flags = fixture_command("pkg-config", &[])
        .args(["--cflags-only-I", "libspa-0.2"])
        .env("PKG_CONFIG_ALLOW_SYSTEM_CFLAGS", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(flags.status.success(), "{flags:?}");
    let include = words(&String::from_utf8(flags.stdout).unwrap())
        .iter()
        .filter_map(|word| word.strip_prefix("-I"))
        .map(PathBuf::from)
        .find(|dir| dir.join("spa/buffer/buffer.h").is_file())
        .expect("no directory pkg-config names for libspa-0.2 holds spa/buffer/buffer.h");
    let mut read_headers = 0;
    let mut holders = std::collections::BTreeSet::new();
    let tag = format!("SPDX-File{}:", "CopyrightText");
    walk(&include.join("spa"), &tag, &mut read_headers, &mut holders);
    (read_headers, holders)
}
