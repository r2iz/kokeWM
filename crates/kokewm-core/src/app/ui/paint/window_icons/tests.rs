// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Arc;
use std::time::Duration;

use koke_geom::Scale120;
use koke_resource::census::Census;
use koke_time::Clock as _;

use crate::app::clock::MonotonicClock;
use crate::app::ui::paint::decorations::UiPaint;
use crate::app::ui::paint::testing::RecordingStore;
use crate::app::ui::test_support::window;
use crate::app::ui::text_cache::testing::library;
use crate::icons::ProtocolIconBuffer;

use super::*;

#[test]
fn scale_specific_rasters_replace_the_fallback_and_upload_again_after_gpu_loss() {
    let (ping, _source) = calloop::ping::make_ping().unwrap();
    let mut icons = WindowIcons::default();
    icons.set_worker(IconWorker::spawn(None, ping.clone()).unwrap(), ping);
    let window = window(1);
    let buffers = [16, 20, 24, 32]
        .map(|edge| ProtocolIconBuffer {
            scale: 1,
            bitmap: Arc::new(IconBitmap::new(
                edge,
                edge,
                [0, 0, 0, 255].repeat((edge * edge) as usize),
            )),
        })
        .into();
    icons.set_sources(
        window,
        "",
        Some(Arc::new(ProtocolIcon::new(None, buffers))),
        size(24),
    );
    let mut store = RecordingStore::default();
    let census = Census::default();
    let mut previous = None;
    for (scale, expected) in [(180, 24), (120, 16), (150, 20), (180, 24), (240, 32)] {
        let target = IconSize::new(16.0, Scale120::from_wire(scale).unwrap());
        assert_eq!(target.physical(), expected);
        let deadline = MonotonicClock
            .now()
            .checked_add(Duration::from_secs(5))
            .unwrap();
        loop {
            let drawn = icons.drawn(window, target, &store);
            if let Some((image, content)) = drawn {
                if image.size == (expected, expected) {
                    assert_ne!(previous.replace(content), Some(content));
                    break;
                }
                assert!(previous.is_some(), "earlier raster is the fallback");
            }
            icons.poll();
            icons.upload(&mut store, &mut UploadBudget::per_loop(), &census);
            assert!(MonotonicClock.now() < deadline);
            std::thread::yield_now();
        }
    }
    let mut rebuilt = RecordingStore::default();
    let target = IconSize::new(16.0, Scale120::from_wire(240).unwrap());
    assert!(icons.drawn(window, target, &rebuilt).is_none());
    assert!(
        icons
            .upload(&mut rebuilt, &mut UploadBudget::per_loop(), &census)
            .0
    );
    let (image, content) = icons.drawn(window, target, &rebuilt).unwrap();
    assert_eq!(image.size, (32, 32));
    assert_ne!(Some(content), previous);
}

#[test]
fn an_icon_waiting_on_a_full_gpu_cache_is_uploaded_on_the_next_pass() {
    let mut icons = WindowIcons::default();
    let mut store = RecordingStore::default();
    let census = Census::default();
    let old = store
        .upload(1, 1, &[0, 0, 0, 255], census.track_bytes(GPU_ICONS, 4))
        .unwrap();
    for index in 1..=GPU_ENTRIES as u32 {
        icons.gpu.insert(
            (window(index), size(16)),
            GpuIcon {
                image: UiImage {
                    texture: old.clone(),
                    size: (1, 1),
                },
                content: 1,
                bytes: 4,
                used: 1,
                used_at_size: 1,
            },
        );
    }
    icons.gpu_bytes = GPU_ENTRIES * 4;
    icons.serial = 1;
    let window = window(GPU_ENTRIES as u32 + 1);
    let target = size(32);
    icons.set_sources(window, "app", None, target);
    icons.apply_result(window, target, Some(raster(1)));
    assert!(icons.drawn(window, target, &store).is_none());

    assert_eq!(
        icons.upload(&mut store, &mut UploadBudget::per_loop(), &census),
        (false, true)
    );
    assert!(!icons.gpu.contains_key(&(window, target)));
    assert_eq!(
        icons.upload(&mut store, &mut UploadBudget::per_loop(), &census),
        (true, false)
    );
    assert!(icons.gpu.contains_key(&(window, target)));
    assert_eq!(icons.gpu.len(), GPU_ENTRIES);
}

#[test]
fn a_full_gpu_cache_retries_until_one_outputs_icon_can_be_evicted() {
    output_releases_a_full_gpu_cache(false);
}

#[test]
fn a_powered_off_output_leaves_the_gpu_cache_available_to_lit_outputs() {
    output_releases_a_full_gpu_cache(true);
}

