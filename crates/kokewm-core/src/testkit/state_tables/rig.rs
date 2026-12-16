// SPDX-License-Identifier: GPL-3.0-or-later
//! The presenter the tables' L2 tests drive: the real `DrmPresenter` over the fake chain of a
//! 64x48 output whose CRTC has every plane (a primary plane that takes client buffers, two
//! overlays, a cursor plane), the recording renderer, memfd buffers, and a scene of plane
//! elements.

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Kind;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::utils::{Physical, Rectangle, Transform};

use crate::output::drm::{DrmPresenter, QueuedFrame};
use crate::output::{
    OutputPresenter, PlaneFlags, PlaneOutcome, PresentError, PresentOutcome, PresentedFrame,
    ScannedOut,
};
use crate::testkit::fake_scanout::{FakePlanes, FakeScanout};
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::RecordingRenderer;
use crate::testkit::scanout_elements::{ClientBuffers, PlaneElement};
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

pub(super) const W: i32 = 64;
pub(super) const H: i32 = 48;
/// The color of the cursor's solid, which no other element has.
pub(super) const CURSOR_COLOR: Color32F = Color32F::new(1.0, 1.0, 1.0, 1.0);
/// How many presents an unchanged scene may take to settle.
const SETTLE_FRAMES: usize = 8;

pub(super) type Chain = FakeScanout<MemfdAllocator>;

/// Every plane the fake CRTC can have.
pub(super) const ALL_PLANES: FakePlanes = FakePlanes {
    primary: true,
    overlays: 2,
    cursor: true,
};

/// Every plane allowed.
pub(super) const ALL_FLAGS: PlaneFlags = PlaneFlags {
    primary: true,
    overlay: true,
    cursor: true,
    skip_cursor_only_updates: false,
};

pub(super) fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// The element of `element`'s client buffer on a plane.
pub(super) fn scanned(element: &PlaneElement) -> ScannedOut {
    ScannedOut {
        id: element.id.clone(),
        buffer: element.buffer.clone().expect("a client's element"),
    }
}

/// An output of the rig's mode, at scale 1.
fn output(name: &str) -> Output {
    let output = Output::new(
        name.into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "test".into(),
            serial_number: String::new(),
        },
    );
    output.change_current_state(
        Some(Mode {
            size: (W, H).into(),
            refresh: 60_000,
        }),
        Some(Transform::Normal),
        Some(Scale::Integer(1)),
        Some((0, 0).into()),
    );
    output
}

/// The elements of the rig's scenes.
#[derive(Clone, Debug)]
pub(super) struct Scene {
    /// A `Kind::Cursor` solid, in front.
    pub(super) cursor: PlaneElement,
    /// A client's window that does not cover the output: an overlay's.
    pub(super) window: PlaneElement,
    /// A client's window covering the output: the primary plane's.
    pub(super) fullscreen: PlaneElement,
    /// A solid only the renderer draws, behind.
    pub(super) background: PlaneElement,
}

impl Scene {
    fn new(buffers: &mut ClientBuffers) -> Self {
        Self {
            cursor: PlaneElement::new(Kind::Cursor, rect(40, 30, 8, 8), CURSOR_COLOR),
            window: PlaneElement::client(rect(4, 4, 16, 12), buffers.buffer()),
            fullscreen: PlaneElement::client(rect(0, 0, W, H), buffers.buffer()),
            background: PlaneElement::new(
                Kind::Unspecified,
                rect(0, 0, W, H),
                Color32F::new(0.2, 0.2, 0.2, 1.0),
            ),
        }
    }

    /// Every element, front to back: one for each plane, and the background behind.
    pub(super) fn on_every_plane(&self) -> Vec<PlaneElement> {
        vec![
            self.cursor.clone(),
            self.window.clone(),
            self.fullscreen.clone(),
            self.background.clone(),
        ]
    }

    /// The cursor over the background.
    pub(super) fn cursor_only(&self) -> Vec<PlaneElement> {
        vec![self.cursor.clone(), self.background.clone()]
    }
}

