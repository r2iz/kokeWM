// SPDX-License-Identifier: GPL-3.0-or-later
//! The oracle of the element commits (tests only; judgment-log 146.1): the Debug-text commit
//! they replaced ([`old_debug_commit`]), the bytes a value feeds ([`stream`]), the values one
//! leaf away from a value ([`Moved`]), and the checks that the bits tell apart exactly what
//! the old text did ([`assert_drawn_bits`], [`assert_commits_like`]).

use std::fmt::Debug;
use std::hash::{DefaultHasher, Hasher};

use koke_color::{
    AdaptKind, AdaptTarget, BufferFormat, ImageDescription, Luminances, NamedPrimaries, Nits,
    OutputAdapt, ParametricParams, PrimariesParam, Representation, SurfaceColorState,
    SurfaceDecode, TargetGamut, Tf,
};
use koke_geom::{Affine2, Homography, Point, Rect, Size};
use koke_render::ops::{BlendMode, SqueezeLead, TextureColor, UserValues};
use koke_render::{UserDrawKey, UserVertex};
use koke_ui::Anchor;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::Rectangle;

use super::{DrawnBits, commit_of};
use crate::elements::effect::{
    GlassBlur, GradientFill, GradientLine, MeshEffect, MeshPart, MeshShape, PlaneEffect, Radii,
    RoundedArea, SdfShape, ShapePlace, UserBinding, UserShade,
};
use crate::elements::fold::Piece;
use crate::elements::scene::PostWarp;

/// A hasher that keeps the bytes it is fed.
#[derive(Default)]
pub(crate) struct Recorder(Vec<u8>);

impl Hasher for Recorder {
    fn write(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn finish(&self) -> u64 {
        unreachable!("a recorder is read by the bytes it keeps")
    }
}

/// The bytes `drawn` feeds a hasher.
pub(crate) fn stream(drawn: &impl DrawnBits) -> Vec<u8> {
    let mut recorder = Recorder::default();
    drawn.feed(&mut recorder);
    recorder.0
}

/// The commit of `drawn` before judgment-log 146.1: the hash of its Debug text (the body of
/// `elements::plane::commit_of`, kept as it was).
pub(crate) fn old_debug_commit(drawn: &impl Debug) -> CommitCounter {
    use std::hash::Hash;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{drawn:?}").hash(&mut hasher);
    CommitCounter::from(hasher.finish() as usize)
}

/// Whether a Debug text holds a NaN, whose payloads the text does not tell apart.
fn has_nan(text: &str) -> bool {
    text.contains("NaN")
}

/// Asserts that over `values` the bits tell apart exactly what the Debug text did: two of them
/// feed the same stream if and only if their texts are equal (only "if" where a text holds a
/// NaN), no stream is a proper prefix of another, two commits are equal exactly when the old
/// commits are (with NaN, only "if"), and each commit is the hash of its stream.
pub(crate) fn assert_feeds_like_debug<T: DrawnBits + Debug>(values: &[T]) {
    struct Seen {
        text: String,
        bits: Vec<u8>,
        commit: CommitCounter,
        old: CommitCounter,
    }
    let seen: Vec<Seen> = values
        .iter()
        .map(|value| {
            let bits = stream(value);
            let commit = commit_of(value);
            let mut hasher = DefaultHasher::new();
            hasher.write(&bits);
            assert_eq!(
                commit,
                CommitCounter::from(hasher.finish() as usize),
                "the commit of {value:?} is the hash of its stream"
            );
            Seen {
                text: format!("{value:?}"),
                bits,
                commit,
                old: old_debug_commit(value),
            }
        })
        .collect();
    for (i, a) in seen.iter().enumerate() {
        for b in &seen[i + 1..] {
            let (same_text, same_bits) = (a.text == b.text, a.bits == b.bits);
            let prefix = a.bits.starts_with(&b.bits) || b.bits.starts_with(&a.bits);
            assert!(
                same_bits || !prefix,
                "one stream is a prefix of the other's:\n{}\n{}",
                a.text,
                b.text
            );
            if has_nan(&a.text) || has_nan(&b.text) {
                assert!(
                    !same_bits || same_text,
                    "equal bits, other texts:\n{}\n{}",
                    a.text,
                    b.text
                );
                assert!(
                    a.commit != b.commit || a.old == b.old,
                    "a shared commit the old ones did not share:\n{}\n{}",
                    a.text,
                    b.text
                );
            } else {
                assert_eq!(
                    same_bits, same_text,
                    "the bits and the text disagree:\n{}\n{}",
                    a.text, b.text
                );
                assert_eq!(
                    a.commit == b.commit,
                    a.old == b.old,
                    "the commits and the old ones disagree:\n{}\n{}",
                    a.text,
                    b.text
                );
            }
        }
    }
}

/// Asserts that over `inputs`, `new` gives two of them one commit exactly when `old` (the
/// formula it replaced) does (only "if" where an input's Debug text holds a NaN).
pub(crate) fn assert_commits_like<T: Debug>(
    inputs: &[T],
    new: impl Fn(&T) -> CommitCounter,
    old: impl Fn(&T) -> CommitCounter,
) {
    let seen: Vec<(String, CommitCounter, CommitCounter)> = inputs
        .iter()
        .map(|input| (format!("{input:?}"), new(input), old(input)))
        .collect();
    for (i, (a, a_new, a_old)) in seen.iter().enumerate() {
        for (b, b_new, b_old) in &seen[i + 1..] {
            if has_nan(a) || has_nan(b) {
                assert!(
                    a_new != b_new || a_old == b_old,
                    "a shared commit the old formula did not give:\n{a}\n{b}"
                );
            } else {
                assert_eq!(
                    a_new == b_new,
                    a_old == b_old,
                    "the commits and the old formula's disagree:\n{a}\n{b}"
                );
            }
        }
    }
}

/// Values that differ from a value in one leaf of what it draws.
pub(crate) trait Moved: Sized + Clone {
    /// A value of the type: what an `Option` of it moves to from `None`, what a sequence
    /// grows by.
    fn sample() -> Self;

