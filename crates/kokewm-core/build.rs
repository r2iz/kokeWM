// SPDX-License-Identifier: GPL-3.0-or-later
//! Refuses to build with an agent consent panel that is not what its C# sources make.

#[path = "panel/freshness.rs"]
mod freshness;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    // Cargo runs it in the package's directory.
    let root = Path::new("../..");
    for path in freshness::watched() {
        println!("cargo::rerun-if-changed={}", root.join(path).display());
    }
    println!("cargo::rerun-if-changed=panel/freshness.rs");
    if let Err(stale) = freshness::check(root) {
        println!("cargo::error={stale}; run scripts/agent-panel.sh regen (it needs the .NET SDK)");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