/// A presenter on the fake chain of one output, its renderer and journal, and a client.
pub(super) struct Rig {
    pub(super) presenter: DrmPresenter<Chain>,
    pub(super) renderer: RecordingRenderer,
    pub(super) journal: TtyJournal,
    pub(super) buffers: ClientBuffers,
    pub(super) scene: Scene,
    _output: Output,
}

impl Rig {
    /// A rig on its own device whose CRTC has every plane, nothing queued yet.
    pub(super) fn new() -> Self {
        Self::named("f2-tables")
    }

    /// As [`new`](Self::new), on an output of this name (a second output of a test).
    pub(super) fn named(name: &str) -> Self {
        let output = output(name);
        let journal = TtyJournal::new();
        let mut chain = FakeScanout::new(
            &output,
            MemfdAllocator::new(),
            FormatSet::from_iter([Format {
                code: Fourcc::Xrgb8888,
                modifier: Modifier::Linear,
            }]),
            journal.clone(),
            DeviceState::new(),
        );
        chain.set_planes(ALL_PLANES);
        let mut buffers = ClientBuffers::new();
        let scene = Scene::new(&mut buffers);
        Self {
            presenter: DrmPresenter::new(chain),
            renderer: RecordingRenderer::new(),
            journal,
            buffers,
            scene,
            _output: output,
        }
    }

    pub(super) fn chain(&self) -> &Chain {
        self.presenter.chain()
    }

    pub(super) fn chain_mut(&mut self) -> &mut Chain {
        self.presenter.chain_mut()
    }

    /// Presents `elements` with `flags`.
    pub(super) fn present(
        &mut self,
        elements: &[PlaneElement],
        flags: PlaneFlags,
    ) -> Result<PresentOutcome, PresentError> {
        self.presenter.present(&mut self.renderer, elements, flags)
    }

    /// Presents `elements` with `flags`, which queues a frame.
    ///
    /// # Panics
    /// If the present fails or queues nothing.
    pub(super) fn queue(
        &mut self,
        elements: &[PlaneElement],
        flags: PlaneFlags,
    ) -> (PresentedFrame, PlaneOutcome) {
        match self.present(elements, flags) {
            Ok(PresentOutcome::Queued(frame, planes)) => (frame, planes),
            other => panic!("a frame is queued: {other:?}"),
        }
    }

    /// The pending flip happens.
    ///
    /// # Panics
    /// If no flip is pending.
    pub(super) fn flip(&mut self) -> QueuedFrame {
        self.presenter
            .flipped()
            .expect("no error")
            .expect("a flip is pending")
    }

    /// Presents `elements` with `flags` and flips the frame it queues.
    pub(super) fn show(&mut self, elements: &[PlaneElement], flags: PlaneFlags) -> PlaneOutcome {
        let (_, planes) = self.queue(elements, flags);
        self.flip();
        planes
    }

    /// Shows `elements` with `flags` until a present has nothing to queue, then empties the
    /// journal and the renderer's frames.
    ///
    /// # Panics
    /// If a present still queues a frame after [`SETTLE_FRAMES`].
    pub(super) fn settle(&mut self, elements: &[PlaneElement], flags: PlaneFlags) {
        for _ in 0..SETTLE_FRAMES {
            match self.present(elements, flags).expect("presented") {
                PresentOutcome::Skipped => {
                    self.journal.take();
                    self.renderer.take_frames();
                    return;
                }
                PresentOutcome::Queued(..) => {
                    self.flip();
                }
            }
        }
        panic!("the output did not settle");
    }

    /// The chain's calls since the last time they were taken.
    pub(super) fn calls(&self) -> Vec<TtyEntry> {
        self.journal.take()
    }

    /// How many times the frames drawn since the last call drew the cursor's solid.
    pub(super) fn cursors_drawn(&mut self) -> usize {
        self.renderer
            .take_frames()
            .iter()
            .flat_map(|frame| &frame.ops)
            .filter(|op| {
                matches!(op, crate::testkit::recording::RecordedOp::Solid { color, .. }
                    if *color == CURSOR_COLOR)
            })
            .count()
    }
}