    /// The values that differ from `self` in one leaf, each a step away: a float to its
    /// neighbours, to 0 and −0, to ∞ and to two NaNs; an integer by one and to its extremes;
    /// a flag negated; an `Option` to the other presence and its value moved; an enum to its
    /// other variants (of zeros, whose bits are each other's but for their tags) and its
    /// fields moved; a sequence by one item either way and its items moved.
    fn moved(&self) -> Vec<Self>;
}

/// `base`, a copy of it, its moves, and the moves of its first and last moves: the values
/// [`assert_feeds_like_debug`] compares in pairs (equal ones, one leaf apart, two apart).
pub(crate) fn neighbourhood<T: Moved>(base: &T) -> Vec<T> {
    let moves = base.moved();
    let mut out = vec![base.clone(), base.clone()];
    if let Some(first) = moves.first() {
        out.extend(first.moved());
    }
    if let Some(last) = moves.last() {
        out.extend(last.moved());
    }
    out.extend(moves);
    out
}

/// Asserts that each move of `base` changes its Debug text (the move changes what the old
/// commit saw), its stream and its commit.
pub(crate) fn assert_each_move_is_seen<T: Moved + DrawnBits + Debug>(base: &T) {
    let (text, bits, commit) = (format!("{base:?}"), stream(base), commit_of(base));
    let moves = base.moved();
    assert!(!moves.is_empty(), "{text} moves");
    for moved in moves {
        let moved_text = format!("{moved:?}");
        assert_ne!(moved_text, text, "a move changes what is drawn");
        assert_ne!(stream(&moved), bits, "a move is fed:\n{text}\n{moved_text}");
        assert_ne!(
            commit_of(&moved),
            commit,
            "a move changes the commit:\n{text}\n{moved_text}"
        );
    }
}

/// Both checks: each move of `base` is seen, and its neighbourhood feeds like its Debug text.
pub(crate) fn assert_drawn_bits<T: Moved + DrawnBits + Debug>(base: &T) {
    assert_each_move_is_seen(base);
    assert_feeds_like_debug(&neighbourhood(base));
}

/// Fills a struct's moves: each field's moves in a copy of `$value`, the struct destructured
/// whole so that a field added later does not compile until it is moved too.
macro_rules! moved_fields {
    ($value:expr, $ty:ident { $($field:ident),+ $(,)? }) => {{
        let value = $value;
        let $ty { $($field: _),+ } = value;
        let mut out = Vec::new();
        $(for moved in $crate::elements::commit::oracle::Moved::moved(&value.$field) {
            out.push($ty { $field: moved, ..value.clone() });
        })+
        out
    }};
}
pub(crate) use moved_fields;

/// A float's moves: its neighbours, 0 and −0, ±∞ and two NaNs, but itself.
macro_rules! moved_float {
    ($($ty:ty),+) => {
        $(impl Moved for $ty {
            fn sample() -> Self {
                1.5
            }

            fn moved(&self) -> Vec<Self> {
                let nan = <$ty>::NAN;
                let mut out = vec![
                    self.next_up(),
                    self.next_down(),
                    0.0,
                    -0.0,
                    <$ty>::INFINITY,
                    nan,
                    <$ty>::from_bits(nan.to_bits() ^ 1),
                ];
                out.retain(|m| m.to_bits() != self.to_bits());
                out.sort_by_key(|m| m.to_bits());
                out.dedup_by_key(|m| m.to_bits());
                out
            }
        })+
    };
}

moved_float!(f32, f64);

/// The pool of an `f64` alone: its own moves and the values whose shortest texts are long or
/// in exponent form.
pub(crate) const F64_POOL: [f64; 16] = [
    0.0,
    -0.0,
    0.5,
    1.0,
    -1.0,
    1e-7,
    1e300,
    f64::MIN_POSITIVE,
    5e-324,
    f64::MAX,
    f64::INFINITY,
    f64::NEG_INFINITY,
    1.0f64.next_up(),
    1.0f64.next_down(),
    f64::NAN,
    123_456_789.125,
];

/// The pool of an `f32` alone, as [`F64_POOL`].
pub(crate) const F32_POOL: [f32; 16] = [
    0.0,
    -0.0,
    0.5,
    1.0,
    -1.0,
    1e-7,
    1e30,
    f32::MIN_POSITIVE,
    1e-45,
    f32::MAX,
    f32::INFINITY,
    f32::NEG_INFINITY,
    1.0f32.next_up(),
    1.0f32.next_down(),
    f32::NAN,
    12_345.125,
];

macro_rules! moved_integer {
    ($($ty:ty),+) => {
        $(impl Moved for $ty {
            fn sample() -> Self {
                7
            }

            fn moved(&self) -> Vec<Self> {
                let mut out = vec![self.wrapping_add(1), 0, <$ty>::MAX, <$ty>::MIN];
                out.retain(|m| m != self);
                out.sort_unstable();
                out.dedup();
                out
            }
        })+
    };
}

moved_integer!(u8, u32, u64, usize, i32, i64);

impl Moved for bool {
    fn sample() -> Self {
        true
    }

