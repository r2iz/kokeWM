// SPDX-License-Identifier: GPL-3.0-or-later
//! Staging memory that its caller fills row by row, and its reuse (m3-plan Z4): the rows
//! reach the image, staging memory is reused once its upload completed and never while it
//! runs, and a device that replaces a lost one never reuses the lost device's memory.

use koke_gpu::testing::GpuTestEnv;
use koke_gpu::{
    ContractError, Filter, GpuDevice, Image, ImageFormat, Input, Load, PxRect, QuiesceOutcome,
    StagingRow, SubmitError, Target, census_keys,
};
use koke_resource::census::Census;

use super::support::{Heavy, Pipelines, full, image_desc, quad, wait};
use super::{contract, generation_options, usage};

fn rect(x: i32, y: i32, width: u32, height: u32) -> PxRect {
    PxRect {
        x,
        y,
        width,
        height,
    }
}

/// The byte `generation` writes at byte `i` of the image's row `y`.
fn byte(generation: u8, y: u32, i: u32) -> u8 {
    (i * 7 + y * 13) as u8 ^ generation.wrapping_mul(0x5b)
}

/// Fills each row of `rects` of an upload into `image` with the bytes of `generation`,
/// straight into its staging memory, and records the upload into a submission.
fn upload(device: &GpuDevice, image: &Image, rects: &[PxRect], generation: u8) {
    let mut staging = device
        .upload_staging(image, rects)
        .expect("staging memory")
        .expect("a rectangle");
    for StagingRow { x, y, bytes } in staging.rows() {
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = byte(generation, y, x * 4 + i as u32);
        }
    }
    let staged = staging.staged().expect("every row was filled");
    let mut s = device.begin_submission().expect("a slot");
    s.record_upload(staged).expect("recorded");
    wait(&s.submit().expect("submit"));
}

/// (count, bytes) of a census key.
fn counted(env: &GpuTestEnv, key: koke_resource::census::CensusKey) -> (u64, u64) {
    let snapshot = env.census().snapshot();
    (snapshot.count(key), snapshot.bytes(key))
}

/// What a caller writes into the rows of staging memory is what lands in the image: a
/// whole image, then rectangles of several shapes (a column one pixel wide, the last row,
/// the bottom right corner, an inside block), the other pixels kept.
#[test]
fn rows_filled_in_staging_memory_reach_the_image() {
    let env = GpuTestEnv::new("rows_filled_in_staging_memory_reach_the_image");
    let device = env.device();
    let size = (40, 12);
    let image = device
        .create_image(&image_desc(
            size,
            ImageFormat::Bgra8Unorm,
            usage(true, false, true, true),
        ))
        .expect("an image");
    upload(device, &image, &[full(size)], 1);
    let rects = [
        rect(3, 0, 1, 12),
        rect(5, 11, 30, 1),
        rect(36, 9, 4, 3),
        rect(10, 2, 9, 5),
    ];
    upload(device, &image, &rects, 2);

    let mut s = device.begin_submission().expect("a slot");
    let readback = s
        .copy_to_host(Input::Image(&image), full(size))
        .expect("a copy");
    wait(&s.submit().expect("submit"));
    let inside = |x: u32, y: u32| {
        rects.iter().any(|r| {
            (r.x as u32..r.x as u32 + r.width).contains(&x)
                && (r.y as u32..r.y as u32 + r.height).contains(&y)
        })
    };
    let expected: Vec<u8> = (0..size.1)
        .flat_map(|y| (0..size.0 * 4).map(move |i| (y, i)))
        .map(|(y, i)| byte(if inside(i / 4, y) { 2 } else { 1 }, y, i))
        .collect();
    assert!(
        readback.bytes().expect("complete") == expected.as_slice(),
        "the image holds what the rows were filled with"
    );
    drop((readback, image));
    env.finish();
}

