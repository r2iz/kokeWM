// SPDX-License-Identifier: GPL-3.0-or-later
//! koke-gpu's committed test SPIR-V: compiled from the sources next to it and validated by
//! `shaders/compile.sh`, and every module reachable through `testing::committed_shader`.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// The `.spv` files under `dir`, by path relative to it.
fn spirv_files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for sub in ["", "contract"] {
        for entry in fs::read_dir(dir.join(sub)).expect("a SPIR-V directory") {
            let path = entry.expect("a directory entry").path();
            if path.extension().is_some_and(|e| e == "spv") {
                let name = path.file_name().unwrap().to_str().unwrap();
                let key = if sub.is_empty() {
                    name.to_owned()
                } else {
                    format!("{sub}/{name}")
                };
                files.insert(key, fs::read(&path).expect("readable SPIR-V"));
            }
        }
    }
    files
}

fn committed() -> BTreeMap<String, Vec<u8>> {
    spirv_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders/spv"))
}

#[test]
fn committed_spirv_matches_sources() {
    let missing = ["glslc", "spirv-val", "spirv-as", "spirv-dis"]
        .into_iter()
        .find(|tool| Command::new(tool).arg("--version").output().is_err());
    if let Some(tool) = missing {
        eprintln!("skipped: {tool} is not installed, the committed SPIR-V is not recompiled");
        return;
    }
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("koke-gpu-shaders");
    let _ = fs::remove_dir_all(&out);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders/compile.sh");
    let status = Command::new(&script)
        .arg(&out)
        .status()
        .unwrap_or_else(|e| panic!("running {}: {e}", script.display()));
    assert!(status.success(), "shaders/compile.sh failed");
    let compiled = spirv_files(&out);
    let committed = committed();
    assert_eq!(
        compiled.keys().collect::<Vec<_>>(),
        committed.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &compiled {
        assert!(
            committed[name] == *bytes,
            "{name} differs from its source; run crates/koke-gpu/shaders/compile.sh"
        );
    }
}

#[test]
fn every_committed_module_is_a_committed_shader() {
    for (name, bytes) in committed() {
        let code = koke_gpu::testing::committed_shader(&name);
        let words: Vec<u8> = code.words().iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(words, bytes, "{name}");
    }
}

/// The SPIR-V `shaders/compile.sh` writes the committed module `name` with the stand-ins of
/// [`StubbedCompile`]: glslc's `fake <source>`, and the entry point made from solid.frag's
/// module by spirv-dis and spirv-as.
fn stub_output(name: &str) -> String {
    match name {
        "contract/entry_not_main.frag.spv" => "assembled fake glsl/solid.frag".to_owned(),
        _ => {
            let source = name.trim_end_matches(".spv");
            if source.starts_with("contract/") {
                format!("fake {source}")
            } else {
                format!("fake glsl/{source}")
            }
        }
    }
}

/// `shaders/compile.sh` run with stand-ins for glslc, spirv-dis, spirv-as and spirv-val,
/// into an OUT_DIR that holds a sentinel for each committed module.
struct StubbedCompile {
    stubs: PathBuf,
    out: PathBuf,
}

impl StubbedCompile {
    /// A fresh directory for `case`. The stand-in glslc writes `fake <source>` to its `-o`
    /// file, spirv-dis prints its input, spirv-as writes `assembled <its standard input>` to
    /// its `-o` file, and spirv-val rejects the modules whose path ends with `reject`.
    fn new(case: &str, reject: Option<&str>) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("koke-gpu-compile-staging")
            .join(case);
        let _ = fs::remove_dir_all(&root);
        let stubs = root.join("stubs");
        let out = root.join("out");
        fs::create_dir_all(&stubs).unwrap();
        fs::create_dir_all(out.join("contract")).unwrap();
        let output_arg = "out=\nwhile [ $# -gt 1 ]; do\n  \
                          if [ \"$1\" = -o ]; then out=$2; fi\n  shift\ndone\n";
        let glslc = format!("#!/bin/sh\n{output_arg}printf 'fake %s' \"$1\" > \"$out\"\n");
        let dis = "#!/bin/sh\nfor last; do :; done\ncat \"$last\"\n".to_owned();
        let assemble =
            format!("#!/bin/sh\n{output_arg}{{ printf 'assembled '; cat; }} > \"$out\"\n");
        let val = match reject {
            Some(name) => format!(
                "#!/bin/sh\nfor last; do :; done\n\
                 case \"$last\" in *{name}) echo \"rejected $last\" >&2; exit 1;; esac\n"
            ),
            None => "#!/bin/sh\nexit 0\n".to_owned(),
        };
        for (name, body) in [
            ("glslc", glslc),
            ("spirv-dis", dis),
            ("spirv-as", assemble),
            ("spirv-val", val),
        ] {
            let path = stubs.join(name);
            fs::write(&path, body).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        for name in committed().keys() {
            fs::write(out.join(name), format!("sentinel {name}")).unwrap();
        }
        Self { stubs, out }
    }

    fn run(&self) -> Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders/compile.sh");
        Command::new(&script)
            .arg(&self.out)
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", self.stubs.display()))
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("running {}: {e}", script.display()))
    }

    /// Every file and directory under OUT_DIR, by path relative to it, with a file's
    /// contents (a directory's are `/`).
    fn out_dir(&self) -> BTreeMap<String, String> {
        let mut entries = BTreeMap::new();
        let mut dirs = vec![PathBuf::new()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(self.out.join(&dir)).unwrap() {
                let entry = entry.unwrap();
                let path = dir.join(entry.file_name());
                let key = path.to_str().unwrap().to_owned();
                if entry.file_type().unwrap().is_dir() {
                    entries.insert(key, "/".to_owned());
                    dirs.push(path);
                } else {
                    entries.insert(key, fs::read_to_string(entry.path()).unwrap());
                }
            }
        }
        entries
    }
}

/// An OUT_DIR holding each committed module with `contents(name)`, and nothing else.
fn out_dir_of(contents: impl Fn(&str) -> String) -> BTreeMap<String, String> {
    committed()
        .into_keys()
        .map(|name| {
            let contents = contents(&name);
            (name, contents)
        })
        .chain([("contract".to_owned(), "/".to_owned())])
        .collect()
}

/// A module spirv-val rejects leaves the committed SPIR-V as it was: no module of the run,
/// validated or not, replaces one, and no scratch file stays behind (B8-02).
#[test]
fn compile_leaves_out_dir_alone_when_validation_fails() {
    let compile = StubbedCompile::new("fail", Some("/contract/push128.frag.spv"));

    let output = compile.run();

    assert!(!output.status.success(), "{output:?}");
    assert_eq!(
        compile.out_dir(),
        out_dir_of(|name| format!("sentinel {name}")),
        "{output:?}"
    );
}

#[test]
fn compile_replaces_every_module_when_all_pass() {
    let compile = StubbedCompile::new("pass", None);

    let output = compile.run();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(compile.out_dir(), out_dir_of(stub_output), "{output:?}");
}
