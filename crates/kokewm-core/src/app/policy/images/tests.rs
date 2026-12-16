// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 tests of the image store (m6-plan 4.10's tests): the key's check, the budgets and the
//! pins' LRU, the eviction's notice, the ledger, and the CPU copy a device rebuild uploads
//! again.

use std::cell::Cell;
use std::rc::Rc;

use koke_policy::contract::{DeclarationKind, DeclarationRefusal, DeclareImage, Event};
use koke_policy::ui::{InvalidImage, KnownImages};
use koke_resource::census::Census;

use super::{ImageBudget, ImageKey, ImageRefused, ImageStore, UnknownImage};
use crate::app::census_keys::{POLICY_IMAGES, POLICY_IMAGES_PINNED};

/// 2x2 pixels at scale120 180 and their key, as `testdata/tier3/declare-image.json` has them
/// (the C# SDK makes the same bytes).
const FIXTURE_RGBA: [u8; 16] = [
    0xff, 0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0, 0xff,
];
const FIXTURE_KEY: [u8; 32] = [
    0x71, 0xb7, 0x2e, 0x50, 0xb2, 0xcb, 0x1f, 0xb2, 0x9a, 0x86, 0x63, 0x16, 0xed, 0x70, 0x6d, 0xd3,
    0x6b, 0xec, 0xd1, 0xc4, 0x70, 0xeb, 0x32, 0xa5, 0x9b, 0x43, 0xea, 0xe1, 0xaa, 0x81, 0x17, 0xff,
];

/// Each image of the tests is 2x2 (16 bytes); the budget holds 4 of them, 2 unpinned.
const SMALL: ImageBudget = ImageBudget {
    bytes: 64,
    unpinned_bytes: 32,
    images: 4,
};

/// A 2x2 image at scale 1 whose pixels are all `seed`, with its right key.
fn image(seed: u8) -> DeclareImage {
    let rgba = vec![seed; 16];
    DeclareImage {
        key: ImageKey::of(2, 2, 120, &rgba).as_bytes().to_vec(),
        width: 2,
        height: 2,
        scale120: 120,
        rgba,
    }
}

fn key(seed: u8) -> Vec<u8> {
    image(seed).key
}

fn store(budget: ImageBudget) -> (ImageStore<u32>, Census) {
    let census = Census::default();
    (ImageStore::new(&census, budget), census)
}

fn evicted(event: Option<Event>) -> Vec<Vec<u8>> {
    match event {
        Some(Event::ImagesEvicted { keys }) => keys,
        None => Vec::new(),
        Some(other) => panic!("not an eviction's notice: {other:?}"),
    }
}

#[test]
fn the_key_is_the_wire_fixtures() {
    let key = ImageKey::of(2, 2, 180, &FIXTURE_RGBA);
    assert_eq!(key.as_bytes(), &FIXTURE_KEY[..]);
    assert_eq!(ImageKey::from_wire(&FIXTURE_KEY), Some(key));
    assert_eq!(ImageKey::from_wire(&FIXTURE_KEY[..31]), None);
}

#[test]
fn the_same_pixels_of_another_size_or_scale_are_another_key() {
    let rgba = [7; 16];
    let square = ImageKey::of(2, 2, 120, &rgba);
    assert_ne!(square, ImageKey::of(4, 1, 120, &rgba));
    assert_ne!(square, ImageKey::of(1, 4, 120, &rgba));
    assert_ne!(square, ImageKey::of(2, 2, 180, &rgba));
    assert_eq!(square, ImageKey::of(2, 2, 120, &rgba));
}

#[test]
fn an_image_is_held_once_its_key_checks() {
    let (mut images, census) = store(ImageBudget::PLAN);
    let fixture = DeclareImage {
        key: FIXTURE_KEY.to_vec(),
        width: 2,
        height: 2,
        scale120: 180,
        rgba: FIXTURE_RGBA.to_vec(),
    };
    assert!(!images.knows(&FIXTURE_KEY));
    assert_eq!(images.declare(fixture), Ok(()));
    assert!(images.knows(&FIXTURE_KEY));
    let view = images.image(&FIXTURE_KEY).expect("held");
    assert_eq!((view.width, view.height, view.scale120), (2, 2, 180));
    assert_eq!(view.rgba, &FIXTURE_RGBA[..]);
    let ledger = census.snapshot();
    assert_eq!(ledger.count(POLICY_IMAGES), 1);
    assert_eq!(ledger.bytes(POLICY_IMAGES), 16);
    assert_eq!(ledger.count(POLICY_IMAGES_PINNED), 0);
}

