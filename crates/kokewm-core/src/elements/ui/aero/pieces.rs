// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a glass draws and what it reads, in the output's physical px: its pieces (its box
//! but what is left out under the client, there and where an effect maps it) and their reach.

use koke_geom::{Affine2, Framebuffer, Homography, OutputPhysical, Point, Rect, Size};
use koke_render::ops::BlurFilter;
use koke_ui::UiScene;
use smithay::utils::{Physical, Rectangle};

use crate::elements::{effect::Radii, layer::ClientClip, ui::UiPlace};
use crate::geom_bridge::rect_to_smithay;

/// The most pieces of one glass: past them it draws the pieces' bounds whole (what is not
/// sure is drawn).
pub(crate) const MAX_PIECES: usize = 8;

/// What is left of `rect` once `holes` are taken out, as at most [`MAX_PIECES`] rectangles
/// (none if nothing is left; `rect` as it is without a hole in it).
pub(crate) fn pieces(
    rect: Rectangle<i32, Physical>,
    holes: &[Rectangle<i32, Physical>],
) -> Vec<Rectangle<i32, Physical>> {
    within_max(left_of(rect, holes.iter().copied()))
}

/// What is left of `rect` once the client's `hole` and `holes` are taken out, as at most
/// [`MAX_PIECES`] rectangles: past them the client's hole is taken with every corner square as
/// large as its largest (UB4-6: at most three bands, the backdrop under its smaller corners
/// drawn as under the client), past them still that hole alone (`holes` can split its corner
/// squares again: what they would leave out is drawn, W8-R3#8), and past them still the
/// pieces' bounds whole.
pub(super) fn pieces_around(
    rect: Rectangle<i32, Physical>,
    hole: Option<&ClientHole>,
    holes: &[Rectangle<i32, Physical>],
) -> Vec<Rectangle<i32, Physical>> {
    let cut = |hole: Option<&ClientHole>| {
        let client = hole.map_or(&[][..], ClientHole::as_slice);
        left_of(rect, client.iter().chain(holes).copied())
    };
    let left = cut(hole);
    if left.len() <= MAX_PIECES {
        return left;
    }
    let Some(evened) = hole.and_then(ClientHole::evened) else {
        return within_max(left);
    };
    let left = cut(Some(&evened));
    if left.len() <= MAX_PIECES {
        return left;
    }
    within_max(left_of(rect, evened.as_slice().iter().copied()))
}

fn left_of(
    rect: Rectangle<i32, Physical>,
    holes: impl Iterator<Item = Rectangle<i32, Physical>>,
) -> Vec<Rectangle<i32, Physical>> {
    if rect.is_empty() {
        return Vec::new();
    }
    rect.subtract_rects(holes.filter(|h| h.overlaps(rect)))
        .into_iter()
        .filter(|r| !r.is_empty())
        .collect()
}

/// `left` as it is if it has at most [`MAX_PIECES`] pieces, else their bounds whole.
fn within_max(left: Vec<Rectangle<i32, Physical>>) -> Vec<Rectangle<i32, Physical>> {
    if left.len() <= MAX_PIECES {
        return left;
    }
    let bounds = left
        .iter()
        .copied()
        .reduce(|a, b| a.merge(b))
        .expect("more than MAX_PIECES pieces");
    vec![bounds]
}

/// The client area of `scene` at `place` in whole px, its edges rounded as the client's
/// surface lands on them: what `under_client: false` leaves out.
pub(crate) fn client_rect(scene: &UiScene, place: &UiPlace) -> Rectangle<i32, Physical> {
    let client = place.rect(scene.client_clip().0);
    rounded(
        (client.left(), client.top()),
        (client.right(), client.bottom()),
    )
}

