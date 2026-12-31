// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 and L2 (m6-plan U4, 3 の 36, 4.9, 4.11) of the text cache, with the real text worker
//! (the bundled test fonts only) and a fake generation of the renderer whose handles, as the
//! renderer's `TextureTable`'s, resolve in their own generation only and keep none alive:
//! sharing and releasing by reference (two windows of one title, one window across two
//! scales, an unmap), the previous raster while a new one goes up, the bands of a 16 MiB
//! raster within each loop's budget, the GPU and CPU bounds, the ledgers, the device loss at
//! each of 4.9's injection points, and a hundred losses.

use std::rc::{Rc, Weak};
use std::sync::Arc;

use koke_text::{FontFamily, Overflow, RasterCacheLimits, TextStyle};

use super::testing::{FakeGeneration, FakeTexture, Rig, holder, output, want, window};
use super::{
    TextAsk, TextCacheLimits, TextDraw, TextHolder, TextWant, UI_TEXT_RASTER_BYTES,
    UI_TEXT_TEXTURES, UiTextureStore, UploadBudget, slot_owner,
};
use crate::capture::{Names, SharedNames};

#[test]
fn an_idle_loop_skips_band_checks_until_the_store_changes() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut store = FakeGeneration::default();
    rig.draw(holder(1, 3, 120), &want("title", 120), &mut store);
    store.checks.set(0);
    for _ in 0..100 {
        let done = rig.cache.upload(&mut store, &mut UploadBudget::per_loop());
        assert_eq!((done.stale, done.bytes), (0, 0));
    }
    assert_eq!(store.checks.get(), 0);
    let mut next = FakeGeneration::default();
    let renewed = rig.cache.upload(&mut next, &mut UploadBudget::per_loop());
    assert_eq!((renewed.stale, renewed.completed), (1, 1));
}

#[test]
fn a_run_is_asked_once_and_drawn_once_all_of_it_is_up() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    assert!(rig.cache.text(h, &w, &generation).is_none(), "nothing yet");
    assert!(rig.cache.text(h, &w, &generation).is_none());
    let asked = rig.cache.take_requests();
    assert_eq!(asked.len(), 1, "asked once");
    assert_eq!(asked[0].0.owner, slot_owner(window(1)));
    for (slot, request) in asked {
        rig.worker.request(slot, request);
    }
    rig.pump();
    assert!(
        rig.cache.text(h, &w, &generation).is_none(),
        "not drawn before it is up"
    );
    rig.cache
        .upload(&mut generation, &mut UploadBudget::per_loop());
    let drawn = rig.cache.text(h, &w, &generation).expect("drawn once up");
    assert_eq!(drawn.bands.len(), 1);
    assert_eq!(drawn.bands[0].0.size, drawn.size);
    let census = rig.census.snapshot();
    assert_eq!(census.count(UI_TEXT_TEXTURES), 1);
    assert_eq!(
        census.bytes(UI_TEXT_RASTER_BYTES),
        u64::from(drawn.size.0 * drawn.size.1 * 4)
    );
    assert!(rig.cache.take_requests().is_empty(), "never asked again");
}

/// Two windows of the same title at the same width share one raster on both levels; the
/// unmap of one keeps it for the other; the last one's puts it in the LRUs.
#[test]
fn a_shared_raster_stays_while_a_window_still_shows_it() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let w = want("terminal", 120);
    let first = rig.draw(holder(1, 3, 120), &w, &mut generation);
    let second = rig.draw(holder(2, 3, 120), &w, &mut generation);
    assert_eq!(first.key, second.key);
    let usage = rig.cache.usage();
    assert_eq!(usage.cpu.in_use.count, 1, "one CPU raster");
    assert_eq!(usage.gpu_in_use.count, 1, "one GPU raster");
    assert_eq!(generation.take_uploads().len(), 1, "uploaded once");

    rig.cache.forget_window(window(1));
    assert!(rig.cache.text(holder(2, 3, 120), &w, &generation).is_some());
    let usage = rig.cache.usage();
    assert_eq!((usage.cpu.in_use.count, usage.gpu_in_use.count), (1, 1));
    assert_eq!(usage.holders, 1);

    rig.cache.forget_window(window(2));
    let usage = rig.cache.usage();
    assert_eq!((usage.cpu.in_use.count, usage.gpu_in_use.count), (0, 0));
    assert_eq!((usage.cpu.lru.count, usage.gpu_lru.count), (1, 1), "kept");
    // A window that comes back with the title draws it again at once.
    assert!(rig.cache.text(holder(3, 3, 120), &w, &generation).is_some());
    assert!(rig.cache.take_requests().is_empty());
}

/// A window across outputs of two scales holds a raster at each; the output that goes
/// leaves the other.
#[test]
fn a_window_across_two_scales_holds_a_raster_at_each() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let one = rig.draw(holder(1, 3, 120), &want("kokeWM", 120), &mut generation);
    let two = rig.draw(holder(1, 3, 240), &want("kokeWM", 240), &mut generation);
    assert_ne!(one.key, two.key);
    assert_eq!(two.size.1, (one.size.1 * 2).max(two.size.1));
    assert!(two.size.0 >= one.size.0 * 2 - 1);
    assert_eq!(rig.cache.usage().gpu_in_use.count, 2);

    rig.cache.forget_output(output(240));
    let usage = rig.cache.usage();
    assert_eq!((usage.gpu_in_use.count, usage.gpu_lru.count), (1, 1));
    assert!(
        rig.cache
            .text(holder(1, 3, 120), &want("kokeWM", 120), &generation)
            .is_some()
    );
}