#[test]
fn a_key_that_is_not_its_images_hash_is_refused() {
    let (mut images, census) = store(ImageBudget::PLAN);
    let mut wrong = image(1);
    wrong.rgba[0] = 2;
    let refused = images.declare(wrong).expect_err("refused");
    assert_eq!(refused, ImageRefused::KeyMismatch);
    let told = refused.told();
    assert_eq!(told.kind, DeclarationKind::Image);
    assert_eq!(told.reason, Some(DeclarationRefusal::Invalid));
    assert_eq!(told.index, 0);
    assert!(!images.knows(&key(1)));
    assert_eq!(census.snapshot().count(POLICY_IMAGES), 0);
}

#[test]
fn an_image_of_the_wrong_shape_is_refused_before_its_hash() {
    let (mut images, _census) = store(ImageBudget::PLAN);
    let mut short = image(1);
    short.rgba.pop();
    assert_eq!(
        images.declare(short),
        Err(ImageRefused::Invalid(InvalidImage::Pixels {
            have: 15,
            want: 16
        }))
    );
    let mut big = image(1);
    big.width = 257;
    assert_eq!(
        images.declare(big),
        Err(ImageRefused::Invalid(InvalidImage::Size(257, 2)))
    );
}

#[test]
fn past_the_unpinned_budget_the_least_recently_used_go_at_the_trim() {
    let (mut images, census) = store(SMALL);
    for seed in 1..=3 {
        images.declare(image(seed)).expect("held");
    }
    // Until the loop's trim, all three are held (a declaration later in the loop may name
    // any of them).
    assert!((1..=3).all(|seed| images.knows(&key(seed))));
    assert_eq!(evicted(images.trim()), [key(1)]);
    assert!(!images.knows(&key(1)));
    assert!(images.knows(&key(2)) && images.knows(&key(3)));
    assert_eq!(census.snapshot().count(POLICY_IMAGES), 2);
    assert_eq!(census.snapshot().bytes(POLICY_IMAGES), 32);
    // Told once.
    assert_eq!(images.trim(), None);
}

#[test]
fn declaring_a_held_image_again_makes_it_the_most_recent() {
    let (mut images, _census) = store(SMALL);
    for seed in 1..=2 {
        images.declare(image(seed)).expect("held");
    }
    images.declare(image(1)).expect("held again");
    images.declare(image(3)).expect("held");
    assert_eq!(evicted(images.trim()), [key(2)]);
}

#[test]
fn pinned_images_are_never_evicted() {
    let (mut images, census) = store(SMALL);
    for seed in 1..=4 {
        images.declare(image(seed)).expect("held");
    }
    let pins = images.pin([&key(1)[..], &key(2)[..]]).expect("pinned");
    let ledger = census.snapshot();
    assert_eq!(ledger.count(POLICY_IMAGES_PINNED), 2);
    assert_eq!(ledger.bytes(POLICY_IMAGES_PINNED), 32);
    // 3 and 4 are unpinned and within the unpinned budget.
    assert_eq!(images.trim(), None);
    // The count is full: the oldest unpinned one makes room, not the pinned 1.
    images.declare(image(5)).expect("held after 3 goes");
    drop(pins);
    // Unpinned at the trim, as the most recently used: past the unpinned budget the older
    // unpinned ones go first.
    assert_eq!(evicted(images.trim()), [key(3), key(4), key(5)]);
    assert!(images.knows(&key(1)) && images.knows(&key(2)));
    assert_eq!(census.snapshot().count(POLICY_IMAGES_PINNED), 0);
}

#[test]
fn an_image_unpinned_before_a_new_one_is_declared_is_older_than_it() {
    let (mut images, _census) = store(SMALL);
    images.declare(image(1)).expect("held");
    drop(images.pin([&key(1)[..]]).expect("pinned"));
    // The declaration counts 1 as unpinned first, then holds 2 as the most recent.
    images.declare(image(2)).expect("held");
    images.declare(image(3)).expect("held");
    assert_eq!(evicted(images.trim()), [key(1)]);
}