/// The portion left out by `under_client: false`, with the corner squares kept as backdrop.
pub(super) fn client_hole(client: Rectangle<i32, Physical>, radii: Radii) -> ClientHole {
    let mut holes = ClientHole {
        rects: [Rectangle::default(); 5],
        len: 0,
        client,
        radii,
    };
    if client.is_empty() {
        return holes;
    }
    if radii == Radii::SQUARE {
        holes.push(client);
        return holes;
    }
    let (w, h) = (client.size.w, client.size.h);
    let [tl, tr, br, bl] = koke_render::ops::CornerRadii(radii.0)
        .fitted(f64::from(w), f64::from(h))
        .0
        .map(|r| r.ceil() as i32);
    let mut edges = [0, tl, tr, h - bl, h - br, h];
    edges.sort_unstable();
    for [top, bottom] in edges.array_windows().copied() {
        if top == bottom {
            continue;
        }
        let left = if top < tl {
            tl
        } else if bottom > h - bl {
            bl
        } else {
            0
        };
        let right = if top < tr {
            tr
        } else if bottom > h - br {
            br
        } else {
            0
        };
        if left >= w - right {
            continue;
        }
        holes.push(Rectangle::new(
            (client.loc.x + left, client.loc.y + top).into(),
            (w - left - right, bottom - top).into(),
        ));
    }
    holes
}

/// At most five horizontal bands remain after cutting the four corner squares.
pub(super) struct ClientHole {
    rects: [Rectangle<i32, Physical>; 5],
    len: usize,
    client: Rectangle<i32, Physical>,
    radii: Radii,
}

impl ClientHole {
    fn push(&mut self, rect: Rectangle<i32, Physical>) {
        self.rects[self.len] = rect;
        self.len += 1;
    }

    pub(super) fn as_slice(&self) -> &[Rectangle<i32, Physical>] {
        &self.rects[..self.len]
    }

    /// The hole of the same client with every corner square as large as its largest (at most
    /// three bands); `None` if its corners are all alike already.
    fn evened(&self) -> Option<ClientHole> {
        let largest = self.radii.0.into_iter().fold(0.0, f64::max);
        let evened = Radii([largest; 4]);
        (evened != self.radii).then(|| client_hole(self.client, evened))
    }
}

pub(super) fn hole_for<T>(
    scene: &UiScene,
    place: &UiPlace,
    draw: &dyn crate::elements::ui::UiDraw<T>,
) -> ClientHole {
    let ClientClip { rect, radii } = draw.client_clip().unwrap_or_else(|| ClientClip {
        rect: client_rect(scene, place),
        radii: Radii::from_logical(scene.client_radii(), place.scale),
    });
    client_hole(rect, radii)
}

/// The client area of `scene` at `place` where `map` (fx's, of a window it draws mapped: no
/// turn; judgment-log 136) draws it, in whole px, its edges rounded as [`client_rect`]'s are.
pub(crate) fn mapped_client_hole(
    client: Rectangle<i32, Physical>,
    map: &Affine2<OutputPhysical>,
) -> Rectangle<i32, Physical> {
    let Ok(client) = crate::geom_bridge::rect_from_smithay(client) else {
        return Rectangle::default();
    };
    let client = client.to_f64();
    let corner = |x: f64, y: f64| {
        let p = map.map(Point::new(x, y));
        (p.x(), p.y())
    };
    let (a, b) = (
        corner(client.left(), client.top()),
        corner(client.right(), client.bottom()),
    );
    rounded((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)))
}

/// Whether `map` keeps an upright rectangle as it stands: it scales and moves it (no turn, not
/// by half a turn either, no tilt).
pub(super) fn keeps_upright(map: &Homography<OutputPhysical, OutputPhysical>) -> bool {
    let [[sx, b, _], [c, sy, _], _] = map.rows();
    map.is_affine() && b == 0.0 && c == 0.0 && sx > 0.0 && sy > 0.0
}

/// How near a whole px an edge is taken to lie on it (what a map's rounding leaves).
const ON_PX: f64 = 1e-3;

