// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m8-plan 3.1's table: the text shadows' layers of the text cache) with the real text
//! worker (the bundled test fonts only) and the fake generation: a shadow is drawn only with
//! the text it was made of (the text first, the shadow first, a shadow that never comes, a
//! change made again before it is up, another scale, a mask of the radius before placed with
//! its own room; J-8428), a radius asks once, a layer let go of takes its bytes and its slot
//! with it and a late result does not bring it back (J-8429), the census's rows, the loop's
//! upload budget, the masks up again after a device rebuild, and the drop of a mask past one
//! raster's bounds, counted and told once by its window and size alone.

use koke_text::{RasterPaint, ShadowSpec, SlotKey, TextRequest};

use super::super::testing::{FakeGeneration, Rig, holder, scale, want, window};
use super::super::{
    TextCacheLimits, TextDraw, TextHolder, TextLayer, TextWant, UI_TEXT_RASTER_BYTES,
    UI_TEXT_SHADOW_RASTER_BYTES, UI_TEXT_SHADOW_TEXTURES, UI_TEXT_TEXTURES, UploadBudget,
};

type Asked = Vec<(SlotKey, TextRequest)>;

fn is_mask(request: &TextRequest) -> bool {
    matches!(
        request.raster.map(|spec| spec.paint),
        Some(RasterPaint::Shadow(_))
    )
}

/// The cache's requests since the last call: the masks', then the glyphs'.
fn asked(rig: &mut Rig) -> (Asked, Asked) {
    rig.cache
        .take_requests()
        .into_iter()
        .partition(|(_, request)| is_mask(request))
}

/// Sends `requests` to the worker and takes every answer, then uploads all of it.
fn deliver(rig: &mut Rig, requests: Asked, generation: &mut FakeGeneration) {
    for (slot, request) in requests {
        rig.worker.request(slot, request);
    }
    rig.pump();
    rig.upload_all(generation);
}

/// Draws `want` and its shadow `spec` at `holder` until both are drawn.
fn settled(
    rig: &mut Rig,
    holder: TextHolder,
    want: &TextWant,
    spec: ShadowSpec,
    generation: &mut FakeGeneration,
) -> (
    TextDraw<super::super::testing::FakeTexture>,
    TextDraw<super::super::testing::FakeTexture>,
) {
    for _ in 0..4 {
        if let Some(mask) = rig.cache.shadow(holder, want, 0, spec, generation)
            && let Some(text) = rig.cache.text(holder, want, generation)
        {
            return (text, mask);
        }
        rig.pump();
        rig.upload_all(generation);
    }
    panic!("the text and its shadow are not drawn");
}

/// What a raster covers, as the cache compares a mask with its text (the run's coverage,
/// scale and subpixel offset).
fn coverage(
    rig: &Rig,
    draw: &TextDraw<super::super::testing::FakeTexture>,
) -> (koke_text::ShapeKey, koke_geom::Scale120, u8) {
    let (key, scale, subpixel) = rig.cache.coverage(&draw.key).expect("held");
    (key.clone(), scale, subpixel)
}

/// m8-plan 3.1, J-8428: the text and its shadow's mask are asked at once; the text draws as
/// soon as it is up, without waiting for its shadow, whose mask is drawn once it is up, of the
/// same run, its room around it.
#[test]
fn the_text_draws_first_and_its_shadow_once_its_mask_is_up() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    let spec = ShadowSpec::new(4.0, 1.0);
    assert!(rig.cache.shadow(h, &w, 0, spec, &generation).is_none());
    let (masks, glyphs) = asked(&mut rig);
    assert_eq!((masks.len(), glyphs.len()), (1, 1), "both asked at once");
    deliver(&mut rig, glyphs, &mut generation);
    let text = rig.cache.text(h, &w, &generation).expect("the text draws");
    assert!(rig.cache.shadow(h, &w, 0, spec, &generation).is_none());
    deliver(&mut rig, masks, &mut generation);
    let mask = rig
        .cache
        .shadow(h, &w, 0, spec, &generation)
        .expect("its shadow draws");
    assert_eq!(coverage(&rig, &mask), coverage(&rig, &text));
    assert_eq!(mask.key.spec.paint, RasterPaint::Shadow(spec));
    let pad = spec.pad_px(scale(120));
    assert_eq!((mask.pad, text.pad), (pad, 0));
    assert_eq!(mask.size, (text.size.0 + 2 * pad, text.size.1 + 2 * pad));
    assert!(rig.cache.take_requests().is_empty(), "never asked again");
}

