// SPDX-License-Identifier: GPL-3.0-or-later
//! What a trial marker guards (m7-plan 4.7's 試用中の印; CX2-12, J-5408, J-5538): a built-in
//! heavy effect by its name, or a user's shader by its key, each told back from its name
//! alone, so that a start settles every marker before any declaration arrives. Pure.
//!
//! A user's shader is named `user-<64 lowercase hex>`: the SHA-256 of the words the policy
//! declared (4.7's original key, not the checker's output), so that the copy of the
//! declarations, the quarantine and the policy's references all name it alike.

use std::fmt;

/// The prefix of a user's shader's name.
const USER: &str = "user-";

/// A built-in heavy effect the markers guard: a name of its own, a file name in the trial
/// directory (`a`–`z`, `0`–`9`, `-`; never `proven`, `quarantined` or one starting `user-`).
pub(crate) trait BuiltinEffect: Copy + Ord + fmt::Debug + 'static {
    /// Every built-in effect.
    const ALL: &'static [Self];

    /// Its name.
    fn name(self) -> &'static str;

    /// The effect of `name`.
    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|e| e.name() == name)
    }
}

/// What a trial guards: a built-in effect, or a user's shader by its key (the SHA-256 of its
/// declared words).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum TrialKey<E> {
    Builtin(E),
    User([u8; 32]),
}

impl<E> From<E> for TrialKey<E> {
    fn from(effect: E) -> Self {
        Self::Builtin(effect)
    }
}

impl<E: BuiltinEffect> TrialKey<E> {
    /// The key `name` names: a built-in effect's name, or `user-` and 64 lowercase hex digits.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name.strip_prefix(USER) {
            Some(hex) => user_key(hex).map(Self::User),
            None => E::from_name(name).map(Self::Builtin),
        }
    }
}

/// Whether `name` is in the user shaders' namespace (`user-…`), whether or not it is a
/// well-formed name of one.
pub(crate) fn is_user_name(name: &str) -> bool {
    name.starts_with(USER)
}

/// The key of 64 lowercase hex digits `hex`.
fn user_key(hex: &str) -> Option<[u8; 32]> {
    let digits = hex.as_bytes();
    if digits.len() != 64 {
        return None;
    }
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let mut key = [0; 32];
    for (byte, [high, low]) in key.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = digit(*high)? << 4 | digit(*low)?;
    }
    Some(key)
}

impl<E: BuiltinEffect> fmt::Display for TrialKey<E> {
    /// Its name: the built-in effect's, or `user-<64 lowercase hex>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Builtin(effect) => f.write_str(effect.name()),
            Self::User(key) => {
                f.write_str(USER)?;
                key.iter().try_for_each(|b| write!(f, "{b:02x}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BuiltinEffect, TrialKey, is_user_name};

    #[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Fx {
        Zap,
        Expo,
    }

    impl BuiltinEffect for Fx {
        const ALL: &'static [Self] = &[Self::Zap, Self::Expo];

        fn name(self) -> &'static str {
            match self {
                Self::Zap => "zap",
                Self::Expo => "expo",
            }
        }
    }

    fn key() -> [u8; 32] {
        std::array::from_fn(|i| (i as u8).wrapping_mul(37) ^ 0xa5)
    }

    #[test]
    fn a_key_reads_back_from_its_name() {
        for k in [
            TrialKey::Builtin(Fx::Zap),
            TrialKey::Builtin(Fx::Expo),
            TrialKey::User(key()),
            TrialKey::User([0; 32]),
            TrialKey::User([0xff; 32]),
        ] {
            assert_eq!(TrialKey::<Fx>::from_name(&k.to_string()), Some(k), "{k}");
        }
    }

    #[test]
    fn a_users_name_is_64_lowercase_hex_digits() {
        let name = TrialKey::<Fx>::User([0xab; 32]).to_string();
        assert_eq!(name, format!("user-{}", "ab".repeat(32)));
        assert!(name.len() == 69 && is_user_name(&name));
    }

    /// A name in the users' namespace that is no key's (a digit too few or too many, an
    /// uppercase or non-hex digit, nothing after the prefix) names nothing.
    #[test]
    fn a_malformed_users_name_names_nothing() {
        let good = TrialKey::<Fx>::User(key()).to_string();
        let upper = good.to_uppercase().replacen("USER-", "user-", 1);
        let short = &good[..good.len() - 1];
        let long = format!("{good}0");
        let not_hex = format!("user-{}", "g".repeat(64));
        for bad in [short, &long, &upper, &not_hex, "user-", "user", "zap2"] {
            assert_eq!(TrialKey::<Fx>::from_name(bad), None, "{bad}");
        }
        assert!(is_user_name(&upper) && is_user_name("user-"));
        assert!(!is_user_name("zap"));
    }
}