/// Where a box `whole` is drawn on `piece`, one of its [`pieces`], when `map` draws it, in the
/// units `map` maps from (a [`crate::elements::effect::ShapePlace`]'s clip); `None` if nothing
/// is left of it there.
///
/// An edge of the piece on the box's own goes out past it, so that the box's edge is covered
/// once, by its shape. The others, where the pieces meet each other and the client's hole, go
/// toward the box's middle, under the client: the mapped client covers its edge's pixels in
/// part, and what lies behind the window does not show through them. While `map` keeps them
/// upright they go to the next whole px of the output, so that no pixel is covered in part by
/// two pieces; else by half a px.
pub(crate) fn mapped_piece(
    piece: &Rect<f64, OutputPhysical>,
    whole: &Rect<f64, OutputPhysical>,
    map: &Homography<OutputPhysical, OutputPhysical>,
) -> Option<Rect<f64, OutputPhysical>> {
    let upright = keeps_upright(map);
    let along = |piece: [f64; 2], whole: [f64; 2], scale: f64, by: f64| {
        let ([from, to], [start, end]) = (piece, whole);
        let (out, middle) = (end - start, (start + end) / 2.0);
        // One edge of two pieces goes one way: by where it lies, not by whose edge it is.
        let inward = |v: f64| {
            let there = v * scale + by;
            match (upright, v < middle) {
                (true, true) => ((there - ON_PX).ceil() - by) / scale,
                (true, false) => ((there + ON_PX).floor() - by) / scale,
                (false, true) => v + 0.5,
                (false, false) => v - 0.5,
            }
        };
        [
            if from <= start {
                start - out
            } else {
                inward(from)
            },
            if to >= end { end + out } else { inward(to) },
        ]
    };
    let [[sx, _, tx], [_, sy, ty], _] = map.rows();
    let x = |r: &Rect<f64, OutputPhysical>| [r.left(), r.right()];
    let y = |r: &Rect<f64, OutputPhysical>| [r.top(), r.bottom()];
    let [left, right] = along(x(piece), x(whole), sx, tx);
    let [top, bottom] = along(y(piece), y(whole), sy, ty);
    Rect::from_edges(left, top, right, bottom)
        .ok()
        .filter(|r| !r.is_empty())
}

/// The whole px between the edges at `top_left` and `bottom_right`, each rounded to the
/// nearest (as a client's surface lands on them); empty (no hole) if they do not fit the
/// coordinates (judgment-log 145: a client sizes its window past them).
fn rounded(top_left: (f64, f64), bottom_right: (f64, f64)) -> Rectangle<i32, Physical> {
    let round = |v: f64| {
        let v = v.round();
        (f64::from(i32::MIN)..=f64::from(i32::MAX))
            .contains(&v)
            .then_some(v as i32)
    };
    let edges = || {
        Rect::<i32, OutputPhysical>::from_edges(
            round(top_left.0)?,
            round(top_left.1)?,
            round(bottom_right.0)?,
            round(bottom_right.1)?,
        )
        .ok()
    };
    edges().map(rect_to_smithay).unwrap_or_default()
}

/// How far around a region a blur of `radius` physical px reads, in px each way: what
/// koke-render's `BlurFilter::read_region` grows a region by wherever it lies on its levels'
/// grids (a region on a framebuffer of another transform lies elsewhere on them), at most.
pub(crate) fn reach(radius: f64) -> i32 {
    let filter = BlurFilter::new(radius);
    let block = 1i32 << filter.level();
    let span = 64 * block;
    let scene = Size::<i32, Framebuffer>::new(4 * span, 4 * span).expect("a scene");
    (0..block)
        .filter_map(|shift| {
            let at = span + shift;
            let region = Rect::from_edges(at, at, at + 1, at + 1).ok()?;
            let read = filter.read_region(region, scene)?;
            Some((at - read.left()).max(read.right() - (at + 1)))
        })
        .max()
        .unwrap_or(0)
}

