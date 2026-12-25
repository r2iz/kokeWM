// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 and L2 of the window shares' decorations (judgment-log 144.3): the dressing rule and its
//! reasons; where a share's pieces are made (an output of the share's scale, where the window
//! rests); that they are made from the window's revision now, never an output frame's latest
//! pieces (Codex's F7 of the plan), without its shader fills and its shadows (F3, F5); once a
//! loop per window and scale, within one budget.

use std::rc::Rc;

use koke_geom::Scale120;
use koke_ui::Color;

use super::{SharePieces, Undressed, dressing};
use crate::app::ui::paint::cards::CardPieces;
use crate::app::ui::paint::testing::window_draw::{
    Draw, SIZE, fill_colors, framed_in, glass_bar, kinds, shader_bar,
};
use crate::app::window_layers::bent::testing::ssd;
use crate::elements::effect::SdfShape;
use crate::elements::scene::tree_origin_at;
use crate::elements::ui::{UiOps, UiPiece};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::RecordingTexture;
use crate::wm::WindowId;

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a scale")
}

/// Judgment-log 144.3 (J-10764's rule for shares): a share is dressed only in pieces that draw
/// something in an image, for a window whose surfaces need no adaptation; otherwise it says
/// why, and a reason the pieces already carry passes through.
#[test]
fn a_share_is_dressed_only_in_pieces_that_draw_for_a_plain_window() {
    let shape = |id| {
        UiPiece::<RecordingTexture>::shape(
            id,
            SdfShape::Fill {
                area: crate::elements::effect::RoundedArea {
                    rect: koke_geom::Rect::new(
                        koke_geom::Point::new(0.0, 0.0),
                        koke_geom::Size::new(10.0, 10.0).expect("a size"),
                    )
                    .expect("a rect"),
                    radii: crate::elements::effect::Radii::SQUARE,
                },
                color: smithay::backend::renderer::Color32F::new(1.0, 0.0, 0.0, 1.0),
            },
            koke_geom::Affine2::identity(),
            None,
            true,
        )
    };
    let pieces = |p: Vec<UiPiece<RecordingTexture>>| Ok(CardPieces::new(Rc::new(p), (0, 0).into()));
    let id = smithay::backend::renderer::element::Id::new;

    assert!(
        dressing(true, || pieces(vec![shape(id())])).is_ok(),
        "dressed"
    );
    assert_eq!(
        dressing(false, || pieces(vec![shape(id())])).err(),
        Some(Undressed::ManagedColor)
    );
    assert_eq!(
        dressing(true, || pieces(Vec::new())).err(),
        Some(Undressed::NothingDrawn),
        "no piece"
    );
    for passed in [
        Undressed::OtherScale,
        Undressed::NoDecoration,
        Undressed::Unplaced,
        Undressed::LayerRefused,
    ] {
        assert_eq!(
            dressing::<RecordingTexture>(true, || Err(passed)).err(),
            Some(passed)
        );
    }
    assert_eq!(
        dressing::<RecordingTexture>(false, || Err(Undressed::OtherScale)).err(),
        Some(Undressed::ManagedColor),
        "the color first"
    );
}

/// Codex's review of S4 (8; J-11574): the pieces of a window whose surfaces need adaptation
/// are never made: its share is undressed before they would spend the loop's budget of draw
/// operations and ask for text rasters and images.
#[test]
fn a_share_of_a_window_that_needs_adaptation_makes_no_pieces() {
    let made = std::cell::Cell::new(false);
    let undressed = dressing::<RecordingTexture>(false, || {
        made.set(true);
        Err(Undressed::NoDecoration)
    });
    assert_eq!(undressed.err(), Some(Undressed::ManagedColor));
    assert!(!made.get(), "no piece was made");
}

/// Codex's F7 of the plan: a share's pieces are made from the window's revision now: one
/// published since the output's latest frame drew the window reaches the share, which never
/// takes the output frame's latest pieces.
#[test]
fn a_shares_pieces_are_made_from_the_windows_revision_now() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    let red = Color(0xFF00_00FF);
    let blue = Color(0x0000_FFFF);
    draw.publish(window, &framed_in(red, None));
    draw.output_frame(&mut fixture, false);
    let id = fixture.output_ids()[0];
    let latest = draw.paint.latest_pieces(window, id).expect("drawn");
    assert_eq!(fill_colors(latest.pieces()), [[1.0, 0.0, 0.0, 1.0]]);

    draw.publish(window, &framed_in(blue, None));
    let spot = fixture
        .state()
        .share_spot(window, Scale120::ONE)
        .expect("a spot");
    let made = draw.share(&fixture, window, &spot).expect("pieces");
    assert_eq!(
        fill_colors(made.pieces()),
        [[0.0, 0.0, 1.0, 1.0]],
        "the revision now, not the output's latest pieces"
    );
}