/// J-4148: a window across two outputs of one scale whose box lies at another quarter of a
/// px on each holds a raster on each; frame after frame, each output draws its own, and
/// nothing is asked of the worker or uploaded again.
#[test]
fn two_outputs_of_one_scale_each_hold_the_raster_of_their_quarter() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let on = |o| TextHolder {
        viewer: super::TextViewer::Output(crate::input::OutputId(o)),
        ..holder(1, 3, 180)
    };
    let at = |quarter| {
        let mut w = want("kokeWM", 180);
        w.spec.subpixel_x = quarter;
        w
    };
    let left = rig.draw(on(1), &at(0), &mut generation);
    let right = rig.draw(on(2), &at(2), &mut generation);
    assert_ne!(left.key, right.key);
    generation.take_uploads();
    for frame in 0..10 {
        let drawn_left = rig.cache.text(on(1), &at(0), &generation).map(|d| d.key);
        let drawn_right = rig.cache.text(on(2), &at(2), &generation).map(|d| d.key);
        assert_eq!(drawn_left, Some(left.key), "frame {frame}");
        assert_eq!(drawn_right, Some(right.key), "frame {frame}");
        rig.cache
            .upload(&mut generation, &mut UploadBudget::per_loop());
    }
    assert!(rig.cache.take_requests().is_empty(), "nothing asked again");
    assert!(
        generation.take_uploads().is_empty(),
        "nothing uploaded again"
    );
    assert_eq!(rig.cache.usage().gpu_in_use.count, 2);
}

/// An output whose scale changed draws no raster of the old scale (it would draw at the wrong
/// size): no text until the new scale's raster is up, and the old one is released.
#[test]
fn a_holder_draws_no_raster_of_another_scale() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    rig.draw(h, &want("kokeWM", 120), &mut generation);
    let rescaled = want("kokeWM", 240);
    assert!(
        rig.cache.text(h, &rescaled, &generation).is_none(),
        "not the raster of scale 1"
    );
    assert_eq!(
        rig.cache.usage().gpu_in_use.count,
        0,
        "the old one is released"
    );
    let drawn = rig.draw(h, &rescaled, &mut generation);
    assert_eq!(drawn.key.spec.scale, rescaled.spec.scale);
}

/// A new want (a title changed) keeps the previous raster drawn until its own is up, and
/// then drops the previous one's references.
#[test]
fn a_changed_title_keeps_the_previous_raster_until_the_new_one_is_up() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    let old = rig.draw(h, &want("before", 120), &mut generation);
    let new = want("after", 120);
    let drawn = rig
        .cache
        .text(h, &new, &generation)
        .expect("the previous one");
    assert_eq!(drawn.key, old.key);
    rig.pump();
    assert_eq!(
        rig.cache.text(h, &new, &generation).map(|d| d.key),
        Some(old.key),
        "until the new one is up"
    );
    rig.upload_all(&mut generation);
    let drawn = rig.cache.text(h, &new, &generation).expect("the new one");
    assert_ne!(drawn.key, old.key);
    let usage = rig.cache.usage();
    assert_eq!(usage.cpu.in_use.count, 1, "the previous one is released");
    assert_eq!(usage.gpu_in_use.count, 1);
}

/// A want of a window's decoration, which goes by `names`.
struct Titled {
    want: TextWant,
    names: SharedNames,
}

/// Window `title`'s own title, in the test's font size at scale 1.
fn titled(title: &str) -> Titled {
    Titled {
        want: want(title, 120),
        names: [Arc::new(Names::new("bank", title))].into(),
    }
}

impl TextAsk for Titled {
    fn is(&self, want: &TextWant) -> bool {
        self.want == *want
    }

    fn want(&self) -> TextWant {
        self.want.clone()
    }

    fn under(&self) -> Option<&SharedNames> {
        Some(&self.names)
    }
}

/// The titles that count for what `drawn` shows of an earlier text; none: it is the want's.
fn former(drawn: Option<TextDraw<FakeTexture>>) -> Option<Vec<String>> {
    let former = drawn.expect("drawn").former?;
    Some(former.iter().map(|names| names.title.clone()).collect())
}

/// ADR-045: a title a rule hides stays in the title bar until the next one's raster is up.
#[test]
fn an_earlier_text_goes_by_the_names_it_was_asked_under_until_the_next_is_up() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    let old = rig.draw(h, &titled("secret"), &mut generation);
    assert!(old.former.is_none(), "the want's own text");
    let secret = Some(vec!["secret".to_owned()]);
    // One title after another, before the raster of either: the text drawn is the first's.
    for title in ["on the way", "public"] {
        let drawn = rig.cache.text(h, &titled(title), &generation);
        assert_eq!(former(drawn), secret, "{title}");
    }
    rig.pump();
    let drawn = rig.cache.text(h, &titled("public"), &generation);
    assert_eq!(former(drawn), secret, "until it is up");
    rig.upload_all(&mut generation);
    let drawn = rig.cache.text(h, &titled("public"), &generation);
    assert_eq!(former(drawn), None, "the title's own raster");

    // Back to a title before its next one is up: what is drawn is the want's again.
    assert!(former(rig.cache.text(h, &titled("the next"), &generation)).is_some());
    let drawn = rig.cache.text(h, &titled("public"), &generation);
    assert_eq!(former(drawn), None);
}

/// A text that does not change goes by the window's names as they are now: its own raster holds
/// nothing of the former ones.
#[test]
fn the_same_text_under_other_names_is_no_earlier_text() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    rig.draw(h, &titled("bank"), &mut generation);
    let same = Titled {
        names: titled("another").names,
        ..titled("bank")
    };
    assert_eq!(former(rig.cache.text(h, &same, &generation)), None);
    // The earlier text goes by the names it was last asked under.
    let drawn = rig.cache.text(h, &titled("public"), &generation);
    assert_eq!(former(drawn), Some(vec!["another".to_owned()]));
}