/// `piece` grown by `reach` each way, clipped to `output`; `None` if nothing of it is on the
/// output. Grown in `i64` (judgment-log 145: a client sizes its window, and so its glasses, as
/// wide as the coordinates go).
pub(crate) fn read_region(
    piece: Rectangle<i32, Physical>,
    reach: i32,
    output: Rectangle<i32, Physical>,
) -> Option<Rectangle<i32, Physical>> {
    let edges = |r: Rectangle<i32, Physical>, by: i64| {
        let (x, y) = (i64::from(r.loc.x), i64::from(r.loc.y));
        [
            x - by,
            y - by,
            x + i64::from(r.size.w) + by,
            y + i64::from(r.size.h) + by,
        ]
    };
    let [l, t, r, b] = edges(piece, i64::from(reach));
    let [ol, ot, or, ob] = edges(output, 0);
    let [l, t, r, b] = [l.max(ol), t.max(ot), r.min(or), b.min(ob)].map(|e| i32::try_from(e).ok());
    let read = Rect::<i32, OutputPhysical>::from_edges(l?, t?, r?, b?).ok()?;
    (!read.is_empty()).then(|| rect_to_smithay(read))
}

/// The area of `r`, px.
pub(crate) fn area(r: Rectangle<i32, Physical>) -> u64 {
    u64::from(r.size.w.max(0).unsigned_abs()) * u64::from(r.size.h.max(0).unsigned_abs())
}

#[cfg(test)]
mod tests {
    use smithay::utils::Rectangle;

    use super::rounded;

    #[cfg(feature = "testkit")]
    #[test]
    fn a_rounded_client_hole_at_fractional_scale_reaches_the_snapped_right_edge() {
        use super::{client_hole, pieces};
        use crate::elements::effect::Radii;
        use crate::elements::layer::client_geometry;
        use crate::testkit::client::ShmContents;
        use crate::testkit::fixture::Fixture;

        let mut fixture = Fixture::new().unwrap();
        let mut connection = fixture.connect().unwrap();
        fixture
            .map_toplevel_with(
                &mut connection,
                ShmContents::White {
                    width: 82,
                    height: 64,
                },
                |_, _| Ok(()),
            )
            .unwrap();
        let (_, record) = fixture.state().windows().iter().next().unwrap();
        let scale = koke_geom::Scale120::from_wire(150).unwrap();
        let client = client_geometry(record.window(), (7, 5).into(), scale).unwrap();
        assert_eq!(client.size.w, 103);
        let holes = client_hole(client, Radii([0.0, 0.0, 8.75, 8.75]));
        let remaining = pieces(client, holes.as_slice());
        let right = Rectangle::new((109, 30).into(), (1, 1).into());
        assert!(!remaining.iter().any(|r| r.overlaps(right)));
        assert_eq!(client_hole(client, Radii::SQUARE).as_slice(), &[client]);
    }

    /// Judgment-log 145 (W2C-2 of the W2 review): a client area whose edges lie past the
    /// coordinates (a client sizes its window past them, its left or top edge before the
    /// output's) is no hole, not a width or height that overflows `i32`; one within them is its
    /// edges rounded to the nearest.
    #[test]
    fn a_client_area_past_the_coordinates_is_no_hole() {
        assert_eq!(
            rounded((-10.4, 0.0), (20.6, 10.0)),
            Rectangle::new((-10, 0).into(), (31, 10).into())
        );
        for (top_left, bottom_right) in [
            ((-10.0, 0.0), (3.0e9, 10.0)),
            ((0.0, -10.0), (10.0, 3.0e9)),
            ((-3.0e9, 0.0), (10.0, 10.0)),
            ((0.0, 0.0), (f64::INFINITY, 10.0)),
        ] {
            assert!(
                rounded(top_left, bottom_right).is_empty(),
                "{top_left:?} to {bottom_right:?}"
            );
        }
    }

    /// UB4-6: a client hole whose unlike corners would cut its glass into more pieces than
    /// [`super::MAX_PIECES`] keeps a hole (each corner square as large as the largest), not
    /// the pieces' bounds whole: the client's middle stays out, a corner's backdrop stays in.
    #[test]
    fn a_client_hole_past_the_most_pieces_keeps_its_middle_out() {
        use super::{MAX_PIECES, client_hole, pieces_around};
        use crate::elements::effect::Radii;

        let rect = |x, y, w, h| Rectangle::new((x, y).into(), (w, h).into());
        let hole = client_hole(rect(10, 10, 80, 80), Radii([12.0, 10.0, 6.0, 8.0]));
        let glass = pieces_around(rect(0, 0, 100, 100), Some(&hole), &[]);
        let has = |x, y| glass.iter().any(|p| p.overlaps(rect(x, y, 1, 1)));
        assert!(glass.len() <= MAX_PIECES, "{glass:?}");
        assert!(!has(50, 50), "the client's middle is left out: {glass:?}");
        assert!(
            has(10, 89),
            "its lower left corner's backdrop is kept: {glass:?}"
        );
        assert!(has(5, 50) && has(95, 50), "around the client: {glass:?}");
    }