    fn moved(&self) -> Vec<Self> {
        vec![!self]
    }
}

impl<T: Moved, const N: usize> Moved for [T; N] {
    fn sample() -> Self {
        std::array::from_fn(|_| T::sample())
    }

    fn moved(&self) -> Vec<Self> {
        let mut out = Vec::new();
        for (i, item) in self.iter().enumerate() {
            for moved in item.moved() {
                let mut value = self.clone();
                value[i] = moved;
                out.push(value);
            }
        }
        out
    }
}

impl<T: Moved> Moved for Vec<T> {
    fn sample() -> Self {
        vec![T::sample()]
    }

    fn moved(&self) -> Vec<Self> {
        let mut out = Vec::new();
        for (i, item) in self.iter().enumerate() {
            for moved in item.moved() {
                let mut value = self.clone();
                value[i] = moved;
                out.push(value);
            }
        }
        if let Some((_, shorter)) = self.split_last() {
            out.push(shorter.to_vec());
        }
        let mut longer = self.clone();
        longer.push(T::sample());
        out.push(longer);
        out
    }
}

impl<T: Moved> Moved for Option<T> {
    fn sample() -> Self {
        Some(T::sample())
    }

    fn moved(&self) -> Vec<Self> {
        match self {
            None => vec![Some(T::sample())],
            Some(value) => std::iter::once(None)
                .chain(value.moved().into_iter().map(Some))
                .collect(),
        }
    }
}

macro_rules! moved_tuple {
    ($(($($i:tt $t:ident),+)),+ $(,)?) => {
        $(impl<$($t: Moved),+> Moved for ($($t,)+) {
            fn sample() -> Self {
                ($($t::sample(),)+)
            }

            fn moved(&self) -> Vec<Self> {
                let mut out = Vec::new();
                $(for moved in self.$i.moved() {
                    let mut value = self.clone();
                    value.$i = moved;
                    out.push(value);
                })+
                out
            }
        })+
    };
}

moved_tuple!(
    (0 A, 1 B),
    (0 A, 1 B, 2 C),
    (0 A, 1 B, 2 C, 3 D),
    (0 A, 1 B, 2 C, 3 D, 4 E),
    (0 A, 1 B, 2 C, 3 D, 4 E, 5 F),
    (0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G),
    (0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 I),
);

impl<S> Moved for Point<f64, S> {
    fn sample() -> Self {
        Point::new(1.5, -2.25)
    }

