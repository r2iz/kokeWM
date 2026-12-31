// SPDX-License-Identifier: GPL-3.0-or-later
//! The one composition for client-rendering GPU tests: the headless fixture with the real
//! `VkRenderer` (which also checks the clients' dmabuf imports), an `OutputRenderState` on
//! the fixture's output over a `NestedPresenter` on a `FakeHostSurface` with GBM buffers,
//! and readback of the last committed buffer by an independent device. A test composition,
//! not a backend.

use std::cell::RefCell;
use std::rc::Rc;

use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_render::reference::Image8;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::utils::Buffer;

use super::fake_host::FakeHostSurface;
use super::fixture::Fixture;
use crate::app::nested::{HostAllocator, host_allocator};
use crate::app::runtime::prepare_overview;
use crate::app::thumbnails::Thumbnails;
use crate::app::window_layers::WindowLayers;
use crate::backend::nested::window::CommitPlan;
use crate::output::nested::NestedPresenter;
use crate::output::render_state::FrameOutcome;
use crate::output::{InvalidateReason, OutputRenderState};
use crate::vk_smithay::testing::read_image;
use crate::vk_smithay::{ModifierPolicy, OutputScene, VkRenderer};

/// The output mode a fixture starts with.
const START_MODE: (i32, i32) = (160, 120);

type GpuOutput = OutputRenderState<OutputScene, NestedPresenter<FakeHostSurface, HostAllocator>>;

/// The GPU fixture. Host buffers are XRGB8888 LINEAR (XRGB2101010 for an HDR output's PQ
/// encode: [`Self::ten_bit`]); the renderer's modifier policy is the widest (up to
/// RC_CCS_CC), and the fixture's dmabuf global advertises its formats.
pub struct GpuFixture {
    // Dropped in this order: the compositor (and the clients' surfaces with their
    // textures), the output, then the renderer and the devices.
    fixture: Fixture,
    output: GpuOutput,
    frame: OutputFrame,
    /// The client buffers of the frames presented since the last settle.
    held: Vec<Buffer>,
    /// The windows' raw layers and thumbnails an overview mode draws, as the runtime keeps
    /// them (`app::thumbnails`).
    layers: WindowLayers,
    thumbnails: Thumbnails,
    vk: Rc<RefCell<VkRenderer>>,
    second: SecondDevice,
    env: GpuTestEnv,
}

impl std::fmt::Debug for GpuFixture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuFixture")
            .field("frame", &self.frame)
            .finish_non_exhaustive()
    }
}

impl GpuFixture {
    /// Creates the fixture for `test` (takes a GPU slot through `GpuTestEnv`), with a
    /// 160x120 output at scale 1.
    ///
    /// # Panics
    /// If a part cannot be created.
    pub fn new(test: &str) -> Self {
        Self::on(GpuTestEnv::new(test))
    }

    /// As [`Self::new`], on a device without validation (`GpuTestEnv::for_timing`), whose
    /// CPU time would swamp the GPU times a timing test reads; a validated test checks the
    /// same scene.
    ///
    /// # Panics
    /// If a part cannot be created.
    pub fn for_timing(test: &str) -> Self {
        Self::on(GpuTestEnv::for_timing(test))
    }