/// Codex's F3 and F5 of the plan: a share's pieces hold no shader fill (one that reads the
/// backdrop or not: its cache texture may still hold a backdrop's pixels) and no shadow's
/// shape, where the output frame's pieces of the same window hold both; the frame's fill
/// stays.
#[test]
fn a_shares_pieces_hold_no_shader_fill_and_no_shadow() {
    for backdrop in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let (_, window) = ssd(&mut fixture, &mut client, SIZE);
        let mut draw = Draw::new();
        draw.publish(window, &framed_in(Color(0xFF00_00FF), Some(shader_bar())));
        // The first frame asks for the fill's texture, the second draws it.
        draw.output_frame(&mut fixture, backdrop);
        draw.output_frame(&mut fixture, backdrop);
        let id = fixture.output_ids()[0];
        let latest = draw.paint.latest_pieces(window, id).expect("drawn");
        let on_screen = kinds(latest.pieces());
        assert!(on_screen.contains(&"fill"), "{backdrop}: {on_screen:?}");
        assert!(on_screen.contains(&"shadow"), "{backdrop}: {on_screen:?}");

        let spot = fixture
            .state()
            .share_spot(window, Scale120::ONE)
            .expect("a spot");
        let made = draw.share(&fixture, window, &spot).expect("pieces");
        let shared = kinds(made.pieces());
        assert!(!shared.contains(&"fill"), "{backdrop}: {shared:?}");
        assert!(!shared.contains(&"shadow"), "{backdrop}: {shared:?}");
        assert_eq!(
            fill_colors(made.pieces()),
            [[1.0, 0.0, 0.0, 1.0]],
            "{backdrop}"
        );
    }
}

/// Judgment-log 144.3: a hidden window's share (minimized; another workspace's works alike:
/// the window manager keeps its decoration) is dressed where the window rests: the spot is its
/// geometry's corner at its place, the tree's origin snapped there, the glass's tint drawn and
/// no glass.
#[test]
fn a_hidden_windows_share_is_dressed_where_it_rests() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (minimize, window) = ssd(&mut fixture, &mut client, SIZE);
    client.set_minimized(minimize).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(fixture.state().windows.shown_at(window).is_none(), "hidden");
    let mut draw = Draw::new();
    draw.publish(window, &framed_in(Color(0xFF00_00FF), Some(glass_bar())));
    let spot = fixture
        .state()
        .share_spot(window, Scale120::ONE)
        .expect("a spot");
    let state = fixture.state();
    let record = state.windows().get(window).expect("the window");
    let frame = state.windows.position(window).expect("placed");
    assert_eq!(spot.loc, state.geometry_corner(record.window(), frame));
    let made = draw.share(&fixture, window, &spot).expect("pieces");
    assert_eq!(
        made.tree(),
        tree_origin_at(record.window(), spot.loc, &spot.out).expect("a place")
    );
    let kinds = kinds(made.pieces());
    assert!(kinds.contains(&"tint"), "its glass's tint: {kinds:?}");
    assert!(kinds.contains(&"shape"), "its frame: {kinds:?}");
    assert!(!kinds.contains(&"glass"), "no glass: {kinds:?}");
}

/// Judgment-log 144.3 (the user's outputs at 1.0 and 1.5): a share's pieces are made on an
/// output of the share's scale: the window's own when it has it, else the first in the table
/// that does (where the window's geometry rests, snapped on it); none has it: undressed.
#[test]
fn a_window_on_another_scale_is_dressed_at_the_shares_scale_on_an_output_of_it() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let [first, second] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let state = fixture.state();
    assert_eq!(state.output_frame(first).expect("it").scale(), scale(180));
    let own = state.share_spot(window, scale(180)).expect("a spot");
    assert_eq!(own.output, first, "its own output");
    let other = state.share_spot(window, Scale120::ONE).expect("a spot");
    assert_eq!(other.output, second, "the output of the share's scale");
    assert_eq!(other.out.scale(), Scale120::ONE);
    assert_eq!(own.loc, other.loc, "where it rests");
    assert_eq!(
        state.share_spot(window, scale(240)).err(),
        Some(Undressed::OtherScale)
    );

    let mut draw = Draw::new();
    draw.publish(window, &framed_in(Color(0xFF00_00FF), None));
    let made = draw.share(&fixture, window, &other).expect("pieces");
    let record = (fixture.state().windows().get(window)).expect("the window");
    assert_eq!(
        made.tree(),
        tree_origin_at(record.window(), other.loc, &other.out).expect("a place"),
        "snapped on the 1.0 output"
    );
}