    fn moved(&self) -> Vec<Self> {
        let (x, y) = (self.x(), self.y());
        let mut out: Vec<Self> = x.moved().into_iter().map(|x| Point::new(x, y)).collect();
        out.extend(y.moved().into_iter().map(|y| Point::new(x, y)));
        out
    }
}

impl<S> Moved for Size<f64, S> {
    fn sample() -> Self {
        Size::new(30.5, 20.25).expect("a size")
    }

    fn moved(&self) -> Vec<Self> {
        let (w, h) = (self.w(), self.h());
        let mut out: Vec<Self> = w
            .moved()
            .into_iter()
            .filter_map(|w| Size::new(w, h).ok())
            .collect();
        out.extend(h.moved().into_iter().filter_map(|h| Size::new(w, h).ok()));
        out
    }
}

impl<S> Moved for Rect<f64, S> {
    fn sample() -> Self {
        Rect::from_edges(1.25, 2.5, 40.75, 30.0).expect("a rectangle")
    }

    fn moved(&self) -> Vec<Self> {
        let edges = [self.left(), self.top(), self.right(), self.bottom()];
        edges
            .moved()
            .into_iter()
            .filter_map(|[l, t, r, b]| Rect::from_edges(l, t, r, b).ok())
            .collect()
    }
}

/// A map that is no special case: every entry another value.
const ROWS: [[f64; 3]; 3] = [[1.5, 0.25, 3.0], [-0.5, 2.0, -1.0], [0.001, 0.002, 1.0]];

impl<A, B> Moved for Homography<A, B> {
    fn sample() -> Self {
        Homography::from_rows(ROWS)
    }

    fn moved(&self) -> Vec<Self> {
        self.rows()
            .moved()
            .into_iter()
            .map(Homography::from_rows)
            .collect()
    }
}

impl<S> Moved for Affine2<S> {
    fn sample() -> Self {
        Affine2::from_rows([ROWS[0], ROWS[1]])
    }

    fn moved(&self) -> Vec<Self> {
        self.rows()
            .moved()
            .into_iter()
            .map(Affine2::from_rows)
            .collect()
    }
}

impl Moved for Color32F {
    fn sample() -> Self {
        Color32F::new(0.25, 0.5, 0.125, 0.75)
    }

    fn moved(&self) -> Vec<Self> {
        self.components()
            .moved()
            .into_iter()
            .map(|[r, g, b, a]| Color32F::new(r, g, b, a))
            .collect()
    }
}

impl<K> Moved for Rectangle<i32, K> {
    fn sample() -> Self {
        Rectangle::new((3, -4).into(), (50, 60).into())
    }

    fn moved(&self) -> Vec<Self> {
        [self.loc.x, self.loc.y, self.size.w, self.size.h]
            .moved()
            .into_iter()
            .filter(|[_, _, w, h]| *w >= 0 && *h >= 0)
            .map(|[x, y, w, h]| Rectangle::new((x, y).into(), (w, h).into()))
            .collect()
    }
}

impl Moved for CommitCounter {
    fn sample() -> Self {
        CommitCounter::from(5)
    }

    fn moved(&self) -> Vec<Self> {
        let count = self
            .distance(Some(CommitCounter::default()))
            .expect("past the first");
        count.moved().into_iter().map(CommitCounter::from).collect()
    }
}

impl Moved for Id {
    fn sample() -> Self {
        Id::new()
    }

    fn moved(&self) -> Vec<Self> {
        let text = format!("{self:?}");
        [Id::new(), self.namespaced(3), self.namespaced(4)]
            .into_iter()
            .filter(|id| format!("{id:?}") != text)
            .collect()
    }
}

/// The other values of a type of a few values.
fn others<T: PartialEq + Clone>(value: &T, all: &[T]) -> Vec<T> {
    all.iter().filter(|v| *v != value).cloned().collect()
}

impl Moved for BlendMode {
    fn sample() -> Self {
        BlendMode::Screen
    }

    fn moved(&self) -> Vec<Self> {
        use BlendMode::*;
        others(self, &[Normal, Add, Screen, Multiply])
    }
}

impl Moved for Anchor {
    fn sample() -> Self {
        Anchor::Window
    }