/// An `R8Unorm` image holds one byte a pixel, at any width, and draws sample each as white
/// premultiplied by it.
#[test]
fn a_coverage_is_sampled_as_white_premultiplied_by_it() {
    let env = GpuTestEnv::new("a_coverage_is_sampled_as_white_premultiplied_by_it");
    let device = env.device();
    let size = (13, 5);
    let coverage = device
        .create_image(&image_desc(
            size,
            ImageFormat::R8Unorm,
            usage(true, false, true, true),
        ))
        .expect("a coverage");
    let target = device
        .create_image(&image_desc(
            size,
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, true),
        ))
        .expect("a target");
    let pipelines = Pipelines::new(device, ImageFormat::Rgba8Unorm);
    let bytes: Vec<u8> = (0..size.0 * size.1).map(|i| (i * 37) as u8).collect();
    let mut s = device.begin_submission().expect("a slot");
    s.upload(&coverage, &[full(size)], &bytes, size.0)
        .expect("an upload");
    {
        let mut pass = s
            .render(
                Target::Image(&target),
                Load::Clear([0.0; 4]),
                full(size),
                &[Input::Image(&coverage)],
            )
            .expect("a pass");
        pass.draw(
            &pipelines.texture,
            &quad(full(size), size, [0.0, 0.0, 1.0, 1.0], [1.0; 4]),
            Some((0, Filter::Nearest)),
        )
        .expect("the draw");
    }
    let held = s
        .copy_to_host(Input::Image(&coverage), full(size))
        .expect("a copy");
    let drawn = s
        .copy_to_host(Input::Image(&target), full(size))
        .expect("a copy");
    wait(&s.submit().expect("submit"));
    assert_eq!(held.stride(), size.0);
    assert_eq!(held.bytes().expect("complete"), bytes);
    let expected: Vec<u8> = bytes.iter().flat_map(|&b| [b; 4]).collect();
    assert_eq!(drawn.bytes().expect("complete"), expected);
    drop((held, drawn, coverage, target, pipelines));
    env.finish();
}

/// Staging memory whose rows were not all handed out for filling would upload what it held
/// before (another upload's pixels, once memory is reused): it is refused.
#[test]
fn staging_memory_left_unfilled_is_refused() {
    let env = GpuTestEnv::new("staging_memory_left_unfilled_is_refused");
    let device = env.device();
    let image = device
        .create_image(&image_desc(
            (8, 4),
            ImageFormat::Rgba8Unorm,
            usage(true, false, true, false),
        ))
        .expect("an image");
    let untouched = device
        .upload_staging(&image, &[full((8, 4))])
        .expect("staging memory")
        .expect("a rectangle");
    let mut partly = device
        .upload_staging(&image, &[full((8, 4))])
        .expect("staging memory")
        .expect("a rectangle");
    assert_eq!(partly.len(), 8 * 4 * 4);
    for row in partly.rows().take(3) {
        row.bytes.fill(1);
    }
    assert!(matches!(
        contract(untouched.staged()),
        ContractError::UnfilledStaging
    ));
    assert!(matches!(
        contract(partly.staged()),
        ContractError::UnfilledStaging
    ));
    assert!(
        device
            .upload_staging(&image, &[rect(0, 0, 0, 4)])
            .expect("nothing to stage")
            .is_none(),
        "an empty rectangle stages nothing"
    );
    drop(image);
    env.finish();
}