/// J-8428: a text shadow that comes after its text is drawn (a hover's glow) is drawn with it
/// once its mask is up: the mask is asked as the whole run's shape, which the worker gives an
/// id of its own, and is of the coverage of the raster the text draws.
#[test]
fn a_shadow_added_after_its_text_is_drawn_with_it() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    let text = rig.draw(h, &w, &mut generation);
    let spec = ShadowSpec::new(8.0, 0.0);
    assert!(rig.cache.shadow(h, &w, 0, spec, &generation).is_none());
    let (masks, glyphs) = asked(&mut rig);
    assert_eq!((masks.len(), glyphs.len()), (1, 0));
    deliver(&mut rig, masks, &mut generation);
    let mask = rig
        .cache
        .shadow(h, &w, 0, spec, &generation)
        .expect("drawn with its text");
    assert_ne!(mask.key.shape, text.key.shape, "another id of the same run");
    assert_eq!(coverage(&rig, &mask), coverage(&rig, &text));
}

/// J-8428: while a new title's text and mask go up, a shadow is drawn only with the text it
/// was made of: the old text with its old shadow, then (the new mask first) the old text
/// without one, then the new text with its new one; and (the new text first) the new text
/// without one until its mask is up.
#[test]
fn a_shadow_is_drawn_only_with_the_text_it_was_made_of() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    let spec = ShadowSpec::new(4.0, 1.0);
    let (a, a_mask) = settled(&mut rig, h, &want("kokeWM", 120), spec, &mut generation);

    // The shadow first.
    let b = want("terminal", 120);
    let still = rig
        .cache
        .shadow(h, &b, 0, spec, &generation)
        .expect("the old");
    assert_eq!(still.key, a_mask.key, "the old text keeps its own shadow");
    let (masks, glyphs) = asked(&mut rig);
    deliver(&mut rig, masks, &mut generation);
    assert!(rig.cache.shadow(h, &b, 0, spec, &generation).is_none());
    assert_eq!(
        rig.cache.text(h, &b, &generation).map(|t| t.key),
        Some(a.key)
    );
    deliver(&mut rig, glyphs, &mut generation);
    let text = rig.cache.text(h, &b, &generation).expect("the new text");
    let mask = rig
        .cache
        .shadow(h, &b, 0, spec, &generation)
        .expect("its shadow");
    assert_ne!(text.key, a.key);
    assert_eq!(coverage(&rig, &mask), coverage(&rig, &text));

    // The text first.
    let c = want("kokeWM terminal", 120);
    rig.cache.shadow(h, &c, 0, spec, &generation);
    let (masks, glyphs) = asked(&mut rig);
    deliver(&mut rig, glyphs, &mut generation);
    let text = rig.cache.text(h, &c, &generation).expect("the new text");
    assert!(
        rig.cache.shadow(h, &c, 0, spec, &generation).is_none(),
        "no shadow of another text"
    );
    deliver(&mut rig, masks, &mut generation);
    let mask = rig
        .cache
        .shadow(h, &c, 0, spec, &generation)
        .expect("its shadow");
    assert_eq!(coverage(&rig, &mask), coverage(&rig, &text));
}