/// An earlier text whose next raster does not come would stay for good, and its window be hidden
/// from every capture for it: it is let go of, and the outputs draw again.
#[test]
fn an_earlier_text_is_let_go_of_once_the_worker_stops() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let (h, other) = (holder(1, 3, 120), holder(2, 3, 120));
    rig.draw(h, &titled("secret"), &mut generation);
    rig.draw(other, &titled("settled"), &mut generation);
    assert!(!rig.cache.unanswered(), "every holder draws its want");
    rig.cache.text(h, &titled("public"), &generation);
    assert!(rig.cache.unanswered(), "the outputs draw again");
    assert!(rig.cache.text(h, &titled("public"), &generation).is_none());
    let settled = rig.cache.text(other, &titled("settled"), &generation);
    assert_eq!(former(settled), None, "a text of its own stays");
}

#[test]
fn an_earlier_text_is_let_go_of_when_the_next_has_no_room() {
    // Room for one title's raster, not for two at once.
    let size = {
        let mut rig = Rig::new(TextCacheLimits::default());
        let drawn = rig.draw(
            holder(9, 3, 120),
            &titled("secret"),
            &mut FakeGeneration::default(),
        );
        drawn.size.0 as usize * drawn.size.1 as usize * 4
    };
    let on_the_cpu = TextCacheLimits {
        cpu: RasterCacheLimits {
            lru_bytes: 16 << 20,
            in_use_bytes: size,
        },
        ..TextCacheLimits::default()
    };
    let on_the_gpu = TextCacheLimits {
        gpu_in_use_bytes: size,
        ..TextCacheLimits::default()
    };
    for limits in [on_the_cpu, on_the_gpu] {
        let mut rig = Rig::new(limits);
        let mut generation = FakeGeneration::default();
        let h = holder(1, 3, 120);
        rig.draw(h, &titled("secret"), &mut generation);
        for _ in 0..4 {
            if let Some(drawn) = rig.cache.text(h, &titled("public"), &generation)
                && drawn.former.is_none()
            {
                break;
            }
            rig.pump();
            rig.cache
                .upload(&mut generation, &mut UploadBudget::per_loop());
        }
        let drawn = rig.cache.text(h, &titled("public"), &generation);
        assert_eq!(former(drawn), None, "{limits:?}: the new title is up");
    }
}

#[test]
fn an_earlier_text_is_let_go_of_when_the_next_does_not_go_up() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    rig.draw(h, &titled("secret"), &mut generation);
    rig.cache.text(h, &titled("public"), &generation);
    rig.pump();
    rig.cache.text(h, &titled("public"), &generation);
    generation.fail.set(true);
    let mut budget = UploadBudget::per_loop();
    let done = rig.cache.upload(&mut generation, &mut budget);
    assert!(done.unshown, "the outputs draw again");
    assert!(rig.cache.text(h, &titled("public"), &generation).is_none());
    generation.fail.set(false);
    rig.upload_all(&mut generation);
    let drawn = rig.cache.text(h, &titled("public"), &generation);
    assert_eq!(former(drawn), None, "up once the uploads go on");
}

/// A raster no window waits for any more is not queued either: while the first one's upload fails,
/// loop after loop, the queue holds what waits and no more.
#[test]
fn rasters_let_go_of_leave_the_queue_while_the_uploads_fail() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    generation.fail.set(true);
    let (first, other) = (holder(1, 3, 120), holder(2, 3, 120));
    rig.cache.text(first, &titled("first"), &generation);
    for n in 0..20 {
        let next = titled(&format!("title {n}"));
        rig.cache.text(other, &next, &generation);
        rig.pump();
        rig.cache.text(first, &titled("first"), &generation);
        rig.cache.text(other, &next, &generation);
        rig.cache
            .upload(&mut generation, &mut UploadBudget::per_loop());
        assert!(rig.cache.usage().uploading <= 2, "loop {n}");
        assert!(rig.cache.uploads.len() <= 2, "loop {n}");
    }
    generation.fail.set(false);
    rig.upload_all(&mut generation);
    for (holder, text) in [(first, "first"), (other, "title 19")] {
        assert!(rig.cache.text(holder, &titled(text), &generation).is_some());
    }
}

/// A request the worker let go of is asked again as its holder is next drawn: the outputs draw,
/// or the earlier text would stay.
#[test]
fn an_earlier_text_whose_request_was_dropped_is_drawn_again() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    rig.draw(h, &titled("secret"), &mut generation);
    rig.cache.text(h, &titled("public"), &generation);
    let dropped = |asked: Vec<(koke_text::SlotKey, koke_text::TextRequest)>| koke_text::Polled {
        dropped: asked.into_iter().map(|(slot, _)| slot).collect(),
        ..koke_text::Polled::default()
    };
    let asked = rig.cache.take_requests();
    assert!(rig.cache.take_results(dropped(asked)), "the outputs draw");
    rig.cache.text(h, &titled("public"), &generation);
    assert_eq!(rig.cache.take_requests().len(), 1, "asked again");
}

/// C3-6 and 4.11: a 16 MiB raster goes up in bands of at most a loop's budget, one band a
/// loop, and is drawn only once all of it is up (no text before).
#[test]
fn a_raster_of_16_mib_goes_up_across_loops_within_each_budget() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 240);
    let mut big = want(&"W".repeat(64), 240);
    big.style = TextStyle::new(FontFamily::SansSerif, 256.0, 400, Overflow::Clip);
    big.room = f32::INFINITY;
    assert!(rig.cache.text(h, &big, &generation).is_none());
    rig.pump();
    rig.cache.text(h, &big, &generation);
    let mut loops = 0;
    while rig.cache.usage().uploading > 0 {
        assert!(
            rig.cache.text(h, &big, &generation).is_none(),
            "not drawn in part"
        );
        rig.cache
            .upload(&mut generation, &mut UploadBudget::per_loop());
        let uploads = generation.take_uploads();
        assert_eq!(uploads.len(), 1, "one band a loop");
        assert!(uploads[0] <= UploadBudget::PER_LOOP, "{uploads:?}");
        loops += 1;
    }
    let drawn = rig.cache.text(h, &big, &generation).expect("all of it");
    let bytes = drawn.size.0 as usize * drawn.size.1 as usize * 4;
    assert!(bytes > 15 << 20, "a raster near its 16 MiB bound: {bytes}");
    assert!(loops >= 16, "{loops} loops");
    assert_eq!(drawn.bands.len(), loops);
    let rows: u32 = drawn.bands.iter().map(|b| b.2).sum();
    assert_eq!(rows, drawn.size.1);
    rig.cache.forget_window(window(1));
    let usage = rig.cache.usage().cpu;
    assert_eq!(usage.in_use.bytes, 0);
    assert_eq!(
        usage.lru.bytes, 0,
        "the oversized raster leaves the idle cache"
    );
}

