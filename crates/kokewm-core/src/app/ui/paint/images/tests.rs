// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m6-plan 4.9, 4.10, 4.11) of the declared images' GPU copies, with the text cache's
//! fake generation: one upload a generation, drawn only from a copy of the generation, made
//! again from the CPU pixels after a loss, within the loop's budget, and counted.

use koke_policy::contract::DeclareImage;
use koke_resource::census::Census;

use super::{ImageCopy, ImageUp, UI_IMAGE_TEXTURES, drawn, upload};
use crate::app::policy::images::{ImageBudget, ImageKey, ImageStore};
use crate::app::ui::text_cache::testing::{FakeGeneration, FakeTexture};
use crate::app::ui::text_cache::{UiTextureStore, UploadBudget};

fn declared(seed: u8) -> DeclareImage {
    let rgba = vec![seed; 4 * 4 * 4];
    DeclareImage {
        key: ImageKey::of(4, 4, 120, &rgba).as_bytes().to_vec(),
        width: 4,
        height: 4,
        scale120: 120,
        rgba,
    }
}

fn store_of(images: &[DeclareImage]) -> (ImageStore<ImageCopy<FakeTexture>>, Census) {
    let census = Census::default();
    let mut store = ImageStore::new(&census, ImageBudget::PLAN);
    for image in images {
        store.declare(image.clone()).expect("declared");
    }
    (store, census)
}

#[test]
fn an_image_goes_up_once_and_is_drawn_in_its_generation() {
    let image = declared(7);
    let (mut images, census) = store_of(std::slice::from_ref(&image));
    let mut generation = FakeGeneration::default();
    assert!(
        drawn(&mut images, &image.key, &generation).is_none(),
        "not up yet"
    );
    let up = upload(
        &mut images,
        &image.key,
        &mut generation,
        &mut UploadBudget::per_loop(),
        &census,
    );
    assert_eq!(up, ImageUp::Up);
    let texture = drawn(&mut images, &image.key, &generation).expect("drawn");
    assert_eq!(texture.size, (4, 4));
    assert_eq!(
        upload(
            &mut images,
            &image.key,
            &mut generation,
            &mut UploadBudget::per_loop(),
            &census
        ),
        ImageUp::Up
    );
    assert_eq!(generation.take_uploads(), [64], "uploaded once");
    let snapshot = census.snapshot();
    assert_eq!(snapshot.count(UI_IMAGE_TEXTURES), 1);
    assert_eq!(snapshot.bytes(UI_IMAGE_TEXTURES), 64);
}

/// 4.9: after a loss, the copy of the earlier generation is never drawn; the next upload
/// makes it again from the CPU pixels and lets the earlier one go.
#[test]
fn an_image_of_an_earlier_generation_goes_up_again_from_its_cpu_pixels() {
    let image = declared(7);
    let (mut images, census) = store_of(std::slice::from_ref(&image));
    let mut earlier = FakeGeneration::default();
    upload(
        &mut images,
        &image.key,
        &mut earlier,
        &mut UploadBudget::per_loop(),
        &census,
    );
    let mut next = FakeGeneration::default();
    assert!(drawn(&mut images, &image.key, &next).is_none());
    let up = upload(
        &mut images,
        &image.key,
        &mut next,
        &mut UploadBudget::per_loop(),
        &census,
    );
    assert_eq!(up, ImageUp::Up);
    let texture = drawn(&mut images, &image.key, &next).expect("up again");
    assert!(next.holds(&texture.texture));
    assert_eq!(earlier.live_textures(), 0, "the earlier copy is let go");
    assert_eq!(census.snapshot().count(UI_IMAGE_TEXTURES), 1);
}

/// 4.11: an upload past the loop's budget waits (the loop's first always passes); a failed
/// one waits too; an image the store no longer holds is gone.
#[test]
fn an_image_waits_past_the_budget_or_a_failure_and_is_gone_once_evicted() {
    let (one, two) = (declared(1), declared(2));
    let (mut images, census) = store_of(&[one.clone(), two.clone()]);
    let mut generation = FakeGeneration::default();
    let mut budget = UploadBudget::new(100);
    assert_eq!(
        upload(&mut images, &one.key, &mut generation, &mut budget, &census),
        ImageUp::Up,
        "the loop's first"
    );
    assert_eq!(
        upload(&mut images, &two.key, &mut generation, &mut budget, &census),
        ImageUp::Waits,
        "past the budget"
    );
    assert!(drawn(&mut images, &two.key, &generation).is_none());
    generation.fail.set(true);
    assert_eq!(
        upload(
            &mut images,
            &two.key,
            &mut generation,
            &mut UploadBudget::per_loop(),
            &census
        ),
        ImageUp::Failed,
        "a failed upload"
    );
    assert_eq!(
        upload(
            &mut images,
            &declared(9).key,
            &mut generation,
            &mut UploadBudget::per_loop(),
            &census
        ),
        ImageUp::Gone
    );
}