#[test]
fn a_dark_output_releases_its_icon_pins_before_the_next_paint() {
    let mut fixture = crate::testkit::fixture::Fixture::new().unwrap();
    let id = fixture.state().outputs.iter().next().unwrap().0;
    let key = (window(1), size(16));
    let state = fixture.state_mut();
    state
        .ui_paint
        .icons
        .output_icons
        .insert(id, BTreeMap::from([(key, IconUse::Exact)]));
    state.set_output_lit(id, false);
    assert!(state.outputs.get(id).is_some());
    assert!(state.ui_paint.icons.output_usage(key).is_none());
}

fn output_releases_a_full_gpu_cache(power_off: bool) {
    let mut store = RecordingStore::default();
    let census = Census::default();
    let mut paint = UiPaint::new(&census, library());
    let icons = &mut paint.icons;
    let small = size(16);
    let large = size(32);
    for index in 1..=(GPU_ENTRIES as u32 / 2) {
        let id = window(index);
        icons.set_sources(id, "app", None, small);
        for icon_size in [small, large] {
            icons.want_size(id, icon_size);
            icons.apply_result(id, icon_size, Some(raster(1)));
            icons.drawn(id, icon_size, &store);
            assert!(
                icons
                    .upload(&mut store, &mut UploadBudget::per_loop(), &census)
                    .0
            );
        }
    }
    let incoming = window(GPU_ENTRIES as u32 + 1);
    icons.set_sources(incoming, "app", None, large);
    icons.apply_result(incoming, large, Some(raster(3)));
    assert!(icons.drawn(incoming, large, &store).is_none());

    let draw_output = |icons: &mut WindowIcons<_>, output, target, count, store: &_| {
        icons.begin_output(output);
        for index in 1..=count {
            assert!(icons.drawn(window(index), target, store).is_some());
        }
        icons.finish_output();
    };
    let count = GPU_ENTRIES as u32 / 2;
    draw_output(icons, OutputId(1), small, count, &store);
    draw_output(icons, OutputId(2), large, count, &store);
    for _ in 0..3 {
        assert!(
            !icons
                .upload(&mut store, &mut UploadBudget::per_loop(), &census)
                .0
        );
    }
    if power_off {
        paint.follow_outputs([(OutputId(1), true), (OutputId(2), false)]);
    } else {
        draw_output(icons, OutputId(2), large, count - 1, &store);
    }
    let icons = &mut paint.icons;
    assert!(
        icons
            .upload(&mut store, &mut UploadBudget::per_loop(), &census)
            .0
    );
    assert!(icons.drawn(incoming, large, &store).is_some());
    assert_eq!(icons.gpu.len(), GPU_ENTRIES);
    assert!((1..=count).all(|index| icons.gpu.contains_key(&(window(index), small))));
}

#[test]
fn resolving_a_replacement_keeps_the_previous_icon_until_all_drawn_sizes_can_switch() {
    let mut icons = WindowIcons::default();
    let mut store = RecordingStore::default();
    let census = Census::default();
    let id = window(1);
    let small = size(16);
    let large = size(32);
    let upload = |icons: &mut WindowIcons<_>, store: &mut _| {
        icons
            .upload(store, &mut UploadBudget::per_loop(), &census)
            .0
    };
    icons.set_sources(id, "first", None, small);
    icons.want_size(id, large);
    assert_eq!(icons.apply_result(id, small, Some(raster(1))), Some(true));
    icons.apply_result(id, large, Some(raster(1)));
    icons.drawn(id, small, &store);
    icons.drawn(id, large, &store);
    assert!(upload(&mut icons, &mut store));
    let small_before = icons.drawn(id, small, &store).unwrap().1;
    let large_before = icons.drawn(id, large, &store).unwrap().1;

    icons.set_sources(id, "second", None, small);
    assert_eq!(icons.drawn(id, small, &store).unwrap().1, small_before);
    assert_eq!(icons.drawn(id, large, &store).unwrap().1, large_before);
    assert_eq!(icons.apply_result(id, small, Some(raster(2))), None);
    assert!(!upload(&mut icons, &mut store));
    assert_eq!(icons.drawn(id, small, &store).unwrap().1, small_before);
    icons.apply_result(id, large, Some(raster(2)));
    assert!(upload(&mut icons, &mut store));
    let small_after = icons.drawn(id, small, &store).unwrap().1;
    let large_after = icons.drawn(id, large, &store).unwrap().1;
    assert_ne!(small_before, small_after);
    assert_ne!(large_before, large_after);

    icons.set_sources(id, "", None, small);
    assert_eq!(icons.drawn(id, small, &store).unwrap().1, small_after);
    assert_eq!(icons.apply_result(id, small, None), Some(false));
    assert!(icons.drawn(id, small, &store).is_none());
    assert!(icons.drawn(id, large, &store).is_none());
    assert!(icons.gpu.is_empty());
}