/// The first upload of a loop passes even past the budget (no raster waits forever).
#[test]
fn a_loop_lets_one_band_through_past_its_budget() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    let w = want("kokeWM", 120);
    rig.cache.text(h, &w, &generation);
    rig.pump();
    rig.cache.text(h, &w, &generation);
    let done = rig.cache.upload(&mut generation, &mut UploadBudget::new(1));
    assert_eq!(done.completed, 1);
    assert!(rig.cache.text(h, &w, &generation).is_some());
    let mut spent = UploadBudget::new(1);
    assert!(spent.take(100));
    assert!(!spent.take(1), "the rest waits for the next loop");
}

/// Past the referenced GPU rasters' bound nothing new goes up (its text is drawn without
/// it); once the first is released the second goes up.
#[test]
fn past_the_gpu_bound_no_new_raster_goes_up() {
    let mut rig = Rig::new(TextCacheLimits {
        gpu_in_use_bytes: 1,
        ..TextCacheLimits::default()
    });
    let mut generation = FakeGeneration::default();
    rig.draw(holder(1, 3, 120), &want("first", 120), &mut generation);
    let (h, w) = (holder(2, 3, 120), want("second", 120));
    rig.cache.text(h, &w, &generation);
    rig.pump();
    rig.cache.text(h, &w, &generation);
    rig.cache
        .upload(&mut generation, &mut UploadBudget::per_loop());
    assert!(rig.cache.text(h, &w, &generation).is_none());
    rig.cache.forget_window(window(1));
    rig.cache
        .upload(&mut generation, &mut UploadBudget::per_loop());
    assert!(rig.cache.text(h, &w, &generation).is_some());
}

/// Past the referenced CPU rasters' bound no new request goes to the worker.
#[test]
fn past_the_cpu_bound_nothing_is_asked() {
    let mut rig = Rig::new(TextCacheLimits {
        cpu: RasterCacheLimits {
            lru_bytes: 16 << 20,
            in_use_bytes: 1,
        },
        ..TextCacheLimits::default()
    });
    let mut generation = FakeGeneration::default();
    rig.draw(holder(1, 3, 120), &want("first", 120), &mut generation);
    assert!(
        rig.cache
            .text(holder(2, 3, 120), &want("second", 120), &generation)
            .is_none()
    );
    assert!(rig.cache.take_requests().is_empty());
}

/// CP-M6-3 G3-5: results asked for all at once (none came before the others were asked)
/// come in within the referenced CPU rasters' bound: one that does not fit is not kept and
/// its holder waits for room without asking again; once a holder lets go, each waiting
/// holder asks once more.
#[test]
fn results_asked_at_once_keep_the_referenced_cpu_bound() {
    let title = |w: u32| format!("kokeWM window {w}");
    let size = {
        let mut rig = Rig::new(TextCacheLimits::default());
        let mut generation = FakeGeneration::default();
        let drawn = rig.draw(holder(99, 3, 360), &want(&title(0), 360), &mut generation);
        drawn.size.0 as usize * drawn.size.1 as usize * 4
    };
    let bound = 3 * size + size / 2;
    let mut rig = Rig::new(TextCacheLimits {
        cpu: RasterCacheLimits {
            lru_bytes: 16 << 20,
            in_use_bytes: bound,
        },
        ..TextCacheLimits::default()
    });
    let mut generation = FakeGeneration::default();
    let holders: Vec<(TextHolder, TextWant)> = (1..=8)
        .map(|w| (holder(w, 3, 360), want(&title(w), 360)))
        .collect();
    for (h, w) in &holders {
        assert!(rig.cache.text(*h, w, &generation).is_none());
    }
    let asked = rig.cache.take_requests();
    assert_eq!(asked.len(), 8, "all asked before any came");
    for (slot, request) in asked {
        rig.worker.request(slot, request);
    }
    let mut taken = 0;
    for _ in 0..10_000 {
        let koke_text::Polled {
            results,
            fonts,
            dropped,
        } = rig.worker.poll();
        rig.cache.take_results(koke_text::Polled {
            results: Vec::new(),
            fonts,
            dropped,
        });
        for result in results {
            rig.cache.take_results(koke_text::Polled {
                results: vec![result],
                ..koke_text::Polled::default()
            });
            taken += 1;
            let in_use = rig.cache.usage().cpu.in_use.bytes;
            assert!(in_use <= bound, "after {taken} results: {in_use} > {bound}");
        }
        if taken == holders.len() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(taken, holders.len());
    rig.upload_all(&mut generation);
    let shown: Vec<TextHolder> = holders
        .iter()
        .filter(|(h, w)| rig.cache.text(*h, w, &generation).is_some())
        .map(|(h, _)| *h)
        .collect();
    assert!(
        (1..holders.len()).contains(&shown.len()),
        "some fit, the others wait: {} shown",
        shown.len()
    );
    for _ in 0..3 {
        for (h, w) in &holders {
            rig.cache.text(*h, w, &generation);
        }
        assert!(
            rig.cache.take_requests().is_empty(),
            "a waiting holder does not ask again while nothing is let go"
        );
        rig.cache.take_results(rig.worker.poll());
        assert!(rig.cache.usage().cpu.in_use.bytes <= bound);
    }
    let gone = shown[0];
    rig.cache.forget_window(gone.window);
    let left: Vec<&(TextHolder, TextWant)> = holders.iter().filter(|(h, _)| *h != gone).collect();
    for (h, w) in &left {
        rig.cache.text(*h, w, &generation);
    }
    let asked = rig.cache.take_requests();
    assert_eq!(
        asked.len(),
        holders.len() - shown.len(),
        "each waiting holder asks once more"
    );
    for (h, w) in &left {
        rig.cache.text(*h, w, &generation);
    }
    assert!(rig.cache.take_requests().is_empty(), "once");
}

/// A result for a window unmapped meanwhile reaches no holder: its raster goes to the LRU.
#[test]
fn a_result_for_a_gone_window_reaches_no_new_holder() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let generation = FakeGeneration::default();
    rig.cache
        .text(holder(1, 3, 120), &want("gone", 120), &generation);
    for (slot, request) in rig.cache.take_requests() {
        rig.worker.request(slot, request);
    }
    rig.cache.forget_window(window(1));
    rig.pump();
    let usage = rig.cache.usage();
    assert_eq!(usage.holders, 0);
    // A request not sent yet goes with its holder.
    rig.cache
        .text(holder(2, 3, 120), &want("unsent", 120), &generation);
    rig.cache.forget_window(window(2));
    assert!(rig.cache.take_requests().is_empty());
    assert_eq!((usage.cpu.in_use.count, usage.gpu_in_use.count), (0, 0));
    assert_eq!(usage.uploading, 0);
}