/// Judgment-log 144.3 (Codex's F7 of the plan): the shares of a window at one scale in a loop
/// use one set of pieces, made once; another scale makes its own; all of them draw from one
/// budget of draw operations.
#[test]
fn two_shares_of_a_window_use_one_set_of_pieces_and_one_budget() {
    let window = WindowId::from_parts(3, 1);
    let mut shares = SharePieces::<RecordingTexture>::default();
    let mut made = 0;
    let mut budgets = Vec::new();
    let mut make = |ops: &mut UiOps| {
        made += 1;
        budgets.push(*ops);
        // Each set takes one operation.
        ops.take(false);
        Ok(CardPieces::new(Rc::new(Vec::new()), (0, 0).into()))
    };
    let first = shares.of(window, Scale120::ONE, &mut make).expect("pieces");
    let again = shares.of(window, Scale120::ONE, &mut make).expect("pieces");
    assert!(Rc::ptr_eq(first.pieces(), again.pieces()), "one set");
    let other = shares.of(window, scale(180), &mut make).expect("pieces");
    assert!(!Rc::ptr_eq(first.pieces(), other.pieces()));
    assert_eq!(made, 2);
    let mut one_less = UiOps::per_frame();
    one_less.take(false);
    assert_eq!(
        budgets,
        [UiOps::per_frame(), one_less],
        "one budget for all"
    );

    let refused = |_: &mut UiOps| Err(Undressed::OtherScale);
    let gone = WindowId::from_parts(4, 1);
    assert_eq!(
        shares.of(gone, Scale120::ONE, refused).err(),
        Some(Undressed::OtherScale)
    );
    let never =
        |_: &mut UiOps| -> Result<CardPieces<RecordingTexture>, Undressed> { panic!("made again") };
    assert_eq!(
        shares.of(gone, Scale120::ONE, never).err(),
        Some(Undressed::OtherScale),
        "why not is kept for the loop too"
    );
}

/// Codex's review of the fixup (P2-1): what a share's texts ask (its pieces are made after the
/// loop's exchange) goes to the text worker at once, not at a later loop's exchange: a hidden
/// window's share may bring no later loop for it.
#[test]
fn what_a_shares_texts_ask_goes_to_the_worker_at_once() {
    use crate::app::ui::paint::testing::decoration_for;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    let titled = decoration_for("kokeWM", None, (SIZE.0 as u32, SIZE.1 as u32));
    draw.publish(window, &titled);
    let spot = fixture
        .state()
        .share_spot(window, Scale120::ONE)
        .expect("a spot");
    draw.share(&fixture, window, &spot).expect("pieces");
    assert!(
        draw.paint.texts().has_requests(),
        "the share's title asks for its raster"
    );
    draw.paint.send_text_requests();
    assert!(!draw.paint.texts().has_requests(), "sent");
}

/// Claude's review of the step (CARRIED, J-11575): a share's texts have holders of their own,
/// not the output's (the share and the screen ask at other times, a text's color springing:
/// one never replaces the other's pending raster), and they go once the window's frame is
/// shared no more at that scale, the output's staying.
#[test]
fn a_shares_texts_have_holders_of_their_own_while_it_lives() {
    use crate::app::ui::paint::testing::decoration_for;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_, window) = ssd(&mut fixture, &mut client, SIZE);
    let mut draw = Draw::new();
    let titled = decoration_for("kokeWM", None, (SIZE.0 as u32, SIZE.1 as u32));
    draw.publish(window, &titled);
    draw.output_frame(&mut fixture, false);
    let screen = draw.paint.texts().usage().holders;
    assert!(screen > 0, "the title's holder");
    let spot = fixture
        .state()
        .share_spot(window, Scale120::ONE)
        .expect("a spot");
    draw.share(&fixture, window, &spot).expect("pieces");
    assert_eq!(
        draw.paint.texts().usage().holders,
        2 * screen,
        "the share's own"
    );
    draw.paint
        .follow_frame_shares(&[(window, Scale120::ONE)], &[]);
    assert_eq!(
        draw.paint.texts().usage().holders,
        2 * screen,
        "kept while it lives"
    );
    draw.paint.follow_frame_shares(&[], &[]);
    assert_eq!(
        draw.paint.texts().usage().holders,
        screen,
        "the output's stay"
    );
}