/// The staging memory of a completed upload stays with the device, idle, and the next
/// upload of a similar size takes it: ten commits of the same damage use one staging
/// buffer, and an upload of more than half its size takes it too. A small upload does not
/// take a buffer more than twice its size.
#[test]
fn staging_memory_is_reused_across_uploads() {
    let mut env = GpuTestEnv::new("staging_memory_is_reused_across_uploads");
    let device = env.device().clone();
    let size = (64, 64);
    let image = device
        .create_image(&image_desc(
            size,
            ImageFormat::Rgba8Unorm,
            usage(true, false, true, false),
        ))
        .expect("an image");
    let whole = full(size);
    upload(&device, &image, &[whole], 1);
    env.settle();
    let (_, idle_bytes) = counted(&env, census_keys::BUFFER_STAGING_IDLE);
    assert_eq!(counted(&env, census_keys::BUFFER_STAGING), (0, 0));
    assert_eq!(counted(&env, census_keys::BUFFER_STAGING_IDLE).0, 1);
    assert!(idle_bytes >= 64 * 64 * 4, "{idle_bytes}");

    for generation in 2..12 {
        let staging = device
            .upload_staging(&image, &[whole])
            .expect("staging memory")
            .expect("a rectangle");
        assert_eq!(
            counted(&env, census_keys::BUFFER_STAGING),
            (1, idle_bytes),
            "commit {generation} takes the idle buffer"
        );
        assert_eq!(counted(&env, census_keys::BUFFER_STAGING_IDLE), (0, 0));
        drop(staging);
        upload(&device, &image, &[whole], generation);
        env.settle();
        assert_eq!(
            counted(&env, census_keys::BUFFER_STAGING_IDLE),
            (1, idle_bytes),
            "commit {generation} leaves the one buffer idle"
        );
    }

    let more_than_half = device
        .upload_staging(&image, &[rect(0, 0, 64, 40)])
        .expect("staging memory")
        .expect("a rectangle");
    assert_eq!(counted(&env, census_keys::BUFFER_STAGING), (1, idle_bytes));
    drop(more_than_half);
    let small = device
        .upload_staging(&image, &[rect(0, 0, 8, 8)])
        .expect("staging memory")
        .expect("a rectangle");
    let staging = counted(&env, census_keys::BUFFER_STAGING);
    assert_eq!(staging.0, 1, "a new buffer for the small upload");
    assert!(staging.1 < idle_bytes, "{staging:?}");
    assert_eq!(
        counted(&env, census_keys::BUFFER_STAGING_IDLE),
        (1, idle_bytes)
    );
    drop((small, image, device));
    env.finish();
}

/// Staging memory whose upload is still running on the GPU is not reused: an upload queued
/// behind about 20 ms of work leaves its buffer busy, and the next upload gets another one.
#[test]
fn staging_memory_in_flight_is_not_reused() {
    let mut env = GpuTestEnv::new("staging_memory_in_flight_is_not_reused");
    let pipelines = Pipelines::new(env.device(), ImageFormat::Bgra8Unorm);
    let heavy = Heavy::new(env.device());
    env.settle();
    let device = env.device().clone();
    let image = device
        .create_image(&image_desc(
            (64, 64),
            ImageFormat::Rgba8Unorm,
            usage(true, false, true, false),
        ))
        .expect("an image");
    let busy = heavy.submit(&device, &pipelines);
    let mut staging = device
        .upload_staging(&image, &[full((64, 64))])
        .expect("staging memory")
        .expect("a rectangle");
    for row in staging.rows() {
        row.bytes.fill(3);
    }
    let mut s = device.begin_submission().expect("a slot");
    s.record_upload(staging.staged().expect("filled"))
        .expect("recorded");
    let fence = s.submit().expect("submit");
    device.maintain().expect("maintain");
    let next = device
        .upload_staging(&image, &[full((64, 64))])
        .expect("staging memory")
        .expect("a rectangle");
    assert!(!busy.is_signaled(), "the heavy pass finished too early");
    assert_eq!(
        counted(&env, census_keys::BUFFER_STAGING_IDLE).0,
        1,
        "the running upload's buffer waits, idle"
    );
    assert_eq!(
        counted(&env, census_keys::BUFFER_STAGING).0,
        1,
        "the next upload has a buffer of its own"
    );
    wait(&fence);
    drop((next, image, heavy, pipelines, device));
    env.finish();
}

/// The bytes of row `y` of `generation` across an image `width` pixels wide.
fn row(generation: u8, y: u32, width: u32) -> impl Iterator<Item = u8> {
    (0..width * 4).map(move |i| byte(generation, y, i))
}