/// J-3769 (CP-M6-1's C3-6): a title that changes every loop fills the worker with requests
/// that later ones supersede; only the last one's raster is taken up and drawn, and no
/// superseded result is left referenced.
#[test]
fn superseded_results_leave_only_the_last_title() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    for i in 0..50 {
        rig.cache
            .text(h, &want(&format!("title {i}"), 120), &generation);
        for (slot, request) in rig.cache.take_requests() {
            rig.worker.request(slot, request);
        }
        rig.cache.take_results(rig.worker.poll());
    }
    let last = want("title 49", 120);
    rig.pump();
    rig.cache.text(h, &last, &generation);
    rig.upload_all(&mut generation);
    let drawn = rig
        .cache
        .text(h, &last, &generation)
        .expect("the last title");
    let usage = rig.cache.usage();
    assert_eq!(usage.cpu.in_use.count, 1, "{usage:?}");
    assert_eq!(usage.gpu_in_use.count, 1);
    assert!(usage.cpu.in_use.bytes >= drawn.size.0 as usize * drawn.size.1 as usize * 4);
    assert_eq!(rig.worker.accounts().results.count, 0);
}

/// The ledgers: the bands' textures and the CPU bytes while held, none once everything is
/// released and the LRUs hold nothing (the end's oracle (a)).
#[test]
fn the_ledgers_count_what_is_held_and_end_at_zero() {
    let mut rig = Rig::new(TextCacheLimits {
        cpu: RasterCacheLimits {
            lru_bytes: 0,
            in_use_bytes: 64 << 20,
        },
        gpu_lru_bytes: 0,
        ..TextCacheLimits::default()
    });
    let mut generation = FakeGeneration::default();
    for w in 1..=3 {
        rig.draw(
            holder(w, 3, 120),
            &want(&format!("title {w}"), 120),
            &mut generation,
        );
    }
    let census = rig.census.snapshot();
    assert_eq!(census.count(UI_TEXT_TEXTURES), 3);
    assert_eq!(
        census.bytes(UI_TEXT_RASTER_BYTES),
        rig.cache.usage().cpu.in_use.bytes as u64
    );
    for w in 1..=3 {
        rig.cache.forget_window(window(w));
    }
    let census = rig.census.snapshot();
    assert_eq!(census.count(UI_TEXT_TEXTURES), 0);
    assert_eq!(census.count(UI_TEXT_RASTER_BYTES), 0);
    assert_eq!(census.bytes(UI_TEXT_RASTER_BYTES), 0);
    assert_eq!(generation.live_textures(), 0, "the table sweeps them all");
}

/// 4.9, "the text texture's upload recorded, before the submit" and "an old handle drawn": a
/// loss after the upload; the next generation's draw gets no handle of the earlier one, and
/// the next upload sends the raster up again from its CPU copy, unasked of the worker.
#[test]
fn a_loss_after_the_upload_goes_up_again_in_the_next_generation() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut earlier = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    rig.draw(h, &w, &mut earlier);
    let mut next = FakeGeneration::default();
    assert!(
        rig.cache.text(h, &w, &next).is_none(),
        "no handle of the earlier generation is handed out"
    );
    let done = rig.cache.upload(&mut next, &mut UploadBudget::per_loop());
    assert_eq!((done.stale, done.completed), (1, 1));
    let drawn = rig.cache.text(h, &w, &next).expect("up again");
    assert!(drawn.bands.iter().all(|b| next.holds(&b.0)));
    assert!(drawn.bands.iter().all(|b| !earlier.holds(&b.0)));
    assert!(
        rig.cache.take_requests().is_empty(),
        "the CPU raster is reused"
    );
    assert_eq!(
        earlier.live_textures(),
        0,
        "the earlier textures are let go"
    );
}

/// 4.9, "the GPU LRU's eviction with an in-flight reference": a raster evicted while a
/// frame still holds its texture; the texture lives, and is counted (judgment-log 145, C2-6
/// of the M8 review), until the frame lets go of it.
#[test]
fn an_eviction_in_flight_keeps_the_texture_until_the_frame_lets_go() {
    let mut rig = Rig::new(TextCacheLimits {
        gpu_lru_bytes: 0,
        ..TextCacheLimits::default()
    });
    let mut generation = FakeGeneration::default();
    let in_flight = rig.draw(holder(1, 3, 120), &want("kokeWM", 120), &mut generation);
    rig.cache.forget_window(window(1));
    assert_eq!(rig.cache.usage().gpu_lru.count, 0, "evicted");
    assert_eq!(generation.live_textures(), 1, "the frame still holds it");
    assert_eq!(
        rig.census.snapshot().count(UI_TEXT_TEXTURES),
        1,
        "counted while it lives"
    );
    drop(in_flight);
    assert_eq!(generation.live_textures(), 0);
    assert_eq!(rig.census.snapshot().count(UI_TEXT_TEXTURES), 0);
}

