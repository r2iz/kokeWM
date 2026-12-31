// SPDX-License-Identifier: GPL-3.0-or-later
//! Losses of the device while the cube shows, or waits for, the sky behind it
//! (`app::overview::sky`): each ends the cube at once and lets go of the image and its texture,
//! whether the texture was whole or half given to the GPU, and the next cube reads the file
//! again and shows it from a texture of the new device.

use std::path::PathBuf;

use koke_geom::Point;
use koke_gpu::testing::{GpuTestEnv, SecondDevice};

use super::Session;
use super::losses::{
    Cube, Midway, count, first_output, groups_on_a_row, input, iterate_until, losses, session,
    window_ids,
};
use crate::app::overview::sky::SKY_TEXTURES;
use crate::app::overview::sky::gpu_tests::write_image;
use crate::config::{Config, SkydomeConfig};
use crate::input::InputEvent;
use crate::testkit::client::TestClient;

/// The image's size: two bands of rows for the GPU.
const IMAGE: (u32, u32) = (2304, 1152);

/// The open cube with a sky: each cycle writes an image of another blue to the configured file,
/// opens the cube, turns it so that a corner of the output shows what is behind it, and waits
/// for the stage at which the device is lost, in turn half given to the GPU and shown.
struct CubeUnderSky {
    cube: Cube,
    texture: PathBuf,
    cycles: u8,
    second: SecondDevice,
}

impl CubeUnderSky {
    fn stage(s: &Session) -> &'static str {
        s.app.runtime.state().sky_stage()
    }
}

impl Midway for CubeUnderSky {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        self.cycles += 1;
        let blue = 60 + 30 * self.cycles;
        write_image(&self.texture, IMAGE, blue);
        self.cube.start(s, client);
        let time_us = self.cube.next_time();
        input(
            s,
            InputEvent::PointerMotionAbsolute {
                output: first_output(s),
                at: Point::new(186.0, 120.0),
                time_us,
            },
        );
        if self.cycles % 2 == 1 {
            iterate_until(s, client, "a band of the sky is on its way", |s| {
                Self::stage(s) == "uploading"
            });
        } else {
            let second = &self.second;
            iterate_until(s, client, "the sky of the file as it is now", |s| {
                Self::stage(s) == "ready" && s.screen(0, second).rgba(1, 1)[2].abs_diff(blue) <= 1
            });
        }
        assert_eq!(count(s, SKY_TEXTURES), 1, "its texture");
    }

    fn lost(&mut self, s: &mut Session) {
        let state = s.app.runtime.state();
        assert_eq!(state.overview_shown(), None, "the cube ended");
        assert!(state.declared_overview_hits(first_output(s)).is_none());
        assert_eq!(Self::stage(s), "none", "nothing is held of its sky");
    }

    fn end(&mut self, s: &mut Session, client: &mut TestClient) {
        assert_eq!(Self::stage(s), "none", "no cube, no sky");
        assert_eq!(count(s, SKY_TEXTURES), 0, "the lost device's texture went");
        self.cube.end(s, client);
    }
}

#[test]
fn losses_while_the_cube_shows_its_sky() {
    let env = GpuTestEnv::new("losses_while_the_cube_shows_its_sky");
    let second = env.second_device();
    let (mut s, mut client) = session(&env);
    s.map_white_window(&mut client);
    s.map_white_window(&mut client);
    let ids = window_ids(&s);
    groups_on_a_row(&mut s, &[(ids[0], 1), (ids[1], 2)]);
    let dir = tempfile::tempdir().expect("a directory");
    let texture = dir.path().join("sky.png");
    let mut config = Config::default();
    config.effects.skydome = Some(SkydomeConfig {
        texture: texture.clone(),
        mirror: false,
    });
    s.app.runtime.state_mut().use_config(config);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let mut cube = CubeUnderSky {
        cube: Cube { time_us: 0 },
        texture,
        cycles: 0,
        second,
    };
    losses(env, s, client, &mut cube, 4);
}