    fn moved(&self) -> Vec<Self> {
        others(self, &[Anchor::Node, Anchor::Window, Anchor::Screen])
    }
}

impl Moved for UserVertex {
    fn sample() -> Self {
        UserVertex::Plane
    }

    fn moved(&self) -> Vec<Self> {
        others(self, &[UserVertex::Plane, UserVertex::Mesh])
    }
}

impl Moved for UserDrawKey {
    fn sample() -> Self {
        UserDrawKey {
            shader: [7; 32],
            vertex: UserVertex::Plane,
        }
    }

    fn moved(&self) -> Vec<Self> {
        let UserDrawKey { shader, vertex } = *self;
        let mut out: Vec<Self> = [0, 31]
            .into_iter()
            .flat_map(|i| {
                shader[i].moved().into_iter().map(move |byte| {
                    let mut shader = shader;
                    shader[i] = byte;
                    UserDrawKey { shader, vertex }
                })
            })
            .collect();
        out.extend(
            vertex
                .moved()
                .into_iter()
                .map(|vertex| UserDrawKey { shader, vertex }),
        );
        out
    }
}

impl Moved for UserValues {
    fn sample() -> Self {
        let values: [f32; 16] = std::array::from_fn(|i| i as f32 * 0.5 - 2.0);
        UserValues::packed(&values, &[], UserVertex::Plane).expect("16 values")
    }

    fn moved(&self) -> Vec<Self> {
        self.get()
            .moved()
            .into_iter()
            .map(|values| UserValues::packed(&values, &[], UserVertex::Plane).expect("16 values"))
            .collect()
    }
}

/// A decode of `tf` and `primaries`, mastered up to `peak` cd/m² over 203 if given.
pub(crate) fn decode(tf: Tf, primaries: NamedPrimaries, peak: Option<f64>) -> SurfaceDecode {
    let nits = |v| Nits::new(v).expect("a luminance");
    let description = ImageDescription::parametric(ParametricParams {
        tf: Some(tf),
        primaries: Some(PrimariesParam::Named(primaries)),
        luminances: peak
            .map(|peak| Luminances::new(nits(0.2), nits(peak), nits(203.0)).expect("luminances")),
        ..ParametricParams::default()
    })
    .expect("a description");
    SurfaceDecode::from_state(&SurfaceColorState {
        description: Some(description),
        representation: Representation::default(),
        format: BufferFormat::Unorm8Rgb,
    })
    .expect("a decode")
}

impl Moved for SurfaceDecode {
    fn sample() -> Self {
        decode(Tf::St2084Pq, NamedPrimaries::Bt2020, None)
    }

    fn moved(&self) -> Vec<Self> {
        let other = decode(Tf::Gamma22, NamedPrimaries::Bt2020, None);
        vec![if other == *self {
            Self::sample()
        } else {
            other
        }]
    }
}

/// The adaptation of `kind` to a target of `limit` and `gamut`, if koke-color makes one: a
/// window of no managed surface adapts by nothing, one of headroom 1 is clamped (a limit of
/// at least 1), one of a PQ surface's is curved (a limit under its 49).
pub(crate) fn adaptation(kind: AdaptKind, limit: f64, gamut: TargetGamut) -> Option<OutputAdapt> {
    let target = AdaptTarget::new(limit, gamut).ok()?;
    let surfaces = match kind {
        AdaptKind::None => vec![],
        AdaptKind::ClampOnly => vec![decode(Tf::Gamma22, NamedPrimaries::Bt2020, Some(203.0))],
        AdaptKind::Curve => vec![SurfaceDecode::sample()],
    };
    Some(OutputAdapt::for_window(target, &surfaces)).filter(|adapt| adapt.kind() == kind)
}

impl Moved for OutputAdapt {
    fn sample() -> Self {
        adaptation(AdaptKind::Curve, 4.0, TargetGamut::Bt2020).expect("a curve")
    }