/// 4.9, "a worker result after the recovery": a result taken before the loss goes up in the
/// next generation without being asked again (results are not of a GPU generation).
#[test]
fn a_result_of_before_the_loss_goes_up_in_the_next_generation() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let earlier = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    rig.cache.text(h, &w, &earlier);
    rig.pump();
    rig.cache.text(h, &w, &earlier);
    drop(earlier);
    let mut next = FakeGeneration::default();
    rig.cache.upload(&mut next, &mut UploadBudget::per_loop());
    assert!(rig.cache.text(h, &w, &next).is_some());
    assert!(rig.cache.take_requests().is_empty());
}

/// 4.9, "the new device's creation fails" and a failed upload: the CPU rasters stay; a later
/// generation takes them up.
#[test]
fn a_failed_generation_keeps_the_cpu_rasters() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut earlier = FakeGeneration::default();
    let (h, w) = (holder(1, 3, 120), want("kokeWM", 120));
    rig.draw(h, &w, &mut earlier);
    let cpu = rig.cache.usage().cpu;
    drop(earlier);
    let mut failing = FakeGeneration::default();
    failing.fail.set(true);
    let done = rig
        .cache
        .upload(&mut failing, &mut UploadBudget::per_loop());
    assert_eq!((done.stale, done.completed), (1, 0));
    assert!(rig.cache.text(h, &w, &failing).is_none());
    assert_eq!(rig.cache.usage().cpu, cpu, "the CPU rasters stay");
    let mut next = FakeGeneration::default();
    rig.upload_all(&mut next);
    assert!(rig.cache.text(h, &w, &next).is_some());
}

/// 4.9's L2 of a hundred losses (ten SSD windows on outputs of two scales): after each,
/// every title goes up again in the new generation from its CPU raster, nothing is asked of
/// the worker, no earlier generation is kept alive by a handle (one generation lives: the
/// fake's `gpu.devices == 1`), and the ledger counts the new generation's textures only.
#[test]
fn a_hundred_losses_keep_one_generation_and_reuse_the_cpu_rasters() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let holders: Vec<(TextHolder, TextWant)> = (1..=10)
        .flat_map(|w| {
            [120, 180].map(|wire| (holder(w, 3, wire), want(&format!("window {w}"), wire)))
        })
        .collect();
    let mut generation = FakeGeneration::default();
    for (h, w) in &holders {
        rig.draw(*h, w, &mut generation);
    }
    let cpu = rig.cache.usage().cpu;
    let mut generations: Vec<Weak<()>> = vec![Rc::downgrade(&generation.identity)];
    for loss in 0..100 {
        generation = FakeGeneration::default();
        generations.push(Rc::downgrade(&generation.identity));
        rig.upload_all(&mut generation);
        for (h, w) in &holders {
            let drawn = rig.cache.text(*h, w, &generation).expect("drawn again");
            assert!(drawn.bands.iter().all(|b| generation.holds(&b.0)));
        }
        let alive = generations.iter().filter(|g| g.strong_count() > 0).count();
        assert_eq!(alive, 1, "loss {loss}: one generation lives");
        assert!(rig.cache.take_requests().is_empty(), "loss {loss}: unasked");
        assert_eq!(
            rig.cache.usage().cpu,
            cpu,
            "loss {loss}: the CPU rasters are reused"
        );
        assert_eq!(
            rig.census.snapshot().count(UI_TEXT_TEXTURES),
            generation.live_textures() as u64,
            "loss {loss}: the ledger counts the new generation's"
        );
    }
}

/// m6-s11 2's s11-edges (WS): once every raster of the generation before a device rebuild
/// that a holder still shows is up again (across loops, within each one's budget), one INFO
/// tells how many went up and how many unshown ones were let go; not before the last is up.
#[test]
fn the_rasters_up_again_after_a_rebuild_are_told_once_all_are_up() {
    use crate::testkit::log_capture::capture;
    const TOLD: &str = "the decorations' text rasters went up again after a device rebuild";
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut earlier = FakeGeneration::default();
    rig.draw(holder(1, 3, 120), &want("first", 120), &mut earlier);
    rig.draw(holder(2, 3, 120), &want("second", 120), &mut earlier);
    rig.draw(holder(3, 3, 120), &want("closed", 120), &mut earlier);
    rig.cache.forget_window(window(3));
    let mut next = FakeGeneration::default();
    let (first, log) = capture(|| rig.cache.upload(&mut next, &mut UploadBudget::new(1)));
    assert_eq!((first.stale, first.completed), (3, 1), "one band a loop");
    assert!(log.lines(TOLD).is_empty(), "told before the last is up");
    let (second, log) = capture(|| rig.cache.upload(&mut next, &mut UploadBudget::new(1)));
    assert_eq!((second.stale, second.completed), (0, 1));
    let told = log.lines(TOLD);
    let [line] = &told[..] else {
        panic!("told once: {told:?}");
    };
    assert_eq!(line.level, tracing::Level::INFO);
    assert_eq!(
        (line.field("rasters"), line.field("dropped")),
        (Some("2"), Some("1"))
    );
    crate::testkit::pinned_log::assert_pinned(line, &[]);
    let (_, log) = capture(|| rig.cache.upload(&mut next, &mut UploadBudget::per_loop()));
    assert!(log.lines(TOLD).is_empty(), "told once a rebuild");
}

