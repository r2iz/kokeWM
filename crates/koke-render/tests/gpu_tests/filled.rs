// SPDX-License-Identifier: GPL-3.0-or-later
//! Textures that their source fills row by row, straight in staging memory (m3-plan Z4):
//! what the source holds is what the texture shows, in every shm format; damage is staged
//! as disjoint rectangles; a fill that fails stages nothing.

use koke_geom::{Buffer, Rect};
use koke_gpu::testing::GpuTestEnv;
use koke_gpu::{Fourcc, UploadStaging};
use koke_render::reference::Image8;
use koke_render::{RenderError, Renderer, ShmFormat};

use super::support::{self, check, staging};
use super::{draw_one_to_one, one_to_one_reference};

/// A premultiplied gradient in `format` whose alpha varies.
fn gradient(format: Fourcc, w: u32, h: u32, seed: u32) -> Image8 {
    Image8::from_fn(w, h, format, |x, y| {
        let a = ((x * 7 + y * 3 + seed) % 256) as u8;
        let c = |k: u32| ((x * k + y + seed) % (u32::from(a) + 1)) as u8;
        [c(3), c(5), c(11), a]
    })
}

/// Fills each row of the staging memory with the pixels of `image` at that row and column.
fn fill_from(image: &Image8) -> impl FnOnce(&mut UploadStaging) -> Result<(), RenderError> + '_ {
    move |staging| {
        for row in staging.rows() {
            let at = (row.y * image.stride + row.x * 4) as usize;
            row.bytes
                .copy_from_slice(&image.bytes[at..at + row.bytes.len()]);
        }
        Ok(())
    }
}

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Buffer> {
    Rect::from_edges(l, t, r, b).expect("a rect")
}

/// For each shm format: a texture filled by its source, then damage of overlapping
/// rectangles filled by a newer source, shows the newer pixels in the damage and the first
/// ones elsewhere. The damage's union is staged once (B1-02).
#[test]
fn textures_filled_by_their_source_match_it_in_every_shm_format() {
    let env = GpuTestEnv::new("textures_filled_by_their_source_match_it_in_every_shm_format");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let (w, h) = (24, 20);
    let damage = [rect(0, 0, 10, 6), rect(4, 3, 16, 9), rect(18, 12, 24, 20)];
    let mut failures = Vec::new();
    for (format, fourcc) in [
        (ShmFormat::Argb8888, Fourcc::ARGB8888),
        (ShmFormat::Xrgb8888, Fourcc::XRGB8888),
        (ShmFormat::Abgr8888, Fourcc::ABGR8888),
        (ShmFormat::Xbgr8888, Fourcc::XBGR8888),
    ] {
        let first = gradient(fourcc, w, h, 1);
        let newer = gradient(fourcc, w, h, 77);
        let texture = renderer
            .texture_filled_by(
                format,
                support::buffer_size(w as i32, h as i32),
                fill_from(&first),
            )
            .expect("a texture");
        renderer.flush_uploads().expect("flush");
        env.device().maintain().expect("maintain");
        renderer
            .update_texture_filled_by(&texture, &damage, fill_from(&newer))
            .expect("an update");
        // 10x6 and 12x6 sharing 6x3, and 6x8.
        assert_eq!(
            staging(env.device()).0,
            1,
            "{format:?}: one staging buffer for the update"
        );
        let actual = draw_one_to_one(&env, &second, &mut renderer, &texture, false);
        let updated = Image8::from_fn(w, h, fourcc, |x, y| {
            let (xi, yi) = (x as i32, y as i32);
            let inside = damage.iter().any(|r| {
                (r.left()..r.right()).contains(&xi) && (r.top()..r.bottom()).contains(&yi)
            });
            if inside {
                newer.rgba(x, y)
            } else {
                first.rgba(x, y)
            }
        });
        failures.extend(
            check(
                &env,
                &format!("{format:?}"),
                &one_to_one_reference(&updated, false),
                &actual,
                &[],
            )
            .err(),
        );
        drop(texture);
    }
    support::assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// The staging of overlapping damage holds each damaged texel once: the bytes of the
/// update's staging memory are the union's (B1-02), on a device whose idle staging buffers
/// are all larger than twice that.
#[test]
fn filled_damage_stages_its_union_once() {
    let env = GpuTestEnv::new("filled_damage_stages_its_union_once");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let image = gradient(Fourcc::ARGB8888, 256, 64, 3);
    let texture = renderer
        .texture_filled_by(
            ShmFormat::Argb8888,
            support::buffer_size(256, 64),
            fill_from(&image),
        )
        .expect("a texture");
    renderer.flush_uploads().expect("flush");
    env.device().maintain().expect("maintain");
    let damage = [rect(0, 0, 64, 16), rect(0, 0, 64, 16), rect(32, 8, 96, 24)];
    renderer
        .update_texture_filled_by(&texture, &damage, fill_from(&image))
        .expect("an update");
    assert_eq!(staging(env.device()), (1, (1024 + 1024 - 256) * 4));
    renderer.flush_uploads().expect("flush");
    drop((texture, renderer));
    env.finish();
}

/// A fill that fails returns its error, and nothing is staged: no texture is made, and an
/// update leaves nothing pending.
#[test]
fn a_failed_fill_stages_nothing() {
    let env = GpuTestEnv::new("a_failed_fill_stages_nothing");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let failing = |_: &mut UploadStaging| Err(RenderError::EmptyTarget);
    let made = renderer.texture_filled_by(ShmFormat::Argb8888, support::buffer_size(8, 8), failing);
    assert!(matches!(made, Err(RenderError::EmptyTarget)), "{made:?}");
    assert_eq!(staging(env.device()), (0, 0), "nothing staged");
    assert!(
        renderer.flush_uploads().expect("flush").is_none(),
        "nothing pending"
    );

    let image = gradient(Fourcc::ARGB8888, 8, 8, 5);
    let texture = renderer
        .texture_filled_by(
            ShmFormat::Argb8888,
            support::buffer_size(8, 8),
            fill_from(&image),
        )
        .expect("a texture");
    renderer.flush_uploads().expect("flush");
    let updated = renderer.update_texture_filled_by(&texture, &[rect(0, 0, 4, 4)], failing);
    assert!(
        matches!(updated, Err(RenderError::EmptyTarget)),
        "{updated:?}"
    );
    assert!(
        renderer.flush_uploads().expect("flush").is_none(),
        "nothing pending"
    );
    drop((texture, renderer));
    env.finish();
}
