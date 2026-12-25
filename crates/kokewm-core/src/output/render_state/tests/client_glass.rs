// SPDX-License-Identifier: GPL-3.0-or-later
//! The single pass (ADR-011) and the blur clients ask for (ADR-040): the scenes the
//! compositor makes of a client's window, and the glasses its configuration makes of them.
//! A blur that shows leaves the single pass; anything short of one keeps it.

use super::*;
use crate::app::ui::paint::testing::attach_recorded_in;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};

/// A compositor whose output is the render state's, over all of which lies one window that
/// lets the background show through.
struct Desktop {
    fixture: Fixture,
    client: TestClient,
    window: ClientToplevel,
}

impl Desktop {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.change_output(frame(120));
        let mut client = fixture.connect().expect("a client");
        let window = fixture.map_toplevel(&mut client).expect("a window");
        let (id, _) = fixture.state().windows().iter().next().expect("a window");
        let at = fixture.state().windows().rect(id).expect("its frame");
        assert_eq!(at, logical(0.0, 0.0, f64::from(W), f64::from(H)));
        let mut desktop = Self {
            fixture,
            client,
            window,
        };
        desktop.contents();
        desktop
    }

    /// The window's next contents, translucent but where it says that they are opaque.
    fn contents(&mut self) {
        let translucent = ShmContents::White {
            width: W,
            height: H,
        };
        self.client
            .attach_shm(self.window, translucent)
            .expect("contents");
        self.commit();
    }

    fn asks(&mut self, region: Option<&[(i32, i32, i32, i32)]>) {
        self.client
            .set_blur_region(self.window, region)
            .expect("asked");
        self.commit();
    }

    fn commit(&mut self) {
        self.client.commit(self.window).expect("a commit");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    /// The output's scene with its glasses, under a small mark of `shade` that makes it unlike
    /// the frame before.
    fn scene(&mut self, shade: f32) -> SceneSnapshot {
        let output = self.fixture.output_id();
        let state = self.fixture.state_mut();
        let mut scene = state.scene_for(output);
        let mut glasses = state.glass_frame(output, (W, H).into(), Default::default());
        attach_recorded_in(state, output, &mut scene, Some(&mut glasses));
        SceneSnapshot {
            windows: scene.windows,
            client_glasses: scene.client_glasses,
            overlays: vec![SceneOverlay::Solid(SceneSolid {
                key: OverlayKey(2),
                rect: logical(0.0, 0.0, 4.0, 4.0),
                color: Color32F::new(shade, shade, shade, 1.0),
            })],
            ..SceneSnapshot::default()
        }
    }

    /// Presents `n` frames: whether each could go in a single pass.
    fn frames(&mut self, state: &mut State, renderer: &mut RecordingRenderer, n: u8) -> Vec<bool> {
        (0..n)
            .map(|i| single_pass_of(state, renderer, &self.scene(shade(i))).0)
            .collect()
    }
}

/// The glasses blurred or drawn in all of `renderer`'s frames.
fn glasses(renderer: &RecordingRenderer) -> usize {
    let ops = renderer.frames().iter().flat_map(|frame| &frame.ops);
    ops.filter(|op| {
        matches!(
            op,
            RecordedOp::Glass { .. } | RecordedOp::GlassKept { .. } | RecordedOp::DrawGlass { .. }
        )
    })
    .count()
}

/// While no blur shows, every frame goes in a single pass: nobody asked; the region is asked
/// but not committed; the window is opaque under all of the region; what was asked is taken
/// back; the blur is switched off.
#[test]
fn frames_without_a_blur_to_show_keep_the_single_pass() {
    type Step = (&'static str, fn(&mut Desktop));
    let steps: [Step; 5] = [
        ("nobody asked", |_| {}),
        ("asked, not committed", |desktop| {
            desktop
                .client
                .set_blur_region(desktop.window, Some(&[(0, 0, W, H)]))
                .expect("asked");
            desktop
                .fixture
                .roundtrip(&mut desktop.client)
                .expect("a roundtrip");
        }),
        ("opaque over the region", |desktop| {
            desktop
                .client
                .set_opaque_region(desktop.window, [0, 0, W, 20], &[])
                .expect("an opaque region");
            desktop.contents();
            desktop.asks(Some(&[(0, 0, W, 20)]));
        }),
        ("taken back", |desktop| desktop.asks(None)),
        ("switched off", |desktop| {
            let mut config = desktop.fixture.state().config().clone();
            config.effects.client_blur.enabled = false;
            desktop.fixture.state_mut().use_config(config);
            desktop.asks(Some(&[(0, 0, W, H)]));
        }),
    ];
    let mut desktop = Desktop::new();
    let mut state = state();
    state.enable_single_pass();
    let mut renderer = RecordingRenderer::new();
    for (what, step) in steps {
        step(&mut desktop);
        let single = desktop.frames(&mut state, &mut renderer, 4);
        assert_eq!(single, [true; 4], "{what}");
    }
    assert_eq!(state.scene().invalidations(), 0);
    assert_eq!(glasses(&renderer), 0, "nothing was blurred");
}

/// A blur that shows reads the scene: the first such frame draws all of the scene that frames
/// in a single pass left stale, the ones after it go in two passes, and a while after the blur
/// went the single pass is back.
#[test]
fn a_blur_leaves_the_single_pass_and_gives_it_back() {
    let mut desktop = Desktop::new();
    let mut state = state();
    state.enable_single_pass();
    let mut renderer = RecordingRenderer::new();
    assert_eq!(desktop.frames(&mut state, &mut renderer, 4), [true; 4]);
    state.scene_mut().set_stale(true);

    desktop.asks(Some(&[(0, 0, W, 20)]));
    let first = desktop.scene(shade(0));
    let (single, damage) = single_pass_of(&mut state, &mut renderer, &first);
    assert!(!single, "it reads the scene");
    assert_eq!(damage, Some(full()), "all of the scene is drawn");
    assert_eq!(state.scene().invalidations(), 1);
    assert_eq!(glasses(&renderer), 2, "blurred and drawn in that frame");
    state.scene_mut().set_stale(false);

    let blurred = 2 * SINGLE_PASS_COOLDOWN;
    let single = desktop.frames(&mut state, &mut renderer, blurred);
    assert!(!single.contains(&true), "while it shows: {single:?}");

    desktop.asks(None);
    let single = desktop.frames(&mut state, &mut renderer, SINGLE_PASS_COOLDOWN + 2);
    let rested = single.iter().take_while(|s| !**s).count();
    assert_eq!(rested, usize::from(SINGLE_PASS_COOLDOWN), "{single:?}");
    assert!(single[rested..].iter().all(|s| *s), "{single:?}");
    assert_eq!(state.scene().invalidations(), 1, "only once");
}