#[test]
fn images_unpinned_at_one_trim_keep_their_order_of_use() {
    let budget = ImageBudget {
        bytes: 16 * 16,
        unpinned_bytes: 16 * 8,
        images: 16,
    };
    let (mut images, _census) = store(budget);
    for seed in 1..=8 {
        images.declare(image(seed)).expect("held");
    }
    let pins: Vec<_> = (1..=8)
        .map(|seed| images.pin([&key(seed)[..]]).expect("pinned"))
        .collect();
    drop(pins);
    assert_eq!(images.trim(), None);
    for seed in 9..=16 {
        images.declare(image(seed)).expect("held");
    }
    // Released together, the eight go oldest-pinned first, not in the store's hash order.
    assert_eq!(evicted(images.trim()), (1..=8).map(key).collect::<Vec<_>>());
}

#[test]
fn a_pin_counts_its_holders() {
    let (mut images, census) = store(SMALL);
    images.declare(image(1)).expect("held");
    let current = images.pin([&key(1)[..]]).expect("pinned");
    let pending = images.pin([&key(1)[..], &key(1)[..]]).expect("pinned");
    let fading = current.clone();
    assert_eq!(census.snapshot().count(POLICY_IMAGES_PINNED), 1);
    drop(current);
    drop(pending);
    images.trim();
    assert_eq!(census.snapshot().count(POLICY_IMAGES_PINNED), 1);
    drop(fading);
    images.trim();
    assert_eq!(census.snapshot().count(POLICY_IMAGES_PINNED), 0);
    assert!(images.knows(&key(1)));
}

#[test]
fn a_pin_of_an_unknown_image_pins_none() {
    let (mut images, census) = store(SMALL);
    images.declare(image(1)).expect("held");
    assert_eq!(
        images.pin([&key(1)[..], &key(9)[..]]).map(|_| ()),
        Err(UnknownImage(key(9)))
    );
    assert_eq!(
        images.pin([&[1, 2, 3][..]]).map(|_| ()),
        Err(UnknownImage(vec![1, 2, 3]))
    );
    assert_eq!(census.snapshot().count(POLICY_IMAGES_PINNED), 0);
    for seed in 2..=3 {
        images.declare(image(seed)).expect("held");
    }
    assert_eq!(evicted(images.trim()), [key(1)]);
}

#[test]
fn a_new_image_makes_room_by_evicting_unpinned_ones_at_once() {
    let budget = ImageBudget {
        bytes: 32,
        unpinned_bytes: 32,
        images: 4,
    };
    let (mut images, _census) = store(budget);
    images.declare(image(1)).expect("held");
    images.declare(image(2)).expect("held");
    let _pins = images.pin([&key(2)[..]]).expect("pinned");
    images.declare(image(3)).expect("held after 1 goes");
    assert!(!images.knows(&key(1)));
    // Told at the loop's trim, with the others of the loop.
    assert_eq!(evicted(images.trim()), [key(1)]);
}

#[test]
fn a_new_image_the_pinned_ones_leave_no_room_for_is_refused() {
    let budget = ImageBudget {
        bytes: 32,
        unpinned_bytes: 32,
        images: 4,
    };
    let (mut images, census) = store(budget);
    images.declare(image(1)).expect("held");
    images.declare(image(2)).expect("held");
    let _pins = images.pin([&key(1)[..], &key(2)[..]]).expect("pinned");
    let refused = images.declare(image(3)).expect_err("refused");
    assert_eq!(refused, ImageRefused::Budget);
    assert_eq!(refused.told().reason, Some(DeclarationRefusal::Budget));
    assert_eq!(refused.told().kind, DeclarationKind::Image);
    assert!(images.knows(&key(1)) && images.knows(&key(2)));
    assert_eq!(images.trim(), None);
    assert_eq!(census.snapshot().count(POLICY_IMAGES), 2);
}

#[test]
fn the_count_of_images_is_bounded_as_their_bytes_are() {
    let budget = ImageBudget {
        bytes: 1 << 20,
        unpinned_bytes: 1 << 20,
        images: 2,
    };
    let (mut images, _census) = store(budget);
    images.declare(image(1)).expect("held");
    images.declare(image(2)).expect("held");
    images.declare(image(3)).expect("held after 1 goes");
    assert!(!images.knows(&key(1)));
    let _pins = images.pin([&key(2)[..], &key(3)[..]]).expect("pinned");
    assert_eq!(images.declare(image(4)), Err(ImageRefused::Budget));
}