    /// W8-R3#8 (UB4-6's rest): the evened hole is at most three bands, but what the client
    /// surely covers (`holes`) can split its corner squares again: Codex's case (radii
    /// [4, 12, 12, 12], a 2 x 2 opaque part in the evened top-left square) cuts 10 pieces, then
    /// 11 evened, and a client opaque but for its corners cuts as many. The evened hole alone is
    /// taken then (the cover's saving given up), not the pieces' bounds: the client's middle
    /// stays out, the backdrop under its corners and around it is kept.
    #[test]
    fn an_evened_client_hole_keeps_its_pieces_few() {
        use super::{MAX_PIECES, client_hole, pieces_around};
        use crate::elements::effect::Radii;
        use crate::elements::plane::rounded_coverage;

        let rect = |x, y, w, h| Rectangle::new((x, y).into(), (w, h).into());
        let client = rect(10, 10, 80, 80);
        let radii = Radii([4.0, 12.0, 12.0, 12.0]);
        let hole = client_hole(client, radii);
        for (case, covered) in [
            ("a small opaque part", vec![rect(16, 16, 2, 2)]),
            (
                "opaque but for its corners",
                rounded_coverage(&[client], client, radii),
            ),
        ] {
            let glass = pieces_around(rect(0, 0, 100, 100), Some(&hole), &covered);
            let has = |x, y| glass.iter().any(|p| p.overlaps(rect(x, y, 1, 1)));
            assert!(glass.len() <= MAX_PIECES, "{case}: {glass:?}");
            assert!(
                !has(50, 50),
                "{case}: the client's middle is left out: {glass:?}"
            );
            assert!(
                has(10, 10) && has(89, 89),
                "{case}: the backdrop under its corners is kept: {glass:?}"
            );
            assert!(
                has(5, 50) && has(95, 50) && has(50, 5) && has(50, 95),
                "{case}: around the client: {glass:?}"
            );
        }
    }

    #[cfg(feature = "testkit")]
    #[test]
    fn an_explicit_client_hole_preserves_the_backdrop_at_rounded_corners() {
        use super::{client_hole, client_rect, pieces};
        use crate::app::window_layers::bent::testing::framed_looking;
        use crate::elements::ui::UiPlace;
        use crate::wm::WindowId;

        let revision = framed_looking(
            (64, 48),
            koke_ui::Style {
                corner_radius: Some(10.0),
                ..koke_ui::Style::default()
            },
            None,
        );
        assert_eq!(revision.scene().client_radii(), [0.0, 0.0, 7.0, 7.0]);
        let place = UiPlace {
            window: WindowId::from_parts(1, 1),
            origin: koke_geom::Point::new(0.0, 0.0),
            scale: koke_geom::Scale120::from_wire(180).unwrap(),
        };
        let client = client_rect(revision.scene(), &place);
        let holes = client_hole(
            client,
            crate::elements::effect::Radii::from_logical(
                revision.scene().client_radii(),
                place.scale,
            ),
        );
        let remains = pieces(client, holes.as_slice());
        let pixel = |x, y| Rectangle::new((x, y).into(), (1, 1).into());
        let left = client.loc.x;
        let right = left + client.size.w - 1;
        let bottom = client.loc.y + client.size.h - 1;
        assert!(remains.iter().any(|r| r.overlaps(pixel(left, bottom))));
        assert!(remains.iter().any(|r| r.overlaps(pixel(right, bottom))));
        assert!(!remains.iter().any(|r| r.overlaps(pixel(left + 12, bottom))));
    }
}