/// J-8428: a title changed again before its text and mask are up, and an output's new scale:
/// whatever comes in what order, no frame draws a shadow of another text than its own.
#[test]
fn a_change_made_again_or_another_scale_draws_no_shadow_of_another_text() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    let spec = ShadowSpec::new(4.0, 1.0);
    settled(&mut rig, h, &want("kokeWM", 120), spec, &mut generation);
    let mut checked = 0;
    let mut check = |rig: &mut Rig, w: &TextWant, generation: &FakeGeneration| {
        let mask = rig.cache.shadow(h, w, 0, spec, generation);
        let text = rig.cache.text(h, w, generation);
        if let Some(mask) = mask {
            let text = text.expect("a shadow only with its text");
            assert_eq!(coverage(rig, &mask), coverage(rig, &text));
            checked += 1;
        }
    };
    let b = want("terminal", 120);
    check(&mut rig, &b, &generation);
    let (b_masks, b_glyphs) = asked(&mut rig);
    let c = want("kokeWM terminal", 120);
    check(&mut rig, &c, &generation);
    let (c_masks, c_glyphs) = asked(&mut rig);
    for requests in [b_masks, c_glyphs, b_glyphs, c_masks] {
        deliver(&mut rig, requests, &mut generation);
        check(&mut rig, &c, &generation);
    }
    let mask = rig
        .cache
        .shadow(h, &c, 0, spec, &generation)
        .expect("drawn");
    let text = rig.cache.text(h, &c, &generation).expect("drawn");
    assert_eq!(coverage(&rig, &mask), coverage(&rig, &text));

    // The output's scale changes: neither the text nor its shadow of the scale before draws.
    let twice = want("kokeWM terminal", 240);
    assert!(rig.cache.shadow(h, &twice, 0, spec, &generation).is_none());
    assert!(rig.cache.text(h, &twice, &generation).is_none());
    let (masks, glyphs) = asked(&mut rig);
    deliver(&mut rig, masks, &mut generation);
    check(&mut rig, &twice, &generation);
    assert!(rig.cache.shadow(h, &twice, 0, spec, &generation).is_none());
    deliver(&mut rig, glyphs, &mut generation);
    let mask = rig
        .cache
        .shadow(h, &twice, 0, spec, &generation)
        .expect("drawn");
    assert_eq!(mask.key.spec.scale, scale(240));
    assert_eq!(mask.pad, spec.pad_px(scale(240)));
    assert!(checked > 0);
}

/// m8-plan 3.1: a radius (or spread) changed asks the worker for one mask, and nothing for the
/// text; the mask of the radius before is drawn, with its own room, until the new one is up.
#[test]
fn a_new_radius_asks_once_and_the_mask_before_keeps_its_own_room() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    let (narrow, wide) = (ShadowSpec::new(2.0, 0.0), ShadowSpec::new(8.0, 2.0));
    let (_, before) = settled(&mut rig, h, &w, narrow, &mut generation);
    for _ in 0..5 {
        let drawn = rig
            .cache
            .shadow(h, &w, 0, wide, &generation)
            .expect("the mask before");
        assert_eq!(drawn.key, before.key);
        assert_eq!(drawn.pad, narrow.pad_px(scale(120)));
    }
    let (masks, glyphs) = asked(&mut rig);
    assert_eq!((masks.len(), glyphs.len()), (1, 0), "one mask asked");
    deliver(&mut rig, masks, &mut generation);
    let drawn = rig
        .cache
        .shadow(h, &w, 0, wide, &generation)
        .expect("drawn");
    assert_eq!(drawn.key.spec.paint, RasterPaint::Shadow(wide));
    assert_eq!(drawn.pad, wide.pad_px(scale(120)));
    assert!(rig.cache.take_requests().is_empty());
}

