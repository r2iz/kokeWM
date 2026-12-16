// SPDX-License-Identifier: GPL-3.0-or-later
//! Instantiates the three generic bodies with both views: the real `vk_smithay`
//! `OutputRenderer<'a>` (through `VkRenderer: OutputViewSource<OutputScene>`) and the
//! recording view (through `RecordingRenderer: OutputViewSource<FakeOutputScene>`), each with
//! the nested presenter (test and production allocators) and the DRM presenter.

use std::fs::File;

use smithay::backend::allocator::dmabuf::DmabufAllocator;
use smithay::backend::allocator::gbm::GbmAllocator;

use crate::backend::nested::host::WaylandHostWindow;
use crate::backend::nested::window::CommitPlan;
use crate::elements::scene::SceneSnapshot;
use crate::output::drm::DrmPresenter;
use crate::output::nested::NestedPresenter;
use crate::output::{FrameOutcome, OutputRenderState, PresentError};
use crate::testkit::fake_host::FakeHostSurface;
use crate::testkit::fake_scene::FakeOutputScene;
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::RecordingRenderer;
use crate::vk_smithay::{OutputScene, VkRenderer};

type TestNested = NestedPresenter<FakeHostSurface, MemfdAllocator>;
type ProductNested = NestedPresenter<WaylandHostWindow, DmabufAllocator<GbmAllocator<File>>>;

fn vk_nested_test(
    s: &mut OutputRenderState<OutputScene, TestNested>,
    vk: &mut VkRenderer,
    snap: &SceneSnapshot,
    plan: CommitPlan,
) -> Result<FrameOutcome, PresentError> {
    s.present(vk, snap, plan)
}

fn vk_nested_product(
    s: &mut OutputRenderState<OutputScene, ProductNested>,
    vk: &mut VkRenderer,
    snap: &SceneSnapshot,
    plan: CommitPlan,
) -> Result<FrameOutcome, PresentError> {
    s.present(vk, snap, plan)
}

fn vk_drm(
    s: &mut OutputRenderState<OutputScene, DrmPresenter>,
    vk: &mut VkRenderer,
    snap: &SceneSnapshot,
) -> Result<FrameOutcome, PresentError> {
    s.present(vk, snap, ())
}

fn recording_nested(
    s: &mut OutputRenderState<FakeOutputScene, TestNested>,
    rec: &mut RecordingRenderer,
    snap: &SceneSnapshot,
    plan: CommitPlan,
) -> Result<FrameOutcome, PresentError> {
    s.present(rec, snap, plan)
}

fn recording_drm(
    s: &mut OutputRenderState<FakeOutputScene, DrmPresenter>,
    rec: &mut RecordingRenderer,
    snap: &SceneSnapshot,
) -> Result<FrameOutcome, PresentError> {
    s.present(rec, snap, ())
}

/// Takes the address of every instantiation, so that `cargo build` monomorphizes them.
pub(crate) fn monomorphized() -> usize {
    [
        vk_nested_test as *const () as usize,
        vk_nested_product as *const () as usize,
        vk_drm as *const () as usize,
        recording_nested as *const () as usize,
        recording_drm as *const () as usize,
    ]
    .into_iter()
    .fold(0, usize::wrapping_add)
}