    fn moved(&self) -> Vec<Self> {
        let (kind, limit, gamut) = (self.kind(), self.target().limit(), self.target().gamut());
        let kinds = others(
            &kind,
            &[AdaptKind::None, AdaptKind::ClampOnly, AdaptKind::Curve],
        )
        .into_iter()
        .map(|kind| (kind, limit, gamut));
        let limits = [limit.next_up(), limit.next_down(), 1.0, 1.5]
            .into_iter()
            .filter(|l| *l != limit)
            .map(|limit| (kind, limit, gamut));
        let gamuts = others(&gamut, &[TargetGamut::Bt709, TargetGamut::Bt2020])
            .into_iter()
            .map(|gamut| (kind, limit, gamut));
        kinds
            .chain(limits)
            .chain(gamuts)
            .filter_map(|(kind, limit, gamut)| adaptation(kind, limit, gamut))
            .collect()
    }
}

impl Moved for Radii {
    fn sample() -> Self {
        Radii([1.0, 2.5, 3.0, 4.75])
    }

    fn moved(&self) -> Vec<Self> {
        self.0.moved().into_iter().map(Radii).collect()
    }
}

impl Moved for RoundedArea {
    fn sample() -> Self {
        RoundedArea {
            rect: Rect::sample(),
            radii: Radii::sample(),
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(self, RoundedArea { rect, radii })
    }
}

impl Moved for TextureColor {
    fn sample() -> Self {
        TextureColor {
            decode: None,
            adapt: Some(OutputAdapt::sample()),
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(self, TextureColor { decode, adapt })
    }
}

impl Moved for PlaneEffect {
    fn sample() -> Self {
        PlaneEffect {
            area: RoundedArea::sample(),
            transform: Homography::sample(),
            tint: [0.5, 0.25, 0.75, 1.0],
            color: TextureColor::sample(),
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(
            self,
            PlaneEffect {
                area,
                transform,
                tint,
                color
            }
        )
    }
}

/// A rectangle of zeros.
fn zero_rect<S>() -> Rect<f64, S> {
    Rect::from_edges(0.0, 0.0, 0.0, 0.0).expect("an empty rectangle")
}

/// The variants of a shape at `area`, of zeros but for it.
fn shape_variants(area: RoundedArea) -> [SdfShape; 4] {
    let clear = Color32F::TRANSPARENT;
    [
        SdfShape::Fill { area, color: clear },
        SdfShape::Border {
            area,
            width: 0.0,
            color: clear,
        },
        SdfShape::Shadow {
            area,
            sigma: 0.0,
            color: clear,
            cutout: None,
        },
        SdfShape::Segment {
            from: Point::new(0.0, 0.0),
            to: Point::new(0.0, 0.0),
            width: 0.0,
            color: clear,
        },
    ]
}

impl Moved for SdfShape {
    fn sample() -> Self {
        SdfShape::Shadow {
            area: RoundedArea::sample(),
            sigma: 4.5,
            color: Color32F::sample(),
            cutout: Some(RoundedArea::sample()),
        }
    }

    fn moved(&self) -> Vec<Self> {
        let (mut out, area): (Vec<Self>, RoundedArea) = match *self {
            SdfShape::Fill { area, color } => {
                let mut out: Vec<Self> = area
                    .moved()
                    .into_iter()
                    .map(|area| SdfShape::Fill { area, color })
                    .collect();
                out.extend(
                    color
                        .moved()
                        .into_iter()
                        .map(|color| SdfShape::Fill { area, color }),
                );
                (out, area)
            }
            SdfShape::Border { area, width, color } => {
                let mut out: Vec<Self> = area
                    .moved()
                    .into_iter()
                    .map(|area| SdfShape::Border { area, width, color })
                    .collect();
                out.extend(width.moved().into_iter().map(|width| SdfShape::Border {
                    area,
                    width,
                    color,
                }));
                out.extend(color.moved().into_iter().map(|color| SdfShape::Border {
                    area,
                    width,
                    color,
                }));
                (out, area)
            }
            SdfShape::Shadow {
                area,
                sigma,
                color,
                cutout,
            } => {
                let shadow = |area, sigma, color, cutout| SdfShape::Shadow {
                    area,
                    sigma,
                    color,
                    cutout,
                };
                let mut out: Vec<Self> = area
                    .moved()
                    .into_iter()
                    .map(|area| shadow(area, sigma, color, cutout))
                    .collect();
                out.extend(
                    sigma
                        .moved()
                        .into_iter()
                        .map(|sigma| shadow(area, sigma, color, cutout)),
                );
                out.extend(
                    color
                        .moved()
                        .into_iter()
                        .map(|color| shadow(area, sigma, color, cutout)),
                );
                out.extend(
                    cutout
                        .moved()
                        .into_iter()
                        .map(|cutout| shadow(area, sigma, color, cutout)),
                );
                (out, area)
            }
            SdfShape::Segment {
                from,
                to,
                width,
                color,
            } => {
                let segment = |from, to, width, color| SdfShape::Segment {
                    from,
                    to,
                    width,
                    color,
                };
                let mut out: Vec<Self> = from
                    .moved()
                    .into_iter()
                    .map(|from| segment(from, to, width, color))
                    .collect();
                out.extend(
                    to.moved()
                        .into_iter()
                        .map(|to| segment(from, to, width, color)),
                );
                out.extend(
                    width
                        .moved()
                        .into_iter()
                        .map(|width| segment(from, to, width, color)),
                );
                out.extend(
                    color
                        .moved()
                        .into_iter()
                        .map(|color| segment(from, to, width, color)),
                );
                (out, RoundedArea::sample())
            }
        };
        let variant = std::mem::discriminant(self);
        out.extend(
            shape_variants(area)
                .into_iter()
                .filter(|v| std::mem::discriminant(v) != variant),
        );
        out
    }
}

impl Moved for ShapePlace {
    fn sample() -> Self {
        ShapePlace {
            map: Homography::sample(),
            clip: Some(Rect::sample()),
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(self, ShapePlace { map, clip })
    }
}

impl Moved for MeshShape {
    fn sample() -> Self {
        MeshShape::Squeeze {
            from: Rect::sample(),
            to: Rect::from_edges(10.0, 20.0, 30.5, 40.25).expect("a rectangle"),
            t: 0.375,
            leads: SqueezeLead::Bottom,
        }
    }

