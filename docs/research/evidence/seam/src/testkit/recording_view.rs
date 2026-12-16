// SPDX-License-Identifier: GPL-3.0-or-later
//! Body 5: what the adapter adds to `testkit/recording.rs` in stage 1 so that the recording
//! view is an `OutputViewSource` view: Bind<Dmabuf>, Import*, RecordingFence and
//! PresentRenderer.

use koke_resource::retire::GpuPoint;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Buffer, Fourcc};
use smithay::backend::renderer::sync::{Fence, Interrupted, SyncPoint};
use smithay::backend::renderer::{Bind, ImportDma, ImportDmaWl, ImportMem, ImportMemWl};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::{Buffer as BufferCoords, Rectangle, Size};
use smithay::wayland::compositor::SurfaceData;
use std::os::fd::OwnedFd;

use super::fake_scene::FakeOutputScene;
use super::recording::{
    RecordingError, RecordingFramebuffer, RecordingOutputRenderer, RecordingRenderer,
    RecordingTexture,
};
use crate::output::{OutputViewSource, PresentRenderer};

/// The fence of a recorded frame: a per-renderer point completed with ManualCompletion.
#[derive(Debug)]
pub struct RecordingFence {
    pub point: GpuPoint,
}

impl Fence for RecordingFence {
    fn is_signaled(&self) -> bool {
        true
    }
    fn wait(&self) -> Result<(), Interrupted> {
        Ok(())
    }
    fn is_exportable(&self) -> bool {
        false
    }
    fn export(&self) -> Option<OwnedFd> {
        None
    }
}

impl Bind<Dmabuf> for RecordingOutputRenderer<'_> {
    fn bind<'a>(&mut self, target: &'a mut Dmabuf) -> Result<RecordingFramebuffer, RecordingError> {
        Ok(RecordingFramebuffer::new(target.size()))
    }
    fn supported_formats(&self) -> Option<FormatSet> {
        Some(FormatSet::default())
    }
}

impl ImportMem for RecordingOutputRenderer<'_> {
    fn import_memory(
        &mut self,
        data: &[u8],
        format: Fourcc,
        size: Size<i32, BufferCoords>,
        flipped: bool,
    ) -> Result<RecordingTexture, RecordingError> {
        Ok(RecordingTexture::new(size))
    }
    fn update_memory(
        &mut self,
        texture: &RecordingTexture,
        data: &[u8],
        region: Rectangle<i32, BufferCoords>,
    ) -> Result<(), RecordingError> {
        Ok(())
    }
    fn mem_formats(&self) -> Box<dyn Iterator<Item = Fourcc>> {
        Box::new([Fourcc::Argb8888, Fourcc::Xrgb8888].into_iter())
    }
}

impl ImportMemWl for RecordingOutputRenderer<'_> {
    fn import_shm_buffer(
        &mut self,
        buffer: &WlBuffer,
        surface: Option<&SurfaceData>,
        damage: &[Rectangle<i32, BufferCoords>],
    ) -> Result<RecordingTexture, RecordingError> {
        unimplemented!("type check only")
    }
}

impl ImportDma for RecordingOutputRenderer<'_> {
    fn import_dmabuf(
        &mut self,
        dmabuf: &Dmabuf,
        damage: Option<&[Rectangle<i32, BufferCoords>]>,
    ) -> Result<RecordingTexture, RecordingError> {
        Ok(RecordingTexture::new(dmabuf.size()))
    }
}

impl ImportDmaWl for RecordingOutputRenderer<'_> {}

impl PresentRenderer for RecordingOutputRenderer<'_> {
    fn completion_point(sync: &SyncPoint) -> Option<GpuPoint> {
        sync.get::<RecordingFence>().map(|f| f.point)
    }
}

impl OutputViewSource<FakeOutputScene> for RecordingRenderer {
    type Tex = RecordingTexture;
    type Err = RecordingError;
    type View<'a> = RecordingOutputRenderer<'a>;

    fn view<'a>(&'a mut self, scene: &'a mut FakeOutputScene) -> RecordingOutputRenderer<'a> {
        RecordingOutputRenderer::new(self)
    }
}