/// Small uploads and readbacks are ranges of memory the device already has: many of one
/// submission each keep their own bytes, and once the first round made that memory, the
/// next ones allocate none.
#[test]
fn small_uploads_and_readbacks_share_memory_and_keep_their_bytes() {
    let mut env = GpuTestEnv::new("small_uploads_and_readbacks_share_memory_and_keep_their_bytes");
    let device = env.device().clone();
    let sizes: Vec<(u32, u32)> = (1..=24).map(|i| (i, 25 - i)).collect();
    let images: Vec<Image> = sizes
        .iter()
        .map(|&size| {
            device
                .create_image(&image_desc(
                    size,
                    ImageFormat::Rgba8Unorm,
                    usage(true, false, true, true),
                ))
                .expect("an image")
        })
        .collect();
    let mut allocated = None;
    for round in 0..3u8 {
        let mut s = device.begin_submission().expect("a slot");
        for (i, (image, &size)) in images.iter().zip(&sizes).enumerate() {
            let mut staging = device
                .upload_staging(image, &[full(size)])
                .expect("staging memory")
                .expect("a rectangle");
            for StagingRow { y, bytes, .. } in staging.rows() {
                for (b, value) in bytes.iter_mut().zip(row(round * 24 + i as u8, y, size.0)) {
                    *b = value;
                }
            }
            s.record_upload(staging.staged().expect("filled"))
                .expect("recorded");
        }
        let readbacks: Vec<_> = images
            .iter()
            .zip(&sizes)
            .map(|(image, &size)| {
                s.copy_to_host(Input::Image(image), full(size))
                    .expect("a copy")
            })
            .collect();
        wait(&s.submit().expect("submit"));
        for (i, (readback, &(w, h))) in readbacks.iter().zip(&sizes).enumerate() {
            let expected: Vec<u8> = (0..h)
                .flat_map(|y| row(round * 24 + i as u8, y, w))
                .collect();
            assert!(
                readback.bytes().expect("complete") == expected.as_slice(),
                "round {round}: image {i} of {w}x{h}"
            );
        }
        drop(readbacks);
        env.settle();
        assert_eq!(counted(&env, census_keys::BUFFER_READBACK), (0, 0));
        let now = device.memory_report().allocator_allocated;
        assert_eq!(*allocated.get_or_insert(now), now, "round {round}");
    }
    drop((images, device));
    env.finish();
}

/// More uploads than the shared memory holds are staged all the same, each with its bytes.
#[test]
fn uploads_past_the_shared_memory_get_memory_of_their_own() {
    let mut env = GpuTestEnv::new("uploads_past_the_shared_memory_get_memory_of_their_own");
    let device = env.device().clone();
    let size = (1024, 1000);
    let images: Vec<Image> = (0..6)
        .map(|_| {
            device
                .create_image(&image_desc(
                    size,
                    ImageFormat::Rgba8Unorm,
                    usage(true, false, true, true),
                ))
                .expect("an image")
        })
        .collect();
    let staged: Vec<_> = images
        .iter()
        .enumerate()
        .map(|(i, image)| {
            let mut staging = device
                .upload_staging(image, &[full(size)])
                .expect("staging memory")
                .expect("a rectangle");
            for StagingRow { bytes, .. } in staging.rows() {
                bytes.fill(i as u8 + 1);
            }
            staging.staged().expect("filled")
        })
        .collect();
    assert_eq!(counted(&env, census_keys::BUFFER_STAGING).0, 6);
    let mut s = device.begin_submission().expect("a slot");
    for staged in staged {
        s.record_upload(staged).expect("recorded");
    }
    wait(&s.submit().expect("submit"));
    for (i, image) in images.iter().enumerate() {
        let mut s = device.begin_submission().expect("a slot");
        let readback = s
            .copy_to_host(Input::Image(image), full(size))
            .expect("a copy");
        wait(&s.submit().expect("submit"));
        let bytes = readback.bytes().expect("complete");
        assert_eq!(bytes.len(), 1024 * 1000 * 4);
        assert!(bytes.iter().all(|&b| b == i as u8 + 1), "image {i}");
    }
    env.settle();
    assert!(counted(&env, census_keys::BUFFER_STAGING_IDLE).0 <= 4);
    drop((images, device));
    env.finish();
}

