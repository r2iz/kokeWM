// SPDX-License-Identifier: GPL-3.0-or-later
//! The text cache's test rig: the real text worker on the bundled test fonts only, and a
//! fake generation of the renderer whose handles, as the renderer's `TextureTable`'s,
//! resolve in their own generation only and keep none alive, and whose textures keep their
//! census rows while they live.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::{Rc, Weak};
use std::time::Duration;

use koke_geom::Scale120;
use koke_resource::census::{Census, Tracked};
use koke_text::{
    FontFamily, FontLibrary, Overflow, RasterPaint, RasterSpec, TextStyle, TextWorker, WorkerLimits,
};
use koke_ui::NodeId;

use super::{
    TextAsk, TextCache, TextCacheLimits, TextDraw, TextHolder, TextLayer, TextViewer, TextWant,
    UiTextureStore, UploadBudget,
};
use crate::input::OutputId;
use crate::wm::WindowId;

/// A fake generation of the renderer: the textures it made, alive (with the census rows they
/// were given) while a copy of a handle is (as the table's entries until a sweep), and its
/// identity, which its handles name without keeping it.
#[derive(Debug, Default)]
pub(crate) struct FakeGeneration {
    pub(crate) identity: Rc<()>,
    pub(crate) checks: Cell<usize>,
    made: RefCell<Vec<Weak<Tracked>>>,
    uploads: RefCell<Vec<usize>>,
    pub(crate) fail: Cell<bool>,
}

#[derive(Clone, Debug)]
pub(crate) struct FakeTexture {
    owner: Weak<()>,
    pub(crate) size: (u32, u32),
    _alive: Rc<Tracked>,
}

impl FakeGeneration {
    /// Its textures still alive (a handle copy holds them).
    pub(crate) fn live_textures(&self) -> usize {
        self.made
            .borrow()
            .iter()
            .filter(|t| t.strong_count() > 0)
            .count()
    }

    /// The bytes of each upload since the last call.
    pub(crate) fn take_uploads(&self) -> Vec<usize> {
        std::mem::take(&mut self.uploads.borrow_mut())
    }

    fn take(
        &self,
        width: u32,
        height: u32,
        bytes: &[u8],
        counted: Tracked,
    ) -> Result<FakeTexture, &'static str> {
        if self.fail.get() {
            return Err("the device is lost");
        }
        self.uploads.borrow_mut().push(bytes.len());
        let alive = Rc::new(counted);
        self.made.borrow_mut().push(Rc::downgrade(&alive));
        Ok(FakeTexture {
            owner: Rc::downgrade(&self.identity),
            size: (width, height),
            _alive: alive,
        })
    }
}

impl UiTextureStore for FakeGeneration {
    type Texture = FakeTexture;
    type Error = &'static str;

    fn upload(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
        counted: Tracked,
    ) -> Result<FakeTexture, Self::Error> {
        assert_eq!(pixels.len(), width as usize * height as usize * 4);
        self.take(width, height, pixels, counted)
    }

    fn upload_mask(
        &mut self,
        width: u32,
        height: u32,
        coverage: &[u8],
        counted: Tracked,
    ) -> Result<FakeTexture, Self::Error> {
        assert_eq!(coverage.len(), width as usize * height as usize);
        self.take(width, height, coverage, counted)
    }

    fn generation(&self) -> Option<Weak<()>> {
        Some(Rc::downgrade(&self.identity))
    }

    fn holds(&self, texture: &FakeTexture) -> bool {
        self.checks.set(self.checks.get() + 1);
        texture
            .owner
            .upgrade()
            .is_some_and(|owner| Rc::ptr_eq(&owner, &self.identity))
    }
}

pub(crate) fn library() -> FontLibrary {
    FontLibrary::from_dirs(
        [Path::new(env!("CARGO_MANIFEST_DIR")).join("../koke-text/tests/fonts")],
        "ja_JP.UTF-8",
    )
}

pub(crate) fn window(i: u32) -> WindowId {
    WindowId::from_parts(i, 1)
}

pub(crate) fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a scale")
}

/// The output of the tests whose scale is `wire` (one output a scale).
pub(crate) fn output(wire: u32) -> OutputId {
    OutputId(wire)
}

/// Window `w`'s node `node` on the output of scale `wire` ([`output`]).
pub(crate) fn holder(w: u32, node: u32, wire: u32) -> TextHolder {
    TextHolder {
        window: window(w),
        node: NodeId(node),
        viewer: TextViewer::Output(output(wire)),
        layer: TextLayer::Glyphs,
    }
}

pub(crate) fn want(text: &str, wire: u32) -> TextWant {
    TextWant {
        text: text.to_owned(),
        style: TextStyle::new(FontFamily::SansSerif, 20.0, 400, Overflow::Ellipsis),
        room: 400.0,
        spec: RasterSpec {
            scale: scale(wire),
            paint: RasterPaint::Color([255, 255, 255, 255]),
            subpixel_x: 0,
        },
    }
}

/// The cache, the worker and the census of a test.
pub(crate) struct Rig<T = FakeTexture> {
    pub(crate) cache: TextCache<T>,
    pub(crate) worker: TextWorker,
    pub(crate) census: Census,
}

impl<T: Clone> Rig<T> {
    pub(crate) fn new(limits: TextCacheLimits) -> Self {
        let census = Census::default();
        Self {
            cache: TextCache::new(&census, limits),
            worker: TextWorker::spawn(library(), WorkerLimits::default()).expect("a worker"),
            census,
        }
    }

    /// Sends the cache's requests and takes every result (up to 10 s).
    pub(crate) fn pump(&mut self) {
        for (slot, request) in self.cache.take_requests() {
            self.worker.request(slot, request);
        }
        for _ in 0..10_000 {
            let polled = self.worker.poll();
            self.cache.take_results(polled);
            let accounts = self.worker.accounts();
            if self.worker.font_epoch() != koke_text::FontEpoch::NONE
                && accounts.requests.count == 0
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the worker did not answer: {:?}", self.worker.accounts());
    }

    /// Uploads (each loop's budget) until nothing is left, stale rasters included; the loops
    /// that uploaded.
    pub(crate) fn upload_all<S: UiTextureStore<Texture = T>>(&mut self, store: &mut S) -> usize {
        let mut loops = 0;
        loop {
            let done = self.cache.upload(store, &mut UploadBudget::per_loop());
            if done.bytes == 0 {
                assert_eq!(self.cache.usage().uploading, 0, "a loop uploads a band");
                return loops;
            }
            loops += 1;
        }
    }

    /// Asks, pumps and uploads until `holder` draws `want`.
    pub(crate) fn draw<S: UiTextureStore<Texture = T>>(
        &mut self,
        holder: TextHolder,
        want: &impl TextAsk,
        store: &mut S,
    ) -> TextDraw<T> {
        if let Some(drawn) = self.cache.text(holder, want, store) {
            return drawn;
        }
        self.pump();
        self.cache.text(holder, want, store);
        self.upload_all(store);
        self.cache.text(holder, want, store).expect("drawn")
    }
}