/// J-8429: a layer let go of (its look no longer has it) takes its references and its slot
/// with it, the text's stay; its mask's result that comes after goes to the LRU and is drawn
/// by no one; the layer wanted again asks anew.
#[test]
fn a_layer_let_go_of_takes_its_bytes_and_its_slot_and_stays_gone() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    let (text, _) = settled(&mut rig, h, &w, ShadowSpec::new(2.0, 0.0), &mut generation);
    let text_bytes = (text.size.0 * text.size.1 * 4) as usize;
    assert!(rig.cache.usage().gpu_in_use.bytes > text_bytes);

    // A shadow of another radius asked; then the layer goes before its answer is taken.
    let spec = ShadowSpec::new(6.0, 0.0);
    rig.cache.shadow(h, &w, 0, spec, &generation);
    let (masks, _) = asked(&mut rig);
    let slot = masks[0].0;
    for (slot, request) in masks {
        rig.worker.request(slot, request);
    }
    rig.cache.retain(|holder| holder.layer == TextLayer::Glyphs);
    assert_eq!(rig.cache.take_cancelled(), [slot]);
    rig.pump();
    rig.upload_all(&mut generation);
    let usage = rig.cache.usage();
    assert_eq!(usage.holders, 1);
    assert_eq!(usage.cpu.in_use.bytes, text_bytes);
    assert_eq!(usage.gpu_in_use.bytes, text_bytes);
    assert_eq!(usage.uploading, 0, "the late mask is not taken up");
    assert_eq!(
        rig.cache.text(h, &w, &generation).map(|t| t.key),
        Some(text.key)
    );

    assert!(rig.cache.shadow(h, &w, 0, spec, &generation).is_none());
    assert!(
        rig.cache.take_requests().is_empty(),
        "from the CPU LRU, not asked"
    );
    rig.upload_all(&mut generation);
    assert!(rig.cache.shadow(h, &w, 0, spec, &generation).is_some());
    assert!(
        rig.cache.shadow(h, &w, 1, spec, &generation).is_some(),
        "another layer"
    );
    let other = TextHolder {
        layer: TextLayer::Shadow(1),
        ..h
    };
    rig.cache.retain(|holder| *holder != other);
    assert!(rig.cache.take_cancelled().is_empty(), "it asked nothing");
}

/// m8-plan 3.1 (J-8404): the masks' textures and CPU bytes are counted on rows of their own,
/// the glyphs' rows keep the glyphs alone; a mask too large for one loop's budget goes up across
/// loops, its text drawn meanwhile.
#[test]
fn the_census_counts_the_masks_apart_and_a_large_one_goes_up_across_loops() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 240);
    let mut w = want(&"kokeWM ".repeat(24), 240);
    w.room = 2400.0;
    let spec = ShadowSpec::new(64.0, 4.0);
    assert!(rig.cache.shadow(h, &w, 0, spec, &generation).is_none());
    rig.pump();
    let mut loops = 0;
    let mut text_first = false;
    while rig.cache.shadow(h, &w, 0, spec, &generation).is_none() {
        let done = rig
            .cache
            .upload(&mut generation, &mut UploadBudget::per_loop());
        assert!(done.bytes <= UploadBudget::PER_LOOP, "{done:?}");
        text_first |= rig.cache.text(h, &w, &generation).is_some()
            && rig.cache.shadow(h, &w, 0, spec, &generation).is_none();
        loops += 1;
        assert!(loops < 16);
    }
    assert!(loops > 1, "across loops");
    assert!(text_first, "the text drawn while its mask goes up");
    let text = rig.cache.text(h, &w, &generation).expect("drawn");
    let mask = rig
        .cache
        .shadow(h, &w, 0, spec, &generation)
        .expect("drawn");
    assert!(mask.bands.len() > 1, "the mask itself goes up in bands");
    let pixels = |d: &TextDraw<_>| u64::from(d.size.0 * d.size.1);
    let census = rig.census.snapshot();
    assert_eq!(
        census.count(UI_TEXT_SHADOW_TEXTURES),
        mask.bands.len() as u64
    );
    assert_eq!(census.bytes(UI_TEXT_SHADOW_TEXTURES), pixels(&mask));
    assert_eq!(census.count(UI_TEXT_TEXTURES), text.bands.len() as u64);
    assert_eq!(census.bytes(UI_TEXT_TEXTURES), pixels(&text) * 4);
    assert_eq!(census.bytes(UI_TEXT_SHADOW_RASTER_BYTES), pixels(&mask));
    assert_eq!(census.bytes(UI_TEXT_RASTER_BYTES), pixels(&text) * 4);
}

