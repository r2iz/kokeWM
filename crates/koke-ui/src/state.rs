// SPDX-License-Identifier: GPL-3.0-or-later
//! The states a decoration switches on without asking its host (m6-plan 3.59, 3.60, 4.3a):
//! a tree's [`StateSpace`] of up to 8 atoms, a window's [`Combination`] of their values, and
//! the [`Mask`]s of combinations its nodes' presence, cases and insets cases hold in.

use crate::limits;

/// An atom kokeWM knows of a window (m6-plan 4.3a, the meaning of the atoms).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StateAtom {
    /// The pointer is on the decoration (not its client area).
    Hovered,
    /// A button is held on the decoration.
    Pressed,
    /// The policy's window focus.
    Focused,
    /// Maximized.
    Maximized,
    /// Fullscreen (a fullscreen window draws no decoration).
    Fullscreen,
    /// A snap zone's result touches the usable area's left edge.
    SnappedLeft,
    /// … its right edge.
    SnappedRight,
    /// … its top edge.
    SnappedTop,
    /// … its bottom edge.
    SnappedBottom,
    /// In an interactive move.
    Moving,
    /// In an interactive resize.
    Resizing,
    /// An activation was not granted, and no focus since.
    Urgent,
    /// The window is xwayland-satellite's.
    Xwayland,
    /// The window itself is shared: a window cast of it, or a capture session of it that is
    /// not a cursor's (never a monitor's). No window state; never in the state word of a UI
    /// fill ([`StateSet::fill_bits`]).
    Captured,
    /// The window has a resolved app icon.
    HasIcon,
}

impl StateAtom {
    /// Every atom, in their order.
    pub const ALL: [StateAtom; 15] = [
        Self::Hovered,
        Self::Pressed,
        Self::Focused,
        Self::Maximized,
        Self::Fullscreen,
        Self::SnappedLeft,
        Self::SnappedRight,
        Self::SnappedTop,
        Self::SnappedBottom,
        Self::Moving,
        Self::Resizing,
        Self::Urgent,
        Self::Xwayland,
        Self::Captured,
        Self::HasIcon,
    ];

    /// Whether it is a window state, the atoms a configure changes (and insets may follow).
    pub fn is_window_state(self) -> bool {
        matches!(
            self,
            Self::Maximized
                | Self::Fullscreen
                | Self::SnappedLeft
                | Self::SnappedRight
                | Self::SnappedTop
                | Self::SnappedBottom
        )
    }

    fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

/// A set of [`StateAtom`]s: the ones that hold of a window.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct StateSet(u16);

impl StateSet {
    /// The set of `atoms`.
    pub fn of(atoms: impl IntoIterator<Item = StateAtom>) -> Self {
        let mut set = Self::default();
        for atom in atoms {
            set.set(atom, true);
        }
        set
    }

    /// The set as bits: bit n − 1 holds when the n-th atom of [`StateAtom::ALL`] does (the
    /// contract's `UiStateAtom` n).
    pub fn bits(self) -> u16 {
        self.0
    }

    /// The state word a UI fill's shader reads (ABI version 1, m7-plan 4.7): bit n − 1 for the
    /// contract's `UiStateAtom` n of stage 3 (1 HOVERED – 13 XWAYLAND).
    pub fn fill_bits(self) -> u16 {
        self.0 & ((StateAtom::Xwayland.bit() << 1) - 1)
    }

    /// Whether `atom` holds.
    pub fn contains(self, atom: StateAtom) -> bool {
        self.0 & atom.bit() != 0
    }

    /// Makes `atom` hold or not.
    pub fn set(&mut self, atom: StateAtom, holds: bool) {
        if holds {
            self.0 |= atom.bit();
        } else {
            self.0 &= !atom.bit();
        }
    }
}

/// Which of a window's texts a matcher reads.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MatchField {
    /// The title (cut to [`limits::TITLE_BYTES`]).
    Title,
    /// The app id.
    AppId,
}

/// How a matcher compares.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MatchKind {
    /// The whole text is the pattern.
    Exact,
    /// The text starts with the pattern.
    Prefix,
    /// `*` is any run of characters, `?` one character; every other character itself.
    Glob,
}

/// An atom of a window's title or app id.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Matcher {
    /// What it reads.
    pub field: MatchField,
    /// How it compares.
    pub kind: MatchKind,
    /// At most [`limits::MAX_PATTERN`] bytes.
    pub pattern: String,
}