#[test]
fn a_replacement_can_use_its_new_fallback_after_a_raster_is_evicted() {
    let mut icons = WindowIcons::default();
    let mut store = RecordingStore::default();
    let census = Census::default();
    let id = window(1);
    let small = size(16);
    let large = size(32);
    icons.set_sources(id, "first", None, small);
    icons.want_size(id, large);
    for target in [small, large] {
        icons.apply_result(id, target, Some(raster(1)));
        icons.drawn(id, target, &store);
    }
    assert!(
        icons
            .upload(&mut store, &mut UploadBudget::per_loop(), &census)
            .0
    );
    let previous = icons.drawn(id, small, &store).unwrap().1;

    icons.set_sources(id, "second", None, small);
    for target in [small, large] {
        icons.apply_result(id, target, Some(raster(2)));
    }
    icons.remove_raster((id, large));
    assert!(
        icons
            .upload(&mut store, &mut UploadBudget::per_loop(), &census)
            .0
    );
    let current = icons.drawn(id, small, &store).unwrap().1;
    assert_ne!(previous, current);
    assert_eq!(icons.drawn(id, large, &store).unwrap().1, current);
    assert!(icons.queued.contains(&(id, large)));
}

#[test]
fn the_cpu_raster_limit_evicts_the_least_recently_used_inactive_raster() {
    let mut icons = WindowIcons::default();
    let store = RecordingStore::default();
    let target = size(256);
    let count = (CPU_BYTES / (256 * 256 * 4)) as u32;
    let bitmap = || Arc::new(IconBitmap::new(256, 256, vec![0; 256 * 256 * 4]));
    for index in 1..=count {
        let id = window(index);
        icons.set_sources(id, "app", None, target);
        icons.apply_result(id, target, Some(bitmap()));
    }
    assert_eq!(icons.cpu_bytes, CPU_BYTES);
    icons.drawn(window(1), target, &store);

    let incoming = window(count + 1);
    icons.set_sources(incoming, "app", None, target);
    icons.apply_result(incoming, target, Some(bitmap()));
    assert!(icons.rasters.contains_key(&(window(1), target)));
    assert!(!icons.rasters.contains_key(&(window(2), target)));
    assert!(icons.rasters.contains_key(&(incoming, target)));
    assert_eq!(icons.cpu_bytes, CPU_BYTES);

    for index in (1..=count + 1).filter(|&index| index != 2) {
        icons.drawn(window(index), target, &store);
    }
    let over = window(count + 2);
    icons.set_sources(over, "app", None, target);
    icons.apply_result(over, target, Some(bitmap()));
    assert!(!icons.rasters.contains_key(&(over, target)));
    assert_eq!(icons.cpu_bytes, CPU_BYTES);
}