/// ADR-021, m8-plan 3.1: after a device rebuild a mask goes up again from its CPU copy (no
/// request), and its shadow is drawn again once it is up.
#[test]
fn a_mask_goes_up_again_after_a_rebuild_without_asking() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    let spec = ShadowSpec::new(4.0, 1.0);
    let (_, before) = settled(&mut rig, h, &w, spec, &mut generation);
    let mut rebuilt = FakeGeneration::default();
    assert!(rig.cache.shadow(h, &w, 0, spec, &rebuilt).is_none());
    let done = rig
        .cache
        .upload(&mut rebuilt, &mut UploadBudget::per_loop());
    assert_eq!(done.stale, 2, "the text and its mask");
    rig.upload_all(&mut rebuilt);
    let again = rig.cache.shadow(h, &w, 0, spec, &rebuilt).expect("drawn");
    assert_eq!(again.key, before.key);
    assert!(again.bands.iter().all(|(t, _, _)| {
        use super::super::UiTextureStore as _;
        rebuilt.holds(t)
    }));
    assert!(rig.cache.take_requests().is_empty(), "nothing asked");
}

/// m8-plan 3.1, J-8452: a mask past one raster's bounds is not made: its text is drawn, its
/// shadow never, nothing asked again; each such mask is counted, and the first told once by
/// its window and size alone (no text of it).
#[test]
fn a_mask_past_the_bounds_is_counted_and_told_once_by_window_and_size() {
    use crate::testkit::log_capture::capture;
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let title = "kokeWM ".repeat(80);
    let mut w = want(&title, 240);
    w.room = 4096.0;
    let spec = ShadowSpec::new(64.0, 16.0);
    let (h, other) = (holder(1, 3, 240), holder(2, 3, 240));
    let ((), log) = capture(|| {
        rig.cache.shadow(h, &w, 0, spec, &generation);
        rig.pump();
        rig.upload_all(&mut generation);
        rig.cache.shadow(other, &w, 0, spec, &generation);
        rig.pump();
        rig.upload_all(&mut generation);
    });
    for holder in [h, other] {
        assert!(rig.cache.text(holder, &w, &generation).is_some());
        assert!(rig.cache.shadow(holder, &w, 0, spec, &generation).is_none());
    }
    assert!(rig.cache.take_requests().is_empty(), "not asked again");
    assert_eq!(rig.cache.shadows_dropped(), 2);
    let told =
        log.lines("a text shadow's mask is past one raster's bounds: it is not drawn (told once)");
    assert_eq!(told.len(), 1, "told once");
    let fields: Vec<&str> = told[0].fields.iter().map(|(name, _)| *name).collect();
    assert_eq!(fields, ["window", "width", "height"]);
    assert_eq!(
        told[0].field("window"),
        Some(window(1).to_string().as_str())
    );
    let line = told[0].as_written();
    assert!(!line.contains("kokeWM"), "no text of it: {line}");
}

/// Judgment-log 145 (C2-1 of the M8 review; J-8452): a layer whose new radius makes its mask
/// past one raster's bounds draws no shadow from then on, not the mask of the radius before:
/// that one is drawn until the worker says it made none, and then let go of (its bytes with it),
/// nothing is asked again, and a radius within the bounds again draws (from the LRU).
#[test]
fn a_new_radius_past_the_bounds_lets_go_of_the_mask_before() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let title = "kokeWM ".repeat(80);
    let mut w = want(&title, 240);
    w.room = 4096.0;
    let h = holder(1, 3, 240);
    let (hard, wide) = (ShadowSpec::new(0.0, 0.0), ShadowSpec::new(64.0, 0.0));
    let (text, before) = settled(&mut rig, h, &w, hard, &mut generation);
    assert!(
        text.size.0 > 8000,
        "a raster near the bounds: {:?}",
        text.size
    );
    let text_bytes = (text.size.0 * text.size.1 * 4) as usize;

    let drawn = rig.cache.shadow(h, &w, 0, wide, &generation);
    assert_eq!(
        drawn.map(|d| d.key),
        Some(before.key),
        "the mask before, until the worker answers"
    );
    let (masks, glyphs) = asked(&mut rig);
    assert_eq!((masks.len(), glyphs.len()), (1, 0));
    deliver(&mut rig, masks, &mut generation);
    assert_eq!(rig.cache.shadows_dropped(), 1);
    for _ in 0..3 {
        assert!(
            rig.cache.shadow(h, &w, 0, wide, &generation).is_none(),
            "no mask of another radius"
        );
        assert!(rig.cache.text(h, &w, &generation).is_some());
    }
    let usage = rig.cache.usage();
    assert_eq!(usage.cpu.in_use.bytes, text_bytes, "the text's alone");
    assert_eq!(usage.gpu_in_use.bytes, text_bytes);
    assert!(rig.cache.take_requests().is_empty(), "not asked again");

    let again = rig
        .cache
        .shadow(h, &w, 0, hard, &generation)
        .expect("the radius within the bounds, from the LRU");
    assert_eq!(again.key, before.key);
    assert!(rig.cache.take_requests().is_empty());
}

