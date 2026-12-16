// SPDX-License-Identifier: GPL-3.0-or-later
//! The config.toml values a declaration of version 4 may name by their paths (m7-plan 4.2 and
//! 12 の 9, its recommendation (b), followed until the user answers): a program's
//! `IrSymbol::Config` reads a number or a bool (1 or 0), and a driven value's
//! `EffectMotion::FromConfig` an animation (its duration and curve). kokeWM resolves them (when
//! an effect starts, or every frame), so that config.toml keeps working without the host and
//! without C#; a path not in [`SYMBOLS`], or of another kind, refuses the declaration.
//!
//! The table is the contract's vocabulary of paths; the values are the app's (its
//! `config::animations` and `config::effects` read them). Should the user choose (a) instead
//! (kokeWM hands the host a copy of the configuration and the default package declares again
//! on each reload), this module and the symbols that use it go, and nothing else here changes.

/// What a config.toml value is.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ConfigKind {
    /// A number.
    Number,
    /// A bool: 1 or 0 as a program's input.
    Bool,
    /// A `"#RRGGBB"` or `"#RRGGBBAA"` colour (an overview's background; wave O).
    Colour,
    /// `"none"` (0 ms) or a table of `duration_ms` and `curve`.
    Animation,
}

/// One value a declaration may name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ConfigSymbol {
    /// Its path: the section, then the key (and an inline table's key).
    pub path: &'static str,
    /// What it is.
    pub kind: ConfigKind,
}

const fn symbol(path: &'static str, kind: ConfigKind) -> ConfigSymbol {
    ConfigSymbol { path, kind }
}

/// Every path a declaration may name (`[animations]`'s window changes, `[effects.wobbly]` and
/// `[effects.cube]`; the keys config.toml has, data/skel/config.toml documents).
pub const SYMBOLS: &[ConfigSymbol] = &[
    symbol("animations.open", ConfigKind::Animation),
    symbol("animations.open.duration_ms", ConfigKind::Number),
    symbol("animations.close", ConfigKind::Animation),
    symbol("animations.close.duration_ms", ConfigKind::Number),
    symbol("animations.minimize", ConfigKind::Animation),
    symbol("animations.minimize.duration_ms", ConfigKind::Number),
    symbol("animations.group_switch", ConfigKind::Animation),
    symbol("animations.group_switch.duration_ms", ConfigKind::Number),
    symbol("effects.wobbly.enabled", ConfigKind::Bool),
    symbol("effects.wobbly.friction", ConfigKind::Number),
    symbol("effects.wobbly.spring_k", ConfigKind::Number),
    symbol("effects.cube.zoom", ConfigKind::Number),
    symbol("effects.cube.light", ConfigKind::Bool),
    symbol("effects.cube.opening", ConfigKind::Animation),
    symbol("effects.cube.opening.duration_ms", ConfigKind::Number),
    symbol("effects.cube.speed_spin_horiz", ConfigKind::Number),
    symbol("effects.cube.speed_spin_vert", ConfigKind::Number),
    symbol("effects.cube.speed_zoom", ConfigKind::Number),
    symbol("effects.cube.background", ConfigKind::Colour),
];

/// The kind of the value at `path`; `None`: no value a declaration may name.
pub fn kind_of(path: &str) -> Option<ConfigKind> {
    SYMBOLS.iter().find(|s| s.path == path).map(|s| s.kind)
}

#[cfg(test)]
mod tests;
