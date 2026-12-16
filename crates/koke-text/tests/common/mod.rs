// SPDX-License-Identifier: GPL-3.0-or-later
//! The bundled test fonts (tests/fonts/README.md): no test reads the system's fonts
//! (m6-plan 6.5).

use std::path::{Path, PathBuf};

use koke_text::{FontFamily, FontLibrary, Overflow, TextStyle, Typesetter};

/// The bundled fonts' directory.
pub fn fonts_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fonts")
}

/// The bundled fonts under `ja-JP`.
pub fn library() -> FontLibrary {
    FontLibrary::from_dirs([fonts_dir()], "ja_JP.UTF-8")
}

/// A typesetter of the bundled fonts with the default limits.
#[allow(dead_code, reason = "the loop's test sets text on the worker only")]
pub fn typesetter() -> Typesetter {
    Typesetter::load(&library(), koke_text::WorkerLimits::default().typesetter)
}

/// WF's title: sans-serif 20 px, regular, ellipsized.
pub fn title() -> TextStyle {
    TextStyle::new(FontFamily::SansSerif, 20.0, 400, Overflow::Ellipsis)
}