/// Judgment-log 145 (C2-5 of the M8 review; J-8541): two layers of one radius share one mask
/// whichever id the worker gave their run: a shadow made with the run's room, one of another
/// radius made without it (the worker gives the whole run an id of its own), and then one of
/// the first radius in another color (the mask has none) draws the first one's mask, asking
/// nothing; the CPU holds two masks, one a radius.
#[test]
fn layers_of_one_radius_share_one_mask_whichever_id_the_worker_gave_their_run() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    let (r, s) = (ShadowSpec::new(4.0, 1.0), ShadowSpec::new(8.0, 0.0));
    let (_, first) = settled(&mut rig, h, &w, r, &mut generation);

    assert!(rig.cache.shadow(h, &w, 1, s, &generation).is_none());
    let (masks, _) = asked(&mut rig);
    assert_eq!(masks.len(), 1);
    assert_eq!(
        masks[0].1.max_width,
        f32::INFINITY,
        "asked as the whole run"
    );
    deliver(&mut rig, masks, &mut generation);
    let other = rig.cache.shadow(h, &w, 1, s, &generation).expect("drawn");
    assert_ne!(
        other.key.shape, first.key.shape,
        "another id of the same run"
    );

    let same = rig.cache.shadow(h, &w, 2, r, &generation);
    assert!(
        rig.cache.take_requests().is_empty(),
        "the mask of that radius is held already"
    );
    assert_eq!(same.map(|d| d.key), Some(first.key), "the same mask");
    let usage = rig.cache.usage();
    assert_eq!(usage.cpu.shadows.count, 2, "{usage:?}");
    assert_eq!(rig.census.snapshot().count(UI_TEXT_SHADOW_TEXTURES), 2);
}

/// Judgment-log 145 (C2-6 of the M8 review; ADR-005's M8 note): a mask's textures are counted
/// while the generation keeps them, not while the cache does: a mask let go of and dropped
/// from the LRU while a frame's pieces still hold its texture stays counted until the frame
/// lets go of it; the census then counts what the generation keeps, the text's alone.
#[test]
fn a_mask_is_counted_while_a_frame_still_holds_its_texture() {
    let mut rig = Rig::new(TextCacheLimits {
        gpu_lru_count: 0,
        ..TextCacheLimits::default()
    });
    let mut generation = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    let (text, mask) = settled(&mut rig, h, &w, ShadowSpec::new(4.0, 1.0), &mut generation);
    rig.cache.retain(|holder| holder.layer == TextLayer::Glyphs);
    assert_eq!(rig.cache.usage().gpu_lru.count, 0, "dropped from the LRU");
    let counted = |rig: &Rig| {
        let census = rig.census.snapshot();
        (
            census.count(UI_TEXT_SHADOW_TEXTURES),
            census.bytes(UI_TEXT_SHADOW_TEXTURES),
        )
    };
    let bytes = |d: &TextDraw<_>| u64::from(d.size.0 * d.size.1);
    assert_eq!(
        counted(&rig),
        (mask.bands.len() as u64, bytes(&mask)),
        "the frame still holds it"
    );
    assert_eq!(
        generation.live_textures(),
        text.bands.len() + mask.bands.len()
    );
    drop(mask);
    assert_eq!(counted(&rig), (0, 0));
    assert_eq!(
        rig.census.snapshot().count(UI_TEXT_TEXTURES),
        generation.live_textures() as u64
    );
}