#[test]
fn a_cpu_raster_retries_and_uploads_without_redrawing_its_output_first() {
    let mut icons = WindowIcons::default();
    let mut store = RecordingStore::default();
    let census = Census::default();
    let target = size(256);
    let bytes = 256 * 256 * 4;
    let count = (CPU_BYTES / bytes) as u32;
    let bitmap = || Arc::new(IconBitmap::new(256, 256, vec![0; bytes]));

    icons.begin_output(OutputId(1));
    for index in 1..=count {
        let id = window(index);
        icons.set_sources(id, "app", None, target);
        icons.apply_result(id, target, Some(bitmap()));
        icons.drawn(id, target, &store);
        icons.upload(&mut store, &mut UploadBudget::per_loop(), &census);
        assert!(icons.drawn(id, target, &store).is_some());
    }
    icons.finish_output();

    let incoming = window(count + 1);
    let incoming_bitmap = bitmap();
    let protocol = ProtocolIcon::new(
        None,
        vec![
            ProtocolIconBuffer {
                bitmap: incoming_bitmap.clone(),
                scale: 1,
            },
            ProtocolIconBuffer {
                bitmap: Arc::new(IconBitmap::new(128, 128, vec![0; 128 * 128 * 4])),
                scale: 1,
            },
        ],
    );
    icons.set_sources(incoming, "", Some(Arc::new(protocol)), target);
    icons.apply_result(incoming, target, Some(incoming_bitmap));
    assert!(!icons.rasters.contains_key(&(incoming, target)));
    icons.begin_output(OutputId(2));
    assert!(icons.drawn(incoming, target, &store).is_none());
    icons.finish_output();

    let mut event_loop = calloop::EventLoop::<bool>::try_new().unwrap();
    let (ping, source) = calloop::ping::make_ping().unwrap();
    event_loop
        .handle()
        .insert_source(source, |(), (), woke| *woke = true)
        .unwrap();
    icons.set_worker(IconWorker::spawn(None, ping.clone()).unwrap(), ping);
    let upload = |icons: &mut WindowIcons<_>, store: &mut _| {
        icons.upload(store, &mut UploadBudget::per_loop(), &census)
    };
    assert_eq!(upload(&mut icons, &mut store), (false, false));
    assert!(
        icons.pending.is_empty(),
        "CPU wait is dormant while all rasters are pinned"
    );

    icons.begin_output(OutputId(1));
    for index in 2..=count {
        assert!(icons.drawn(window(index), target, &store).is_some());
    }
    icons.finish_output();
    let mut woke = false;
    event_loop
        .dispatch(Duration::from_secs(1), &mut woke)
        .unwrap();
    assert!(
        woke,
        "the first output releases a pin and wakes the idle loop"
    );
    upload(&mut icons, &mut store);
    let deadline = MonotonicClock
        .now()
        .checked_add(Duration::from_secs(5))
        .unwrap();
    loop {
        icons.poll();
        if upload(&mut icons, &mut store).0 {
            break;
        }
        assert!(
            MonotonicClock.now() < deadline,
            "the retry uploads without drawing the second output first"
        );
        std::thread::yield_now();
    }
    assert!(icons.drawn(incoming, target, &store).is_some());

    let smaller = size(128);
    icons.begin_output(OutputId(2));
    assert_eq!(
        icons.drawn(incoming, smaller, &store).unwrap().0.size,
        (256, 256)
    );
    icons.finish_output();
    let deadline = MonotonicClock
        .now()
        .checked_add(Duration::from_secs(5))
        .unwrap();
    loop {
        icons.poll();
        if upload(&mut icons, &mut store).0 {
            break;
        }
        assert!(
            MonotonicClock.now() < deadline,
            "the existing GPU fallback can spare its CPU copy"
        );
        std::thread::yield_now();
    }
    assert_eq!(
        icons.drawn(incoming, smaller, &store).unwrap().0.size,
        (128, 128)
    );
}

#[test]
fn a_raster_evicted_while_waiting_for_gpu_room_stays_dormant_until_a_gpu_pin_is_released() {
    let mut icons = WindowIcons::default();
    let mut store = RecordingStore::default();
    let census = Census::default();
    let target = size(16);
    let texture = store
        .upload(1, 1, &[0, 0, 0, 255], census.track_bytes(GPU_ICONS, 4))
        .unwrap();
    let mut active = BTreeMap::new();
    for index in 1..=GPU_ENTRIES as u32 {
        let key = (window(index), target);
        icons.gpu.insert(
            key,
            GpuIcon {
                image: UiImage {
                    texture: texture.clone(),
                    size: (1, 1),
                },
                content: 1,
                bytes: 4,
                used: 1,
                used_at_size: 1,
            },
        );
        active.insert(key, IconUse::Exact);
    }
    icons.gpu_bytes = GPU_ENTRIES * 4;
    icons.output_icons.insert(OutputId(1), active);

    let id = window(GPU_ENTRIES as u32 + 1);
    icons.set_sources(id, "miss", None, target);
    icons.apply_result(id, target, Some(raster(1)));
    assert!(icons.drawn(id, target, &store).is_none());
    assert_eq!(
        icons.upload(&mut store, &mut UploadBudget::per_loop(), &census),
        (false, true)
    );

    let large = size(256);
    let bitmap = Arc::new(IconBitmap::new(256, 256, vec![0; 256 * 256 * 4]));
    for index in 1..=(CPU_BYTES / bitmap.rgba.len()) as u32 {
        let other = window(index);
        icons.set_sources(other, "app", None, large);
        icons.apply_result(other, large, Some(bitmap.clone()));
    }
    assert!(!icons.rasters.contains_key(&(id, target)));
    let (ping, _source) = calloop::ping::make_ping().unwrap();
    icons.set_worker(IconWorker::spawn(None, ping.clone()).unwrap(), ping);
    assert_eq!(
        icons.upload(&mut store, &mut UploadBudget::per_loop(), &census),
        (false, false)
    );
    assert!(icons.pending.is_empty());

    icons.release_output(OutputId(1));
    icons.upload(&mut store, &mut UploadBudget::per_loop(), &census);
    assert!(icons.pending.values().any(|(key, _)| *key == (id, target)));
}

fn size(px: u32) -> IconSize {
    IconSize::new(f64::from(px), Scale120::ONE)
}

fn raster(red: u8) -> Arc<IconBitmap> {
    Arc::new(IconBitmap::new(1, 1, vec![red, 0, 0, 255]))
}