    /// As [`Self::new`], with the renderer the app makes (`app::render_device`): it samples
    /// and advertises the client formats (10-bit, half-float and YCbCr) whose start-up check
    /// passes on the test device, as a started kokeWM does (ADR-029 decision 30).
    ///
    /// # Panics
    /// If a part cannot be created, or the check fails the start.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn with_checked_client_formats(test: &str) -> Self {
        Self::with_renderer(GpuTestEnv::new(test), |env, mut render| {
            let checked =
                crate::app::startup_client_check(env.device(), &mut render, ModifierPolicy::CcsCc);
            VkRenderer::with_client_formats(render, ModifierPolicy::CcsCc, checked)
        })
    }

    /// As [`Self::new`], its host buffers XRGB2101010 (or ARGB2101010 when GBM refuses
    /// XRGB2101010, as on NVIDIA): the app's frames encoded for an HDR output (PQ needs 10
    /// bits; [`Self::next_output_color`]), read back with [`Self::read_output_10bit`].
    ///
    /// # Panics
    /// If a part cannot be created.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn ten_bit(test: &str) -> Self {
        Self::with_host_format(GpuTestEnv::new(test), Fourcc::Xrgb2101010, |_, render| {
            VkRenderer::new(render, ModifierPolicy::CcsCc)
        })
    }

    fn on(env: GpuTestEnv) -> Self {
        Self::with_renderer(env, |_, render| {
            VkRenderer::new(render, ModifierPolicy::CcsCc)
        })
    }

    fn with_renderer(
        env: GpuTestEnv,
        renderer: impl FnOnce(&GpuTestEnv, koke_render::Renderer) -> VkRenderer,
    ) -> Self {
        Self::with_host_format(env, Fourcc::Xrgb8888, renderer)
    }

    fn with_host_format(
        env: GpuTestEnv,
        format: Fourcc,
        renderer: impl FnOnce(&GpuTestEnv, koke_render::Renderer) -> VkRenderer,
    ) -> Self {
        let render =
            koke_render::Renderer::new(env.device()).expect("koke-render on the test device");
        let mut vk = renderer(&env, render);
        let (w, h) = START_MODE;
        let frame = output_frame(w, h, Scale120::ONE);
        let scene = vk
            .create_output_scene(frame.mode_size())
            .expect("an output scene");
        let (main_device, formats) = (vk.main_device(), vk.dmabuf_formats());
        let vk = Rc::new(RefCell::new(vk));
        let mut fixture =
            Fixture::with_renderer_importer(vk.clone()).expect("the headless compositor");
        fixture
            .advertise_dmabuf(main_device, &formats)
            .expect("the renderer's dmabuf formats");
        let census = env.census().clone();
        let mut allocator = host_allocator(env.device()).expect("GBM on the test device's node");
        let modifiers_of = |code: Fourcc| -> Vec<Modifier> {
            let mods: Vec<Modifier> = vk
                .borrow()
                .render_formats()
                .iter()
                .filter(|f| f.code == code)
                .map(|f| f.modifier)
                .collect();
            if mods.contains(&Modifier::Linear) {
                vec![Modifier::Linear]
            } else {
                mods
            }
        };
        let (host_format, host_modifiers) = {
            let mods = modifiers_of(format);
            if format == Fourcc::Xrgb2101010 {
                // NVIDIA GBM refuses XR30; probe once and fall back to AR30 if needed.
                let ok = {
                    use smithay::backend::allocator::Allocator as _;
                    allocator.create_buffer(16, 16, format, &mods).is_ok()
                };
                if ok {
                    (format, mods)
                } else {
                    (Fourcc::Argb2101010, modifiers_of(Fourcc::Argb2101010))
                }
            } else {
                (format, mods)
            }
        };
        let output = OutputRenderState::new(fixture.output().clone(), frame, scene, |output| {
            NestedPresenter::new(
                host(host_format, &host_modifiers),
                allocator,
                (host_format, host_modifiers),
                output,
                census,
            )
        });
        let id = fixture.output_id();
        fixture.state_mut().output_changed(id, frame);
        Self {
            second: env.second_device(),
            fixture,
            output,
            frame,
            held: Vec::new(),
            layers: WindowLayers::default(),
            thumbnails: Thumbnails::default(),
            vk,
            env,
        }
    }

    /// The headless compositor, to connect clients and pump.
    pub fn fixture(&mut self) -> &mut Fixture {
        &mut self.fixture
    }

    /// The GPU test environment (census baselines, the GBM buffers of clients).
    pub fn env(&mut self) -> &mut GpuTestEnv {
        &mut self.env
    }

    /// The independent device that reads the output (and can draw client buffers).
    pub fn second_device(&self) -> &SecondDevice {
        &self.second
    }

    /// The current output frame.
    pub fn frame(&self) -> OutputFrame {
        self.frame
    }

    /// Changes the output to a `w`x`h` mode at `scale`, with a new scene, and hands the new
    /// frame to the compositor state (fullscreen windows follow it; surfaces enter or leave
    /// it).
    pub fn set_output(&mut self, w: i32, h: i32, scale: Scale120) {
        self.frame = output_frame(w, h, scale);
        let scene = self
            .vk
            .borrow_mut()
            .create_output_scene(self.frame.mode_size())
            .expect("an output scene");
        self.output
            .reconfigure(self.frame, scene, InvalidateReason::Resized);
        let id = self.fixture.output_id();
        self.fixture.state_mut().output_changed(id, self.frame);
    }

    /// Presents the fixture's windows (or the session lock) and the pointer's cursor, as the
    /// backends do; true if a frame was committed to the host.
    ///
    /// # Panics
    /// If presenting fails.
    pub fn present(&mut self) -> bool {
        let id = self.fixture.output_id();
        let snapshot = self.fixture.state_mut().scene_for(id);
        let snapshot = self.prepared(snapshot, None);
        self.present_scene(&snapshot)
    }

    /// As [`Self::present`], the frame for `target` (its presentation time, which the
    /// animations sample).
    ///
    /// # Panics
    /// If presenting fails.
    pub fn present_at(&mut self, target: koke_time::MonoTime) -> bool {
        let snapshot = self.scene_at(target);
        self.present_scene(&snapshot)
    }

    /// As [`Self::present_at`], and the scene presented, as the runtime prepared it (its
    /// overview's thumbnails resolved).
    ///
    /// # Panics
    /// If presenting fails, or no frame is committed.
    #[cfg(test)]
    pub(crate) fn present_prepared_at(
        &mut self,
        target: koke_time::MonoTime,
    ) -> crate::elements::scene::SceneSnapshot {
        let snapshot = self.scene_at(target);
        assert!(self.present_scene(&snapshot), "a frame committed");
        snapshot
    }

    /// The scene of the fixture's output for `target` as the runtime prepares it, without
    /// presenting it.
    #[cfg(test)]
    pub(crate) fn prepared_scene_at(
        &mut self,
        target: koke_time::MonoTime,
    ) -> crate::elements::scene::SceneSnapshot {
        self.scene_at(target)
    }

    /// As [`Self::prepared_scene_at`], the scene changed by `look` before it is prepared, where
    /// the app's frame resolves its windows' looks (a user's shader set by hand).
    #[cfg(test)]
    pub(crate) fn prepared_scene_with(
        &mut self,
        target: koke_time::MonoTime,
        look: impl FnOnce(&mut crate::elements::scene::SceneSnapshot),
    ) -> crate::elements::scene::SceneSnapshot {
        let id = self.fixture.output_id();
        let mut snapshot = (self.fixture.state_mut()).scene_without_captures(id, target);
        look(&mut snapshot);
        self.prepared(snapshot, Some(target))
    }

    /// The scene of the fixture's output for `target`, as the runtime prepares it
    /// ([`Self::prepared`]).
    fn scene_at(&mut self, target: koke_time::MonoTime) -> crate::elements::scene::SceneSnapshot {
        let id = self.fixture.output_id();
        let snapshot = (self.fixture.state_mut()).scene_without_captures(id, target);
        self.prepared(snapshot, Some(target))
    }

    /// `snapshot`, the scene of the fixture's output, as the runtime prepares it: its UI
    /// decorations' pieces made, its cards' too (`State::paint_ui_decorations`), its bent
    /// windows given their
    /// bent layers (with their UI decorations) or raw layers, and an overview mode's
    /// thumbnails resolved
    /// (`app::runtime::prepare_overview`), and, for the frame of a `target`, its captures
    /// (`State::ride_captures`).
    fn prepared(
        &mut self,
        mut snapshot: crate::elements::scene::SceneSnapshot,
        target: Option<koke_time::MonoTime>,
    ) -> crate::elements::scene::SceneSnapshot {
        let output = self.fixture.output_id();
        let cards = self.fixture.state_mut().paint_ui_decorations(
            output,
            &*self.vk.borrow(),
            &mut snapshot,
            target,
            &self.output,
        );
        self.fixture
            .state_mut()
            .queue_ui_fills(output, &mut *self.vk.borrow_mut());
        let scale = self.frame.scale();
        self.layers
            .attach_bent(&mut self.vk.borrow_mut(), &mut snapshot, &self.frame);
        self.layers
            .attach(&mut self.vk.borrow_mut(), &mut snapshot, scale, &cards);
        let id = self.fixture.output_id();
        self.fixture
            .state_mut()
            .scene_layers_attached(id, &snapshot);
        prepare_overview(
            self.fixture.state_mut(),
            &mut self.vk.borrow_mut(),
            &mut self.layers,
            &mut self.thumbnails,
            id,
            &mut snapshot,
            &cards,
        );
        if let Some(target) = target {
            (self.fixture.state_mut()).declared_pictures_gate(id, &mut snapshot, target);
            self.fixture.state_mut().ride_captures(id, &mut snapshot);
        }
        self.fixture
            .state_mut()
            .draw_ghost_masks(&mut self.vk.borrow_mut(), &mut snapshot);
        snapshot
    }

    /// How many thumbnails the fixture keeps for an overview mode.
    #[cfg(test)]
    pub fn thumbnails_kept(&self) -> usize {
        self.thumbnails.len()
    }

    /// Draws the whole frame for `target` anew (the render state invalidated: no damage
    /// tracking) and gives the GPU time of its scene pass, from the passes' timestamps
    /// (m3-plan Z3), once the frame completed; the host releases its buffers.
    ///
    /// # Panics
    /// If presenting fails, or the frame is not measured.
    pub fn present_measured_at(&mut self, target: koke_time::MonoTime) -> std::time::Duration {
        self.present_measured_passes_at(target).scene
    }

    /// Draws the whole frame of `snapshot` anew (as [`Self::present_measured_at`]) and gives
    /// the GPU time of each of its passes, once the frame completed.
    ///
    /// # Panics
    /// If presenting fails, or the frame is not measured.
    pub(crate) fn present_measured(
        &mut self,
        snapshot: &crate::elements::scene::SceneSnapshot,
    ) -> koke_render::PassTimes {
        self.output
            .invalidate_render_state(InvalidateReason::RenderError);
        let point = self.present_point(snapshot).expect("a frame drawn in full");
        let _ = self.read_output();
        match self.vk.borrow().frame_times(point) {
            koke_render::FrameTimes::Measured(times) => times,
            other => panic!("the frame's times: {other:?}"),
        }
    }

    /// As [`Self::present_measured_at`], the GPU time of each kind of pass of the frame's
    /// submission (its layers' and thumbnails' draws among them).
    ///
    /// # Panics
    /// If presenting fails, or the frame is not measured.
    pub fn present_measured_passes_at(
        &mut self,
        target: koke_time::MonoTime,
    ) -> koke_render::PassTimes {
        let snapshot = self.scene_at(target);
        self.present_measured(&snapshot)
    }

    /// Lets go of every window's raw layer, as two maintenance periods in which no scene
    /// asked for them would: the next scene that needs one draws it again.
    pub fn forget_window_layers(&mut self) {
        self.layers.forget_unused();
        self.layers.forget_unused();
    }

    /// Ends one maintenance period of the windows' raw layers, as the runtime's idle
    /// maintenance does: those no scene asked for since the last end are forgotten.
    pub fn end_window_layers_period(&mut self) {
        self.layers.forget_unused();
    }

    /// The offscreen pool's maintenance at `now`, as the runtime's idle maintenance runs it
    /// (`app::runtime::maintain_offscreen`: with the fixture's thumbnails, so that an overview
    /// whose pictures the pool refused is asked for a frame once the pool gives images back).
    ///
    /// # Panics
    /// If the pool's maintenance fails.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn maintain_offscreen(&mut self, now: koke_time::MonoTime) {
        crate::app::runtime::maintain_offscreen(
            self.fixture.state_mut(),
            &mut self.vk.borrow_mut(),
            &mut self.thumbnails,
            now,
        )
        .expect("the pool maintained");
    }

    /// The runtime's idle maintenance of the pictures at `now`: the windows' layers, the
    /// overviews' thumbnails and the renderer's caches swept (`app::runtime::sweep_pictures`),
    /// then the offscreen pool's maintenance ([`Self::maintain_offscreen`]).
    ///
    /// # Panics
    /// If the pool's maintenance fails.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn maintain_pictures(&mut self, now: koke_time::MonoTime) {
        crate::app::runtime::sweep_pictures(
            self.fixture.state(),
            &mut self.vk.borrow_mut(),
            &mut self.layers,
            &mut self.thumbnails,
        );
        self.maintain_offscreen(now);
    }

    /// How many windows' raw layers the fixture keeps for its scenes.
    pub fn window_layers(&self) -> usize {
        self.layers.len()
    }

    /// Whether the fixture keeps `window`'s decorated layer at the output's scale (its bent
    /// layer, or what an overview's card of it copies: judgment-log 142).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn holds_decorated_layer(&self, window: &smithay::desktop::Window) -> bool {
        self.layers.holds_decorated(window, self.frame.scale())
    }

    /// The output draws its next frames in `color` at the color epoch after its own
    /// (`OutputRenderState::set_color`, as the TTY's HDR driver does it).
    #[cfg(test)]
    pub(crate) fn next_output_color(&mut self, color: &koke_color::OutputColor) {
        let epoch = self.output.color_epoch().next();
        self.output.set_color(color, epoch);
    }

    /// Whether the output's scene holds its latest frame, so that a capture-only encode may
    /// answer from it.
    #[cfg(test)]
    pub(crate) fn scene_known(&mut self) -> bool {
        self.output.scene_mut().is_known()
    }

    /// What the raw layer of `window` at scale 1 is to show now, as the fixture's layers
    /// count it (without drawing it); `None` if the window shows nothing.
    #[cfg(test)]
    pub(crate) fn window_layer_revision(
        &mut self,
        window: &smithay::desktop::Window,
    ) -> Option<crate::vk_smithay::layer_store::LayerRevision> {
        self.layers
            .revision(&mut self.vk.borrow_mut(), window, Scale120::ONE)
            .map(|(revision, _)| revision)
    }

    /// Presents `snapshot` (a scene the test made, as a backend would from the state); true
    /// if a frame was committed to the host. The client buffers its offscreen draws read are
    /// held as the frame's.
    ///
    /// # Panics
    /// If presenting fails.
    pub(crate) fn present_scene(
        &mut self,
        snapshot: &crate::elements::scene::SceneSnapshot,
    ) -> bool {
        self.present_point(snapshot).is_some()
    }

    /// As [`Self::present_scene`], the frame drawn in full (the render state invalidated: no
    /// damage tracking), so that a scene the output already shows is drawn and committed too,
    /// and [`Self::read_output`] reads what this scene draws.
    ///
    /// # Panics
    /// If presenting fails.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn present_scene_in_full(
        &mut self,
        snapshot: &crate::elements::scene::SceneSnapshot,
    ) -> bool {
        self.output
            .invalidate_render_state(InvalidateReason::RenderError);
        self.present_scene(snapshot)
    }

    /// Asserts that an output with a correction (ADR-048) shows `snapshot` as its LUT makes it of
    /// what one without shows, everywhere and once. The output has none after it.
    ///
    /// # Panics
    /// If it does not, or presenting fails.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn assert_corrected_once(
        &mut self,
        snapshot: &crate::elements::scene::SceneSnapshot,
        what: &str,
    ) {
        let lut = crate::testkit::through_lut::strong();
        let [plain, shown] = [None, Some(lut.clone())].map(|lut| {
            self.output.scene_mut().correct(lut);
            assert!(self.present_scene_in_full(snapshot), "{what}: a frame");
            self.read_output()
        });
        self.output.scene_mut().correct(None);
        self.output
            .invalidate_render_state(InvalidateReason::ColorChanged);
        crate::testkit::through_lut::assert_through(&lut, &plain, &shown, 2, what);
    }

    /// The renderer, shared with the compositor (borrow it only between the fixture's calls).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn renderer(&self) -> Rc<RefCell<VkRenderer>> {
        self.vk.clone()
    }

    /// The glasses whose kept blur the output's scene holds stale, each with how often it was
    /// marked so (koke-render's `Backdrops::stale_glasses`; judgment-log 134).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn stale_glasses(&self) -> Vec<(koke_render::ops::GlassId, u64)> {
        self.output.scene().backdrops().stale_glasses()
    }

    /// Presents `snapshot`; the submission's point if a frame was committed.
    fn present_point(
        &mut self,
        snapshot: &crate::elements::scene::SceneSnapshot,
    ) -> Option<koke_resource::retire::GpuPoint> {
        let size = self.frame.logical_size_rounded();
        let plan = CommitPlan {
            ack: None,
            viewport_dst: Size::new(size.w(), size.h()).expect("a valid size"),
        };
        let presented = self
            .output
            .present(&mut *self.vk.borrow_mut(), snapshot, plan);
        // As the backends do after each frame (`State::aero_frame_done`).
        let id = self.fixture.output_id();
        self.fixture.state_mut().aero_frame_done(
            id,
            self.output.scene_mut(),
            presented.as_ref().err(),
        );
        let outcome = presented.unwrap_or_else(|e| panic!("presenting failed: {:?}", e.error));
        match outcome {
            FrameOutcome::Queued {
                frame,
                client_buffers,
                ..
            } => {
                let point = frame
                    .gpu_work
                    .expect("the nested presenter's GPU draws every frame");
                // Input takes the clips the submitted frame drew, as the backends' redraw has it
                // (`State::output_redrawn`).
                self.fixture.state_mut().adopt_input_clips(id);
                self.held.extend(client_buffers);
                // What the layers drawn for the frame read, held as the backends hold it.
                let inputs = self.vk.borrow_mut().take_submitted_inputs();
                self.held
                    .extend(inputs.into_iter().flat_map(|(_, buffers)| buffers));
                Some(point)
            }
            FrameOutcome::Skipped | FrameOutcome::Captured { .. } => None,
        }
    }

    /// The last committed host buffer as an independent reader sees it (after the frame's
    /// implicit fence), as XRGB8888 rows; the host then releases every buffer it holds.
    ///
    /// # Panics
    /// If no buffer was committed.
    pub fn read_output(&mut self) -> Image8 {
        let buffer = self
            .output
            .presenter_mut()
            .host()
            .last_committed()
            .expect("a committed host buffer")
            .clone();
        let image = read_image(&self.second, &buffer);
        drop(buffer);
        self.release_host_buffers();
        image
    }

    /// The fourcc of the host's last committed buffer, if any.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn output_format(&self) -> Option<Fourcc> {
        self.output.presenter().host().last_committed().map(|b| {
            use smithay::backend::allocator::Buffer as _;
            b.format().code
        })
    }

    /// [`Self::read_output`] of a [`Self::ten_bit`] fixture: its XRGB2101010 rows.
    ///
    /// # Panics
    /// If no buffer was committed.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn read_output_10bit(&mut self) -> koke_render::reference::Image10 {
        let buffer = self
            .output
            .presenter_mut()
            .host()
            .last_committed()
            .expect("a committed host buffer")
            .clone();
        let image = crate::vk_smithay::testing::read_image_10bit(&self.second, &buffer);
        drop(buffer);
        self.release_host_buffers();
        image
    }

    /// The host releases every buffer it holds.
    pub fn release_host_buffers(&mut self) {
        let presenter = self.output.presenter_mut();
        for id in presenter.host().held_buffers() {
            presenter.host_mut().release(id);
            presenter.released(id);
        }
    }

    /// Waits for the GPU, lets go of the client buffers of presented frames and sweeps the
    /// renderer's caches.
    pub fn settle(&mut self) {
        self.env.settle();
        self.held.clear();
        self.vk.borrow_mut().sweep_caches();
        self.env.settle();
    }

    /// Tears the fixture down and checks the device: no validation message, nothing alive.
    /// Destroy the clients' surfaces first, or their textures outlive the device.
    ///
    /// # Panics
    /// On a validation message or a GPU object that outlives the test.
    pub fn finish(self) {
        let Self {
            fixture,
            output,
            held,
            vk,
            second,
            mut env,
            layers,
            thumbnails,
            ..
        } = self;
        drop((thumbnails, layers));
        drop(fixture);
        drop(output);
        env.settle();
        drop(held);
        drop(vk);
        drop(second);
        env.finish();
    }
}

/// The frame of a `w`x`h` output at `scale`, at the origin.
fn output_frame(w: i32, h: i32, scale: Scale120) -> OutputFrame {
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(w, h).expect("a valid size"),
        scale,
        Transform::Normal,
    )
    .expect("a valid output frame")
}

fn host(format: Fourcc, modifiers: &[Modifier]) -> FakeHostSurface {
    FakeHostSurface::new(FormatSet::from_iter(modifiers.iter().map(|&modifier| {
        Format {
            code: format,
            modifier,
        }
    })))
}