/// J-4798: a box that springs wider or narrower while its text fits (a frame that maximizes,
/// a mark that comes beside the title) draws the raster it has: nothing is asked of the
/// worker and nothing goes up again, frame after frame.
#[test]
fn a_room_that_springs_while_the_text_fits_keeps_its_raster() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    let first = rig.draw(h, &want("soak one", 120), &mut generation);
    generation.take_uploads();
    for frame in 0..200u16 {
        let mut w = want("soak one", 120);
        w.room = 400.0 + f32::from(frame) * 7.37;
        let drawn = rig.cache.text(h, &w, &generation).map(|d| d.key);
        assert_eq!(drawn, Some(first.key), "frame {frame}");
        assert!(
            rig.cache.take_requests().is_empty(),
            "frame {frame}: asked again"
        );
        rig.cache
            .upload(&mut generation, &mut UploadBudget::per_loop());
    }
    assert!(generation.take_uploads().is_empty(), "uploaded again");
    let usage = rig.cache.usage();
    assert_eq!((usage.gpu_in_use.count, usage.gpu_lru.count), (1, 0));
}

/// A holder whose request was asked within its room, before another holder of the same run
/// (in another color) taught the cache the run's whole shape, and whose room then springs
/// while the run fits, still asks for the whole shape's raster in its color: the answer to
/// its room's request is no longer what it wants, so it would otherwise wait for nothing.
#[test]
fn a_room_asked_before_the_whole_shape_was_known_asks_again_for_it() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    rig.draw(holder(9, 3, 120), &want("warm", 120), &mut generation);
    let h = holder(2, 3, 120);
    let at = |room: f32| {
        let mut w = want("terminal", 120);
        w.room = room;
        w.spec.paint = koke_text::RasterPaint::Color([255, 0, 0, 255]);
        w
    };
    assert!(rig.cache.text(h, &at(300.0), &generation).is_none());
    let in_flight = rig.cache.take_requests();
    assert_eq!(in_flight.len(), 1);
    rig.draw(holder(1, 3, 120), &want("terminal", 120), &mut generation);
    rig.cache.text(h, &at(310.0), &generation);
    for (slot, request) in in_flight {
        rig.worker.request(slot, request);
    }
    rig.pump();
    let mut drawn = None;
    for _ in 0..4 {
        drawn = rig.cache.text(h, &at(310.0), &generation);
        if drawn.is_some() {
            break;
        }
        rig.pump();
        rig.cache.text(h, &at(310.0), &generation);
        rig.upload_all(&mut generation);
    }
    assert!(drawn.is_some(), "{:?}", rig.cache.usage());
}

/// The room that cuts a text (its ellipsis) still sets it anew, narrower; a room it fits in
/// again draws the whole run's raster.
#[test]
fn a_room_that_cuts_the_text_sets_it_anew() {
    let mut rig = Rig::new(TextCacheLimits::default());
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    let whole = rig.draw(h, &want("a title that is cut", 120), &mut generation);
    let mut narrow = want("a title that is cut", 120);
    narrow.room = 40.0;
    let cut = settled(&mut rig, h, &narrow, &mut generation);
    assert_ne!(cut.key, whole.key);
    assert!(cut.size.0 < whole.size.0, "{:?} {:?}", cut.size, whole.size);
    let mut wide = want("a title that is cut", 120);
    wide.room = 900.0;
    let again = settled(&mut rig, h, &wide, &mut generation);
    assert_eq!(again.key, whole.key, "the whole run's raster");
}

/// What `h` draws of `w` once everything asked came back and went up.
fn settled(
    rig: &mut Rig,
    h: TextHolder,
    w: &TextWant,
    generation: &mut FakeGeneration,
) -> super::TextDraw<super::testing::FakeTexture> {
    rig.cache.text(h, w, generation);
    rig.pump();
    rig.cache.text(h, w, generation);
    rig.upload_all(generation);
    rig.cache.text(h, w, generation).expect("drawn")
}

/// The shapes known stay within their bound however many rooms cut a text.
#[test]
fn the_shapes_known_stay_within_their_bound() {
    let limits = TextCacheLimits {
        shapes: 8,
        ..TextCacheLimits::default()
    };
    let mut rig = Rig::new(limits);
    let mut generation = FakeGeneration::default();
    let h = holder(1, 3, 120);
    for cut in 0..40u16 {
        let mut w = want("a title that is cut at every room", 120);
        w.room = 20.0 + f32::from(cut) * 3.0;
        rig.draw(h, &w, &mut generation);
        assert!(rig.cache.usage().shapes <= 8, "{:?}", rig.cache.usage());
    }
}

/// J-4799: the unreferenced GPU rasters are held within a count as well as their bytes (each
/// one's texture costs the driver's objects besides its texels, which its bytes do not tell);
/// the least recently released go first.
#[test]
fn the_gpu_lru_holds_at_most_its_count() {
    let limits = TextCacheLimits {
        gpu_lru_count: 4,
        ..TextCacheLimits::default()
    };
    let mut rig = Rig::new(limits);
    let mut generation = FakeGeneration::default();
    for n in 0..10 {
        rig.draw(
            holder(n, 3, 120),
            &want(&format!("title {n}"), 120),
            &mut generation,
        );
        rig.cache.forget_window(window(n));
        let usage = rig.cache.usage();
        assert!(usage.gpu_lru.count <= 4, "{usage:?}");
    }
    assert_eq!(rig.cache.usage().gpu_lru.count, 4);
    let newest = rig
        .cache
        .text(holder(20, 3, 120), &want("title 9", 120), &generation);
    assert!(newest.is_some(), "the latest released is kept");
    let oldest = rig
        .cache
        .text(holder(21, 3, 120), &want("title 0", 120), &generation);
    assert!(oldest.is_none(), "the first released went");
}

mod measure {
    //! J-3768: `impl koke_ui::TextMeasure` over the worker's measures: the UI run's style
    //! mapped onto koke-text's, the natural width, and the runs measured by an estimate
    //! listed once, for their shapes and a new layout.

    use std::sync::Arc;

