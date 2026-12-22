// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether `generated/panel.rs` is what its C# sources make, without .NET: `build.rs` runs it,
//! so that no build embeds a stale panel. It compares the digests the generator wrote in the
//! file's head (Koke.AgentPanel.Generator/Freshness.cs). CI generates the file again.

use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use sha2::{Digest as _, Sha256};

pub const GENERATED: &str = "crates/kokewm-core/panel/generated/panel.rs";
/// The generator's `Freshness.Notice`: the digests cover nothing before them.
const NOTICE: &str = "\
// SPDX-License-Identifier: GPL-3.0-or-later
// Generated from crates/kokewm-core/panel/Koke.AgentPanel by scripts/agent-panel.sh regen.
// Do not edit.
";
const FILES: [&str; 2] = [
    "crates/kokewm-core/panel/Directory.Build.props",
    "policy/Koke.Policy.Sdk/Animation.cs",
];
const DIRECTORIES: [&str; 3] = [
    "crates/kokewm-core/panel/Koke.AgentPanel",
    "crates/kokewm-core/panel/Koke.AgentPanel.Generator",
    "policy/Koke.Policy.Sdk/Ui",
];

#[derive(Debug)]
pub enum Stale {
    Io(PathBuf, io::Error),
    Header,
    Source,
    Body,
}

impl fmt::Display for Stale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(path, error) => write!(f, "{}: {error}", path.display()),
            Self::Header => write!(f, "{GENERATED} does not begin as the generator writes it"),
            Self::Source => write!(f, "{GENERATED} is older than its C# sources"),
            Self::Body => write!(f, "{GENERATED} was edited by hand"),
        }
    }
}

/// What the generated file depends on, from the repository's root.
pub fn watched() -> impl Iterator<Item = &'static str> {
    FILES.into_iter().chain(DIRECTORIES).chain([GENERATED])
}

pub fn check(root: &Path) -> Result<(), Stale> {
    let text = String::from_utf8(read(&root.join(GENERATED))?).map_err(|_| Stale::Header)?;
    let rest = text
        .strip_prefix(NOTICE)
        .and_then(|rest| rest.strip_prefix("// source-sha256: "))
        .ok_or(Stale::Header)?;
    let (source, rest) = rest.split_once("\n// body-sha256: ").ok_or(Stale::Header)?;
    let (body_digest, body) = rest.split_once('\n').ok_or(Stale::Header)?;
    if source != source_digest(root)? {
        return Err(Stale::Source);
    }
    if body_digest != hex(&Sha256::digest(body.as_bytes())) {
        return Err(Stale::Body);
    }
    Ok(())
}

/// Of each input in the order of its path's bytes: the path and the content, each after its
/// length.
pub fn source_digest(root: &Path) -> Result<String, Stale> {
    let mut inputs: Vec<String> = FILES.map(str::to_owned).into();
    for directory in DIRECTORIES {
        sources(root, directory, &mut inputs)?;
    }
    inputs.sort_unstable();
    let mut hash = Sha256::new();
    for path in inputs {
        let content = read(&root.join(&path))?;
        for part in [path.as_bytes(), &content] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
    }
    Ok(hex(&hash.finalize()))
}

fn sources(root: &Path, directory: &str, into: &mut Vec<String>) -> Result<(), Stale> {
    let full = root.join(directory);
    let failed = |error| Stale::Io(full.clone(), error);
    for entry in fs::read_dir(&full).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let path = format!("{directory}/{name}");
        if entry.file_type().map_err(failed)?.is_dir() {
            if !matches!(name, "bin" | "obj") {
                sources(root, &path, into)?;
            }
        } else if name.ends_with(".cs") || name.ends_with(".csproj") {
            into.push(path);
        }
    }
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>, Stale> {
    fs::read(path).map_err(|error| Stale::Io(path.to_owned(), error))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
