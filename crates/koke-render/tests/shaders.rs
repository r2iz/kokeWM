// SPDX-License-Identifier: GPL-3.0-or-later
//! The committed SPIR-V of koke-render: it is compiled from the GLSL next to it, keeps
//! full precision for color math, and fits the pipeline layout koke-gpu enforces.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use koke_gpu::testing::{ShaderStage, check_shader};

const SPIRV_MAGIC: u32 = 0x0723_0203;
const OP_DECORATE: u32 = 71;
const OP_MEMBER_DECORATE: u32 = 72;
const DECORATION_RELAXED_PRECISION: u32 = 0;

fn shader_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders")
}

/// The files of `dir` with extension `ext`, by file name.
fn files(dir: &Path, ext: &[&str]) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| ext.contains(&e))
        })
        .map(|p| {
            let name = p.file_name().unwrap().to_str().unwrap().to_owned();
            (name, fs::read(&p).unwrap())
        })
        .collect()
}

fn committed_spirv() -> BTreeMap<String, Vec<u8>> {
    files(&shader_dir().join("spv"), &["spv"])
}

fn words(name: &str, bytes: &[u8]) -> Vec<u32> {
    assert_eq!(bytes.len() % 4, 0, "{name}: not a whole number of words");
    let words: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&w| u32::from_le_bytes(w))
        .collect();
    assert_eq!(words.first(), Some(&SPIRV_MAGIC), "{name}: not SPIR-V");
    words
}

fn committed_words(name: &str) -> Vec<u32> {
    let spv = committed_spirv();
    let bytes = spv
        .get(&format!("{name}.spv"))
        .unwrap_or_else(|| panic!("{name}.spv is not committed"));
    words(name, bytes)
}

#[test]
fn every_source_has_committed_spirv() {
    let sources = files(&shader_dir(), &["vert", "frag"]);
    let expected: Vec<String> = sources.keys().map(|s| format!("{s}.spv")).collect();
    let committed: Vec<String> = committed_spirv().into_keys().collect();
    assert!(!expected.is_empty(), "no shader sources");
    assert_eq!(committed, expected);
}

#[test]
fn shaders_match_sources() {
    let missing = ["glslc", "spirv-val"]
        .into_iter()
        .find(|tool| Command::new(tool).arg("--version").output().is_err());
    if let Some(tool) = missing {
        eprintln!("skipped: {tool} is not installed, the committed SPIR-V is not recompiled");
        return;
    }
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("koke-render-shaders");
    let _ = fs::remove_dir_all(&out);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/compile-shaders.sh");
    let status = Command::new(&script)
        .arg(&out)
        .status()
        .unwrap_or_else(|e| panic!("running {}: {e}", script.display()));
    assert!(status.success(), "compile-shaders.sh failed");
    let compiled = files(&out, &["spv"]);
    let committed = committed_spirv();
    assert_eq!(
        compiled.keys().collect::<Vec<_>>(),
        committed.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &compiled {
        assert!(
            committed[name] == *bytes,
            "{name} differs from its source; run scripts/compile-shaders.sh"
        );
    }
}

/// `scripts/compile-shaders.sh` run with stand-ins for glslc and spirv-val, into an
/// OUT_DIR that holds a sentinel `<source>.spv` for each shader source.
struct StubbedCompile {
    stubs: PathBuf,
    out: PathBuf,
}

impl StubbedCompile {
    /// A fresh directory for `case`. The stand-in glslc writes `fake <source>` to its `-o`
    /// file; the stand-in spirv-val rejects the modules whose path ends with `reject`.
    fn new(case: &str, reject: Option<&str>) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("compile-shaders-staging")
            .join(case);
        let _ = fs::remove_dir_all(&root);
        let stubs = root.join("stubs");
        let out = root.join("out");
        fs::create_dir_all(&stubs).unwrap();
        fs::create_dir_all(&out).unwrap();
        let glslc = "#!/bin/sh\nout=\nwhile [ $# -gt 1 ]; do\n  \
                     if [ \"$1\" = -o ]; then out=$2; fi\n  shift\ndone\n\
                     printf 'fake %s' \"$1\" > \"$out\"\n";
        let val = match reject {
            Some(name) => format!(
                "#!/bin/sh\nfor last; do :; done\n\
                 case \"$last\" in *{name}) echo \"rejected $last\" >&2; exit 1;; esac\n"
            ),
            None => "#!/bin/sh\nexit 0\n".to_owned(),
        };
        for (name, body) in [("glslc", glslc), ("spirv-val", val.as_str())] {
            let path = stubs.join(name);
            fs::write(&path, body).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        for source in sources() {
            fs::write(
                out.join(format!("{source}.spv")),
                format!("sentinel {source}"),
            )
            .unwrap();
        }
        Self { stubs, out }
    }

    fn run(&self) -> Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/compile-shaders.sh");
        Command::new(&script)
            .arg(&self.out)
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", self.stubs.display()))
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("running {}: {e}", script.display()))
    }

    /// Every entry of OUT_DIR, by name, with its contents (a directory's are empty).
    fn out_dir(&self) -> BTreeMap<String, String> {
        fs::read_dir(&self.out)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_str().unwrap().to_owned();
                let contents = fs::read_to_string(&path).unwrap_or_default();
                (name, contents)
            })
            .collect()
    }
}