    use koke_text::{Measure, TextStyle};
    use koke_ui::{
        Combination, Content, Decoration, FontFamily, GenericFamily, Insets, LayoutInput, Length,
        Node, NodeId, PointerState, Selection, Style, Text, TextMeasure, TextRun, Tree,
        WindowFacts, WindowSize, layout,
    };

    use super::super::measure::{LayoutMeasure, ShapeMeasures, run_style};
    use super::Rig;
    use crate::app::ui::text_cache::TextCacheLimits;

    struct FakeShapes {
        exact: bool,
    }

    impl ShapeMeasures for FakeShapes {
        fn measure(&self, text: &str, style: &TextStyle, room: f32) -> Measure {
            assert!(room.is_infinite(), "a layout measures the natural width");
            Measure {
                width: text.chars().count() as f32 * 10.0,
                height: style.line_height(),
                baseline: style.size(),
                exact: self.exact,
            }
        }
    }

    fn run<'a>(text: &'a str, family: &'a FontFamily) -> TextRun<'a> {
        TextRun {
            text,
            family,
            size: 20.0,
            weight: 700,
        }
    }

    #[test]
    fn an_estimate_lists_its_run_once_for_its_shape() {
        let shapes = FakeShapes { exact: false };
        let measure = LayoutMeasure::new(&shapes);
        let family = FontFamily::default();
        let size = measure.measure(&run("kokeWM", &family));
        assert_eq!((size.width, size.height, size.baseline), (60.0, 25.0, 20.0));
        measure.measure(&run("kokeWM", &family));
        measure.measure(&run("other", &family));
        let asked = measure.into_inexact();
        assert_eq!(asked.len(), 2, "each run once");
        assert_eq!(asked[0].text, "kokeWM");
        assert!(asked[0].max_width.is_infinite());
        assert!(asked[0].raster.is_none(), "a shape only");
        assert_eq!(asked[0].style.weight(), 700);

        let exact = FakeShapes { exact: true };
        let measure = LayoutMeasure::new(&exact);
        measure.measure(&run("kokeWM", &family));
        assert!(
            measure.into_inexact().is_empty(),
            "nothing to lay out again"
        );
    }

    #[test]
    fn a_run_style_maps_family_size_weight_and_overflow() {
        let rows = [
            (
                FontFamily::Generic(GenericFamily::SansSerif),
                koke_text::FontFamily::SansSerif,
            ),
            (
                FontFamily::Generic(GenericFamily::Serif),
                koke_text::FontFamily::Serif,
            ),
            (
                FontFamily::Generic(GenericFamily::Monospace),
                koke_text::FontFamily::Monospace,
            ),
            (
                FontFamily::Name("Noto Sans".into()),
                koke_text::FontFamily::Named("Noto Sans".into()),
            ),
        ];
        for (ui, text) in rows {
            let style = run_style(&ui, 13.5, 1000, koke_ui::Overflow::Clip);
            assert_eq!(style.family(), &text);
            assert_eq!(style.size(), 13.5);
            assert_eq!(style.weight(), 900, "clamped");
            assert_eq!(style.overflow(), koke_text::Overflow::Clip);
        }
        let style = run_style(
            &FontFamily::default(),
            20.0,
            50,
            koke_ui::Overflow::Ellipsis,
        );
        assert_eq!(style.weight(), 100);
        assert_eq!(style.overflow(), koke_text::Overflow::Ellipsis);
    }

    fn title_tree() -> Arc<Tree> {
        let title = Node::new(3, Content::Text(Text::WindowTitle)).with_style(Style {
            font_weight: Some(400),
            ..Style::default()
        });
        let bar = Node::boxed(2, vec![title]).with_style(Style {
            height: Some(Length::Px(28.0)),
            ..Style::default()
        });
        let root = Node::boxed(1, vec![bar, Node::new(4, Content::ClientArea)]).with_style(Style {
            direction: Some(koke_ui::Direction::Column),
            ..Style::default()
        });
        Arc::new(
            Tree::new(Decoration {
                insets: Insets {
                    top: 28,
                    right: 0,
                    bottom: 0,
                    left: 0,
                },
                root,
                ..Decoration::default()
            })
            .expect("a tree"),
        )
    }

    fn title_width(tree: &Tree, measure: &dyn TextMeasure) -> f64 {
        let facts = WindowFacts {
            title: "kokeWM terminal",
            ..WindowFacts::default()
        };
        let selection = Selection::new(tree, Combination(0), &PointerState::default());
        let input = LayoutInput::new(
            tree,
            &selection,
            &facts,
            WindowSize {
                width: 400,
                height: 100,
            },
            measure,
        );
        let laid = layout(&input);
        f64::from(
            laid.get(NodeId(3))
                .and_then(|l| l.text)
                .expect("measured")
                .width,
        )
    }

    /// With the real worker: a layout before the shape is an estimate and lists the run;
    /// once the shape came, the layout made again measures it exactly, as the shape is.
    #[test]
    fn a_layout_is_exact_once_the_listed_shapes_came() {
        let mut rig: Rig = Rig::new(TextCacheLimits::default());
        let tree = title_tree();
        let measure = LayoutMeasure::new(&rig.worker);
        let estimate = title_width(&tree, &measure);
        let asked = measure.into_inexact();
        assert_eq!(asked.len(), 1);
        assert_eq!(estimate, 0.0, "no width before any shape of it");
        let slot = koke_text::SlotKey { owner: 1, run: 0 };
        rig.worker.request(slot, asked[0].clone());
        let mut natural = None;
        for _ in 0..10_000 {
            if let Some(r) = rig.worker.poll().results.pop() {
                natural = Some(r.metrics.natural_width);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let natural = natural.expect("the shape came");
        let measure = LayoutMeasure::new(&rig.worker);
        let exact = title_width(&tree, &measure);
        assert!(measure.into_inexact().is_empty());
        assert_eq!(exact, f64::from(natural));
        assert!(exact > 0.0);
    }
}

mod shadows;