#[test]
fn an_image_declared_again_before_the_trim_is_not_told_evicted() {
    let budget = ImageBudget {
        bytes: 16,
        unpinned_bytes: 16,
        images: 4,
    };
    let (mut images, _census) = store(budget);
    images.declare(image(1)).expect("held");
    images.declare(image(2)).expect("held after 1 goes");
    images.declare(image(1)).expect("held after 2 goes");
    assert_eq!(evicted(images.trim()), [key(2)]);
}

/// A texture of the fake GPU: the device generation it was uploaded on.
#[derive(Debug)]
struct Texture {
    generation: u32,
    alive: Rc<Cell<u32>>,
}

impl Drop for Texture {
    fn drop(&mut self) {
        self.alive.set(self.alive.get() - 1);
    }
}

#[test]
fn the_cpu_copy_uploads_again_after_a_device_rebuild() {
    let census = Census::default();
    let mut images: ImageStore<Texture> = ImageStore::new(&census, SMALL);
    images.declare(image(1)).expect("held");
    let alive = Rc::new(Cell::new(0));
    let uploads = Cell::new(0);
    let mut generation = 1;
    let upload_on = |generation: u32| {
        let alive = Rc::clone(&alive);
        let uploads = &uploads;
        move |view: super::ImageView<'_>| {
            assert_eq!(view.rgba, &[1; 16][..]);
            uploads.set(uploads.get() + 1);
            alive.set(alive.get() + 1);
            Ok::<_, ()>(Texture { generation, alive })
        }
    };
    for _ in 0..2 {
        let texture = images
            .texture(
                &key(1),
                |t| t.generation == generation,
                upload_on(generation),
            )
            .expect("uploaded")
            .expect("held");
        assert_eq!(texture.generation, 1);
    }
    assert_eq!(uploads.get(), 1);
    // The device is rebuilt: the old handle no longer resolves; the store's CPU copy is
    // uploaded on the new device.
    generation = 2;
    let texture = images
        .texture(
            &key(1),
            |t| t.generation == generation,
            upload_on(generation),
        )
        .expect("uploaded")
        .expect("held");
    assert_eq!(texture.generation, 2);
    assert_eq!(uploads.get(), 2);
    assert_eq!(alive.get(), 1);
    // An upload that cannot be made now (past the loop's budget) is the caller's to retry.
    let deferred = images.texture(&key(1), |_| false, |_| Err::<Texture, _>("later"));
    assert_eq!(deferred.map(|t| t.is_some()), Err("later"));
    assert!(images.knows(&key(1)));
    // Not held: nothing to upload.
    let none = images.texture(&key(9), |_| true, upload_on(generation));
    assert_eq!(none.map(|t| t.is_none()), Ok(true));
    // An evicted image lets its texture go.
    images.declare(image(2)).expect("held");
    images.declare(image(3)).expect("held");
    images.trim();
    assert!(!images.knows(&key(1)));
    assert_eq!(alive.get(), 0);
}

#[test]
fn the_ledger_is_empty_once_the_store_goes() {
    let census = Census::default();
    let mut images: ImageStore<u32> = ImageStore::new(&census, ImageBudget::PLAN);
    for seed in 1..=3 {
        images.declare(image(seed)).expect("held");
    }
    let pins = images.pin([&key(1)[..]]).expect("pinned");
    drop(images);
    drop(pins);
    let ledger = census.snapshot();
    assert_eq!(ledger.count(POLICY_IMAGES), 0);
    assert_eq!(ledger.bytes(POLICY_IMAGES), 0);
    assert_eq!(ledger.count(POLICY_IMAGES_PINNED), 0);
}

#[test]
fn the_plans_budget_holds_the_largest_images() {
    // 4.11: 64 MiB in all, 16 MiB of them unpinned; an image is at most 256x256 (256 KiB).
    assert_eq!(ImageBudget::PLAN.bytes, 64 << 20);
    assert_eq!(ImageBudget::PLAN.unpinned_bytes, 16 << 20);
    let (mut images, _census) = store(ImageBudget::PLAN);
    let rgba = vec![3; 256 * 256 * 4];
    let big = |scale120: u32| DeclareImage {
        key: ImageKey::of(256, 256, scale120, &rgba).as_bytes().to_vec(),
        width: 256,
        height: 256,
        scale120,
        rgba: rgba.clone(),
    };
    for scale120 in 120..120 + 65 {
        images.declare(big(scale120)).expect("held");
    }
    // 65 of 256 KiB: one past the 16 MiB unpinned.
    assert_eq!(evicted(images.trim()).len(), 1);
}