/// The names of the shader sources.
fn sources() -> Vec<String> {
    files(&shader_dir(), &["vert", "frag"])
        .into_keys()
        .collect()
}

/// An OUT_DIR holding `<source>.spv` with `contents(source)` for each source, and nothing
/// else.
fn out_dir_of(contents: impl Fn(&str) -> String) -> BTreeMap<String, String> {
    sources()
        .into_iter()
        .map(|source| (format!("{source}.spv"), contents(&source)))
        .collect()
}

/// B8-02: a module spirv-val rejects leaves the committed SPIR-V as it was: no module of
/// the run, validated or not, replaces one, and no scratch file stays behind.
#[test]
fn compile_shaders_leaves_out_dir_alone_when_validation_fails() {
    let compile = StubbedCompile::new("fail", Some("/encode.frag.spv"));

    let output = compile.run();

    assert!(!output.status.success(), "{output:?}");
    assert_eq!(
        compile.out_dir(),
        out_dir_of(|source| format!("sentinel {source}")),
        "{output:?}"
    );
}

#[test]
fn compile_shaders_replaces_every_module_when_all_pass() {
    let compile = StubbedCompile::new("pass", None);

    let output = compile.run();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        compile.out_dir(),
        out_dir_of(|source| format!("fake {source}")),
        "{output:?}"
    );
}

#[test]
fn shaders_have_no_relaxed_precision() {
    for (name, bytes) in committed_spirv() {
        let words = words(&name, &bytes);
        let mut at = 5;
        while at < words.len() {
            let count = (words[at] >> 16) as usize;
            let opcode = words[at] & 0xffff;
            assert!(count > 0 && at + count <= words.len(), "{name}: malformed");
            let decoration = match opcode {
                OP_DECORATE if count >= 3 => Some(words[at + 2]),
                OP_MEMBER_DECORATE if count >= 4 => Some(words[at + 3]),
                _ => None,
            };
            assert_ne!(
                decoration,
                Some(DECORATION_RELAXED_PRECISION),
                "{name}: RelaxedPrecision at word {at}"
            );
            at += count;
        }
    }
}

/// Each stage alone; the stage pairs the pipelines combine are checked by
/// `plan::tests::pipeline_shader_pairs_satisfy_gpu_contract`.
#[test]
fn shaders_satisfy_gpu_contract() {
    for name in committed_spirv().keys() {
        let source = name.trim_end_matches(".spv");
        let stage = if source.ends_with(".vert") {
            ShaderStage::Vertex
        } else {
            ShaderStage::Fragment
        };
        check_shader(&committed_words(source), stage).unwrap_or_else(|e| panic!("{source}: {e}"));
    }
}

/// The members of a module's push constant block: each one's byte offset and its type as
/// GLSL names it (`vec4`, `ivec4`, `uint`, `vec4[3]`…), in order.
fn push_block(name: &str) -> Vec<(u32, String)> {
    const OP_TYPE_INT: u32 = 21;
    const OP_TYPE_FLOAT: u32 = 22;
    const OP_TYPE_VECTOR: u32 = 23;
    const OP_TYPE_ARRAY: u32 = 28;
    const OP_TYPE_STRUCT: u32 = 30;
    const OP_TYPE_POINTER: u32 = 32;
    const OP_CONSTANT: u32 = 43;
    const OP_VARIABLE: u32 = 59;
    const PUSH_CONSTANT: u32 = 9;
    const DECORATION_OFFSET: u32 = 35;
    let words = committed_words(name);
    let mut types: BTreeMap<u32, String> = BTreeMap::new();
    let mut constants: BTreeMap<u32, u32> = BTreeMap::new();
    let mut structs: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut pointers: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
    let mut offsets: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    let mut block = None;
    let mut at = 5;
    while at < words.len() {
        let count = (words[at] >> 16) as usize;
        let op = &words[at..at + count];
        match op[0] & 0xffff {
            OP_TYPE_INT => {
                let name = if op[3] == 1 { "int" } else { "uint" };
                types.insert(op[1], name.to_owned());
            }
            OP_TYPE_FLOAT => {
                types.insert(op[1], "float".to_owned());
            }
            OP_TYPE_VECTOR => {
                let prefix = match types.get(&op[2]).map(String::as_str) {
                    Some("float") => "",
                    Some("int") => "i",
                    Some("uint") => "u",
                    _ => "?",
                };
                types.insert(op[1], format!("{prefix}vec{}", op[3]));
            }
            OP_CONSTANT => {
                constants.insert(op[2], op[3]);
            }
            OP_TYPE_ARRAY => {
                let element = types.get(&op[2]).cloned().unwrap_or_default();
                let length = constants.get(&op[3]).copied().unwrap_or_default();
                types.insert(op[1], format!("{element}[{length}]"));
            }
            OP_TYPE_STRUCT => {
                structs.insert(op[1], op[2..].to_vec());
            }
            OP_TYPE_POINTER => {
                pointers.insert(op[1], (op[2], op[3]));
            }
            OP_VARIABLE if op[3] == PUSH_CONSTANT => {
                block = Some(pointers[&op[1]].1);
            }
            OP_MEMBER_DECORATE if op[3] == DECORATION_OFFSET => {
                offsets.insert((op[1], op[2]), op[4]);
            }
            _ => {}
        }
        at += count;
    }
    let block = block.unwrap_or_else(|| panic!("{name} has no push constant block"));
    structs[&block]
        .iter()
        .enumerate()
        .map(|(member, ty)| (offsets[&(block, member as u32)], types[ty].clone()))
        .collect()
}