    fn moved(&self) -> Vec<Self> {
        let mut out: Vec<Self> = match *self {
            MeshShape::Bezier(points) => {
                points.moved().into_iter().map(MeshShape::Bezier).collect()
            }
            MeshShape::Squeeze { from, to, t, leads } => {
                let squeeze = |from, to, t| MeshShape::Squeeze { from, to, t, leads };
                let mut out: Vec<Self> = from
                    .moved()
                    .into_iter()
                    .map(|from| squeeze(from, to, t))
                    .collect();
                out.extend(to.moved().into_iter().map(|to| squeeze(from, to, t)));
                out.extend(t.moved().into_iter().map(|t| squeeze(from, to, t)));
                out.push(MeshShape::Squeeze {
                    from,
                    to,
                    t,
                    leads: match leads {
                        SqueezeLead::Bottom => SqueezeLead::Top,
                        SqueezeLead::Top => SqueezeLead::Bottom,
                    },
                });
                out
            }
        };
        let zeros = [
            MeshShape::Bezier([Point::new(0.0, 0.0); 16]),
            MeshShape::Squeeze {
                from: zero_rect(),
                to: zero_rect(),
                t: 0.0,
                leads: SqueezeLead::Bottom,
            },
        ];
        let variant = std::mem::discriminant(self);
        out.extend(
            zeros
                .into_iter()
                .filter(|v| std::mem::discriminant(v) != variant),
        );
        out
    }
}

impl Moved for MeshPart {
    fn sample() -> Self {
        MeshPart {
            u: [0.125, 0.875],
            v: [-0.25, 1.5],
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(self, MeshPart { u, v })
    }
}

impl Moved for Piece {
    fn sample() -> Self {
        Piece {
            part: Moved::sample(),
            map: Moved::sample(),
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(self, Piece { part, map })
    }
}

impl Moved for MeshEffect {
    fn sample() -> Self {
        MeshEffect {
            shape: MeshShape::sample(),
            map: Affine2::sample(),
            part: MeshPart::sample(),
            size: Size::sample(),
            radii: Radii::sample(),
            tint: [0.5, 0.25, 0.75, 1.0],
            adapt: Some(OutputAdapt::sample()),
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(
            self,
            MeshEffect {
                shape,
                map,
                part,
                size,
                radii,
                tint,
                adapt
            }
        )
    }
}

impl Moved for UserBinding {
    fn sample() -> Self {
        UserBinding::Old
    }