/// A readback too large for the shared memory leaves its buffer idle, counted as such, and
/// the next one of its size takes it; its bytes are the new copy's.
#[test]
fn a_large_readback_is_reused_by_the_next() {
    let mut env = GpuTestEnv::new("a_large_readback_is_reused_by_the_next");
    let device = env.device().clone();
    let size = (1024, 1024);
    let image = device
        .create_image(&image_desc(
            size,
            ImageFormat::Bgra8Unorm,
            usage(true, true, false, true),
        ))
        .expect("an image");
    let mut idle = None;
    for round in 0..4u8 {
        let level = f32::from(round * 51) / 255.0;
        let mut s = device.begin_submission().expect("a slot");
        s.render(
            Target::Image(&image),
            Load::Clear([level; 4]),
            full(size),
            &[],
        )
        .map(drop)
        .expect("a pass");
        let readback = s
            .copy_to_host(Input::Image(&image), full(size))
            .expect("a copy");
        assert_eq!(counted(&env, census_keys::BUFFER_READBACK).0, 1);
        assert_eq!(
            counted(&env, census_keys::BUFFER_STAGING_IDLE),
            (0, 0),
            "round {round} takes the idle buffer"
        );
        wait(&s.submit().expect("submit"));
        assert!(
            readback
                .bytes()
                .expect("complete")
                .iter()
                .all(|&b| b == round * 51),
            "round {round}"
        );
        drop(readback);
        env.settle();
        assert_eq!(counted(&env, census_keys::BUFFER_READBACK), (0, 0));
        let now = counted(&env, census_keys::BUFFER_STAGING_IDLE);
        assert_eq!(now.0, 1, "round {round}");
        assert_eq!(*idle.get_or_insert(now), now, "round {round}");
    }
    drop((image, device));
    env.finish();
}

/// The rebuild case: a device that replaces a lost one never takes the lost device's idle
/// staging memory, which goes with the lost device's garbage.
#[test]
fn a_successor_never_reuses_the_lost_devices_staging_memory() {
    let env = GpuTestEnv::new("a_successor_never_reuses_the_lost_devices_staging_memory");
    let census = Census::default();
    let open = |epoch, from| {
        GpuDevice::open_with_diagnostics(
            generation_options(&env, &census, epoch, from),
            env.device().diagnostics(),
        )
        .expect("a generation's device")
    };
    let counted = |key| {
        let snapshot = census.snapshot();
        (snapshot.count(key), snapshot.bytes(key))
    };
    let lost = open(koke_gpu::DeviceEpoch::FIRST, Default::default());
    let size = (64, 64);
    let desc = image_desc(
        size,
        ImageFormat::Rgba8Unorm,
        usage(true, false, true, false),
    );
    let image = lost.create_image(&desc).expect("an image");
    upload(&lost, &image, &[full(size)], 1);
    lost.maintain().expect("maintain");
    drop(image);
    let idle = counted(census_keys::BUFFER_STAGING_IDLE);
    assert_eq!(idle.0, 1, "the lost device's idle buffer");
    koke_gpu::testing::inject_loss_at_submission(&lost, 1);
    let refused = lost.begin_submission().expect("a slot").submit();
    assert!(
        matches!(refused, Err(SubmitError::DeviceLost)),
        "{refused:?}"
    );

    let successor = open(lost.epoch().next(), lost.last_submitted());
    let image = successor.create_image(&desc).expect("an image");
    let staging = successor
        .upload_staging(&image, &[full(size)])
        .expect("staging memory")
        .expect("a rectangle");
    assert_eq!(counted(census_keys::BUFFER_STAGING).0, 1, "a new buffer");
    assert_eq!(
        counted(census_keys::BUFFER_STAGING_IDLE),
        idle,
        "the lost device's buffer stays the lost device's"
    );
    let outcome = lost.discard_deferred(koke_gpu::testing::FENCE_WAIT);
    assert!(matches!(outcome, Ok(QuiesceOutcome::Idle)), "{outcome:?}");
    assert_eq!(
        counted(census_keys::BUFFER_STAGING_IDLE),
        (0, 0),
        "discarded with the lost device's garbage"
    );
    assert!(lost.destroy().is_ok(), "nothing holds the lost device");
    drop((staging, image));
    assert!(
        successor.destroy().is_ok(),
        "the test holds the only handle"
    );
    env.finish();
}