/// The members of `block` from byte `from` on.
fn from(block: &[(u32, String)], from: u32) -> Vec<(u32, &str)> {
    block
        .iter()
        .filter(|(offset, _)| *offset >= from)
        .map(|(offset, ty)| (*offset, ty.as_str()))
        .collect()
}

/// D1's L0 (ADR-029 decision 24, m5b-tables 4.5.6.1): the stages' blocks put the decode
/// (three vec4 rows, the ivec4, two vec4) at 64 in texture_color.frag and at 160 in
/// plane_color.frag, and the adaptation alone (vec2, uint, uint) at 192 in crossfade_adapt.frag
/// and at 240 in mesh_adapt.frag; what comes before is the block each extends, member for
/// member; the last byte is the 160th, 256th, 208th and 256th. plan::color's tests push the
/// same offsets.
#[test]
fn color_blocks_sit_where_the_frozen_abi_puts_them() {
    let decode = |b: u32| {
        vec![
            (b, "vec4[3]"),
            (b + 48, "ivec4"),
            (b + 64, "vec4"),
            (b + 80, "vec4"),
        ]
    };
    let adapt = |b: u32| vec![(b, "vec2"), (b + 8, "uint"), (b + 12, "uint")];
    let cases = [
        ("texture_color.frag", "texture.frag", 64, decode(64), 160),
        ("plane_color.frag", "plane.frag", 160, decode(160), 256),
        (
            "crossfade_adapt.frag",
            "crossfade.frag",
            192,
            adapt(192),
            208,
        ),
        ("mesh_adapt.frag", "mesh.vert", 240, adapt(240), 256),
    ];
    for (shader, extends, at, expected, end) in cases {
        let block = push_block(shader);
        assert_eq!(from(&block, at), expected, "{shader}");
        let mut base = push_block(extends);
        if shader == "texture_color.frag" {
            // Push::limit_picture_rows uses the quad's padding before decode.
            base.push((56, String::from("uint")));
        }
        assert_eq!(
            &block[..base.len()],
            &base[..],
            "{shader} extends {extends}"
        );
        assert_eq!(block.len(), base.len() + expected.len(), "{shader}");
        let (last, ty) = block.last().unwrap();
        let size = match ty.as_str() {
            "vec4" | "ivec4" => 16,
            "uint" => 4,
            other => panic!("{other}"),
        };
        assert_eq!(last + size, end, "{shader}'s last byte");
    }
}

/// D2's L0: the tone-mapped capture's branch leaves encode.frag's block as it was (the
/// adaptation's block is read from the matrix's first row, byte 16, as plan's `EncodePush`
/// pushes it), so the SDR and PQ encodes push and read the same bytes; the origin stays at
/// 64 and the warp after it.
#[test]
fn the_encode_block_keeps_its_layout() {
    let block = push_block("encode.frag");
    let block: Vec<(u32, &str)> = block.iter().map(|(o, t)| (*o, t.as_str())).collect();
    assert_eq!(
        block,
        [
            (0, "float"),
            (4, "uint"),
            (8, "float"),
            (12, "uint"), // Dither maximum occupies the former padding word.
            (16, "vec4[3]"),
            (64, "ivec2"),
            (72, "uint"),
            (76, "float"),
            (80, "vec2"),
            (88, "float"),
        ]
    );
}

/// scanout_texture.frag reads the quad as texture.frag does, then the encode's block (as
/// encode.frag's up to its matrix) from byte 64.
#[test]
fn the_scanout_texture_block_is_the_quad_then_the_encode() {
    let block = push_block("scanout_texture.frag");
    let quad = push_block("texture.frag");
    assert_eq!(block[..quad.len()], quad[..]);
    let encode: Vec<(u32, String)> = push_block("encode.frag")
        .into_iter()
        .take_while(|(at, _)| *at < 64)
        .map(|(at, ty)| (at + 64, ty))
        .collect();
    assert_eq!(block[quad.len()..], encode[..]);
}