impl Matcher {
    /// Whether it holds of `facts`.
    pub fn holds(&self, facts: &WindowFacts<'_>) -> bool {
        let text = match self.field {
            MatchField::Title => facts.title(),
            MatchField::AppId => facts.app_id,
        };
        match self.kind {
            MatchKind::Exact => text == self.pattern,
            MatchKind::Prefix => text.starts_with(self.pattern.as_str()),
            MatchKind::Glob => glob(&self.pattern, text),
        }
    }
}

/// `*` and `?` over Unicode scalar values, the greedy way: one star to go back to, so the
/// work is bounded by the product of the lengths.
fn glob(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(&c) if c == '?' || c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((sp, st)) => {
                    p = sp + 1;
                    t = st + 1;
                    star = Some((sp, st + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// An atom of a state space.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Atom {
    /// A state kokeWM knows.
    State(StateAtom),
    /// A match of the title or the app id.
    Matcher(Matcher),
}

impl Atom {
    /// Its value for `facts`.
    pub fn holds(&self, facts: &WindowFacts<'_>) -> bool {
        match self {
            Self::State(atom) => facts.states.contains(*atom),
            Self::Matcher(matcher) => matcher.holds(facts),
        }
    }
}

/// What kokeWM knows of a window that a decoration may read: the atoms that hold, its title
/// and its app id.
#[derive(Copy, Clone, Debug, Default)]
pub struct WindowFacts<'a> {
    /// The atoms that hold.
    pub states: StateSet,
    /// Its title, whole (read cut to [`limits::TITLE_BYTES`]).
    pub title: &'a str,
    /// Its app id.
    pub app_id: &'a str,
}

impl<'a> WindowFacts<'a> {
    /// The title as the decoration reads it: cut to [`limits::TITLE_BYTES`] at a character's
    /// boundary.
    pub fn title(&self) -> &'a str {
        cut(self.title, limits::TITLE_BYTES)
    }
}

fn cut(text: &str, bytes: usize) -> &str {
    if text.len() <= bytes {
        return text;
    }
    let mut end = bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// One of a space's combinations of its atoms' values: bit `j` is atom `j`'s value.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Combination(pub u8);

/// A tree's atoms, at most [`limits::MAX_ATOMS`], in the host's order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct StateSpace {
    /// The atoms.
    pub atoms: Vec<Atom>,
}

impl StateSpace {
    /// How many combinations it has (`2^atoms`).
    pub fn combinations(&self) -> usize {
        1 << self.atoms.len().min(limits::MAX_ATOMS)
    }

    /// The combination of `facts`.
    pub fn combination(&self, facts: &WindowFacts<'_>) -> Combination {
        let bits = self
            .atoms
            .iter()
            .take(limits::MAX_ATOMS)
            .enumerate()
            .filter(|(_, atom)| atom.holds(facts))
            .fold(0u8, |bits, (j, _)| bits | (1 << j));
        Combination(bits)
    }
}

/// A set of a space's combinations: bit `i` (byte `i / 8`, bit `i % 8`, least significant
/// first) stands for combination `i`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Mask(pub [u8; 32]);

impl Mask {
    /// Every combination.
    pub const ALL: Self = Self([0xFF; 32]);
    /// No combination.
    pub const NONE: Self = Self([0; 32]);

    /// The set of `combinations`.
    pub fn of(combinations: impl IntoIterator<Item = u8>) -> Self {
        let mut mask = Self::NONE;
        for c in combinations {
            mask.0[usize::from(c / 8)] |= 1 << (c % 8);
        }
        mask
    }

    /// Whether it holds `combination`.
    pub fn holds(&self, combination: Combination) -> bool {
        self.0[usize::from(combination.0 / 8)] & (1 << (combination.0 % 8)) != 0
    }

    /// Whether it holds a combination past a space of `atoms` atoms.
    pub fn past(&self, atoms: usize) -> bool {
        let n = 1usize << atoms.min(limits::MAX_ATOMS);
        (n..256).any(|c| self.0[c / 8] & (1 << (c % 8)) != 0)
    }

    /// Whether its combinations differ only in the atoms of `space` for which `free` holds:
    /// flipping any other atom never changes whether it holds.
    pub fn depends_only_on(&self, space: &StateSpace, free: impl Fn(&Atom) -> bool) -> bool {
        let n = space.combinations();
        space
            .atoms
            .iter()
            .enumerate()
            .filter(|(_, a)| !free(a))
            .all(|(j, _)| {
                (0..n).all(|c| {
                    let flipped = c ^ (1 << j);
                    self.holds(Combination(c as u8)) == self.holds(Combination(flipped as u8))
                })
            })
    }
}

/// A style override that applies in the combinations of its mask; a node's first that
/// holds applies (m6-plan 4.3a).
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    /// Where it applies.
    pub when: Mask,
    /// What it sets.
    pub style: crate::Style,
}