    fn moved(&self) -> Vec<Self> {
        use UserBinding::*;
        others(self, &[Clear, Old, Backdrop])
    }
}

impl Moved for UserShade {
    fn sample() -> Self {
        UserShade {
            pipeline: UserDrawKey::sample(),
            time: 2.5,
            scale: 1.25,
            size: [800.0, 600.0, 640.0, 480.0],
            values: UserValues::sample(),
            second: UserBinding::sample(),
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(
            self,
            UserShade {
                pipeline,
                time,
                scale,
                size,
                values,
                second
            }
        )
    }
}

impl Moved for GlassBlur {
    fn sample() -> Self {
        GlassBlur {
            id: 0x1234_5678_9abc_def0,
            region: Rectangle::sample(),
            radius: 12.5,
            saturation: 1.5,
            multiply: [0.5, 0.25, 0.75, 1.0],
            epoch: 3,
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(
            self,
            GlassBlur {
                id,
                region,
                radius,
                saturation,
                multiply,
                epoch
            }
        )
    }
}

impl Moved for GradientLine {
    fn sample() -> Self {
        GradientLine::Radial {
            center: Point::sample(),
            radius: 20.5,
        }
    }

    fn moved(&self) -> Vec<Self> {
        let mut out: Vec<Self> = match *self {
            GradientLine::Linear { from, to } => {
                let mut out: Vec<Self> = from
                    .moved()
                    .into_iter()
                    .map(|from| GradientLine::Linear { from, to })
                    .collect();
                out.extend(
                    to.moved()
                        .into_iter()
                        .map(|to| GradientLine::Linear { from, to }),
                );
                out
            }
            GradientLine::Radial { center, radius } => {
                let mut out: Vec<Self> = center
                    .moved()
                    .into_iter()
                    .map(|center| GradientLine::Radial { center, radius })
                    .collect();
                out.extend(
                    radius
                        .moved()
                        .into_iter()
                        .map(|radius| GradientLine::Radial { center, radius }),
                );
                out
            }
        };
        let origin = Point::new(0.0, 0.0);
        let zeros = [
            GradientLine::Linear {
                from: origin,
                to: origin,
            },
            GradientLine::Radial {
                center: origin,
                radius: 0.0,
            },
        ];
        let variant = std::mem::discriminant(self);
        out.extend(
            zeros
                .into_iter()
                .filter(|v| std::mem::discriminant(v) != variant),
        );
        out
    }
}

impl Moved for GradientFill {
    fn sample() -> Self {
        GradientFill {
            line: GradientLine::sample(),
            stops: vec![(0.0, [1.0, 0.5, 0.25, 1.0]), (0.75, [0.0, 0.25, 0.5, 0.5])],
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(self, GradientFill { line, stops })
    }
}

impl Moved for PostWarp {
    fn sample() -> Self {
        PostWarp::Fisheye {
            center: Point::sample(),
            radius: 120.5,
            zoom: 1.75,
        }
    }

    fn moved(&self) -> Vec<Self> {
        let mut out: Vec<Self> = match *self {
            PostWarp::Zoom {
                center,
                factor,
                nearest,
            } => {
                let zoom = |center, factor, nearest| PostWarp::Zoom {
                    center,
                    factor,
                    nearest,
                };
                let mut out: Vec<Self> = center
                    .moved()
                    .into_iter()
                    .map(|center| zoom(center, factor, nearest))
                    .collect();
                out.extend(
                    factor
                        .moved()
                        .into_iter()
                        .map(|factor| zoom(center, factor, nearest)),
                );
                out.extend(
                    nearest
                        .moved()
                        .into_iter()
                        .map(|nearest| zoom(center, factor, nearest)),
                );
                out
            }
            PostWarp::Fisheye {
                center,
                radius,
                zoom,
            } => {
                let fisheye = |center, radius, zoom| PostWarp::Fisheye {
                    center,
                    radius,
                    zoom,
                };
                let mut out: Vec<Self> = center
                    .moved()
                    .into_iter()
                    .map(|center| fisheye(center, radius, zoom))
                    .collect();
                out.extend(
                    radius
                        .moved()
                        .into_iter()
                        .map(|radius| fisheye(center, radius, zoom)),
                );
                out.extend(
                    zoom.moved()
                        .into_iter()
                        .map(|zoom| fisheye(center, radius, zoom)),
                );
                out
            }
        };
        let origin = Point::new(0.0, 0.0);
        let zeros = [
            PostWarp::Zoom {
                center: origin,
                factor: 0.0,
                nearest: false,
            },
            PostWarp::Fisheye {
                center: origin,
                radius: 0.0,
                zoom: 0.0,
            },
        ];
        let variant = std::mem::discriminant(self);
        out.extend(
            zeros
                .into_iter()
                .filter(|v| std::mem::discriminant(v) != variant),
        );
        out
    }
}
