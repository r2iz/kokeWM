// SPDX-License-Identifier: GPL-3.0-or-later
//! Every window's decoration as the draw path has it (m6-plan 4.2 steps 4 and 6, 4.9, 4.11,
//! 4.12; ADR-031 decisions 19, 23, 25–27): what each window shows (as the app last published
//! it), its texts' rasters and its elements' ids; its pieces on each output's frame, within
//! the frame's draw operations; and once a loop, the text worker's answers and the uploads
//! within the loop's budget.
//!
//! | The app tells | |
//! |---|---|
//! | [`UiPaint::published`] | what a window shows now: its current revision (m6-plan 4.12), the emergency frame's, or nothing; the ids and the texts of the nodes it no longer has go (looked for only when its tree or the revisions it fades from changed: m7-plan C16-5), and the text shadows' layers its looks no longer have (looked for when its revision or those it fades from changed: m8-plan 3.1, J-8429) |
//! | [`UiPaint::forget_window`] | an unmap: the window's ids, texts and worker requests go ([`UiPaint::follow_windows`], once a loop, does it for a window gone without it) |
//! | [`UiPaint::follow_frame_shares`], [`UiPaint::forget_shot_texts`] | the shares of windows' frames and the window screenshots under way: the texts' holders of those that ended go (judgment-log 144.7, 149.5) |
//! | [`UiPaint::follow_outputs`] | the outputs there are: the texts held on one that went go, and what its frames made |
//! | [`UiPaint::measure`], [`UiPaint::estimated`] | a layout's text measures, and the runs it estimated (their shapes are asked for; [`UiPaint::take_remeasure`] says when to lay out again) |
//! | [`UiPaint::take_measure_notes`], [`UiPaint::measure_copy`] | what the text worker's polls learned, in order, and a copy of what they learned so far: the layout worker's measures (`TextService`'s) |
//!
//! | The draw path calls | |
//! |---|---|
//! | [`UiPaint::run`] (once a loop, before the frames) | the worker's exchange; then the uploads, the texts' bands first and then the images the frames found not up, within one loop's budget; whether anything new can be drawn ([`UiPaintRan::drawn`]: the outputs are asked for frames), and whether uploads are left for the next loop ([`UiPaintRan::uploads_left`]: the loop comes again soon, `State::decorations_deadline`) |
//! | [`UiPaint::pieces`] (each output frame, each window) | the window's pieces where its place puts them; what is not up is drawn once it is (the previous raster, or nothing, until then); never uploads |
//! | [`UiPaint::keep_latest`] (each output frame) | what the frame made of each window ([`LatestPieces`]): a closing window's ghost is dressed in it (judgment-log 139); [`UiPaint::forget_window`] and the follows let it go |
//! | [`UiPaint::adopt_input_clips`] (each frame an output submitted) | the clips that frame drew its windows' clients through become those input takes there ([`UiPaint::adopted_input_clip`]; J-11438 (f)): a frame prepared but not shown changes no hit; whether they changed |
//!
//! The text worker wakes the loop when it has answers ([`UiPaint::set_wake`], a calloop
//! ping: `text_cache::worker::loop_wake`); the next [`UiPaint::run`] takes them.
//!
//! The emergency frame draws from the draw operations' own share (`elements::ui::UiOps`).

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use koke_geom::Scale120;
use koke_resource::census::{Census, CensusKey, Tracked};
use koke_text::{FontLibrary, TextRequest, Wake, WorkerLimits};
use koke_ui::{Animator, Insets, NodeId, Paint};
use smithay::utils::{Logical, Physical, Point, Rectangle};

use super::fills::{FillPaint, FillStore, FillsFrame, FillsQueued, UiFills};
use super::images::{self, ImageCopy, ImageUp};
use super::scene::{Painter, revision_pieces};
use crate::app::policy::images::ImageStore;
use crate::app::ui::entity::Shown;
use crate::app::ui::revision::{UiRevisionId, UiSceneRevision};
use crate::app::ui::text_cache::measure::{LayoutMeasure, MeasureCopy, MeasureNote, ShapeMeasures};
use crate::app::ui::text_cache::worker::TextService;
use crate::app::ui::text_cache::{
    ShotViewer, TextCache, TextCacheLimits, TextLayer, TextViewer, UiTextureStore, UploadBudget,
};
use crate::elements::effect::Radii;
use crate::elements::layer::ClientClip;
use crate::elements::ui::aero::{AeroFrame, GlassLie};
use crate::elements::ui::{UiElementIds, UiOps, UiPiece, UiPlace};
use crate::input::OutputId;
use crate::wm::WindowId;

use super::window_icons::WindowIcons;

/// The bytes the text worker's text shadows' work area keeps between masks (one entry while
/// it keeps any; m8-plan 3.1).
pub(crate) const UI_TEXT_SHADOW_WORK_BYTES: CensusKey = CensusKey::new("ui.text.shadow_work_bytes");

/// The pieces [`UiPaint::pieces_over`] made of a window's decoration.
#[derive(Debug)]
pub(crate) struct MadePieces<T> {
    /// Front to back, where they lie on the output.
    pub(crate) pieces: Vec<UiPiece<T>>,
    /// The client's corners at the place's scale.
    pub(crate) radii: Radii,
    /// How many of their lookups drew nothing yet (`Painter::unready`: exact only for a
    /// screenshot's fresh holders).
    pub(crate) unready: usize,
}

/// What a window shows, as the draw path draws it.
#[derive(Clone, Debug)]
pub(crate) enum UiShows {
    /// A decoration's revision (the window's current one).
    Decoration(UiSceneRevision),
    /// The emergency frame's revision (drawn from the draw operations' own share).
    Emergency(UiSceneRevision),
}

impl UiShows {
    /// What the draw path draws of `shown` (a window's current, `UiWindows::shown`): its
    /// revision; the emergency frame laid out as `emergency` (the window's,
    /// `app::ui::emergency::frames`), if there is one; nothing for a bare window.
    pub(crate) fn of(shown: &Shown, emergency: Option<&UiSceneRevision>) -> Option<Self> {
        match shown {
            Shown::Bare => None,
            Shown::Emergency => emergency.cloned().map(Self::Emergency),
            Shown::Decorated { revision, .. } => Some(Self::Decoration(revision.clone())),
        }
    }

    fn revision(&self) -> &UiSceneRevision {
        match self {
            Self::Decoration(revision) | Self::Emergency(revision) => revision,
        }
    }
}

impl<T> UiPaint<T> {
    /// The current revision of what the draw path draws of `window`, if it draws one.
    pub(crate) fn shown_revision(&self, window: WindowId) -> Option<&UiSceneRevision> {
        self.shown.get(&window).map(UiShows::revision)
    }

    pub(crate) fn client_radii(
        &self,
        window: WindowId,
        scale: Scale120,
        motion: Option<&dyn Animator>,
    ) -> Radii {
        let Some(shown) = self.shown.get(&window) else {
            return Radii::SQUARE;
        };
        let revision = shown.revision();
        let radii = match motion {
            Some(motion) => revision.scene_with(motion).client_radii(),
            None => revision.scene().client_radii(),
        };
        Radii::from_logical(radii, scale)
    }

    pub(crate) fn client_radii_of(
        &self,
        window: WindowId,
        scale: Scale120,
        sampled: Option<&koke_ui::UiScene>,
    ) -> Radii {
        let Some(shown) = self.shown.get(&window) else {
            return Radii::SQUARE;
        };
        let radii = sampled
            .unwrap_or_else(|| shown.revision().scene())
            .client_radii();
        Radii::from_logical(radii, scale)
    }
}

/// What an output's latest frame made of a window's decoration (judgment-log 139): its pieces
/// as the frame drew them (the scene's own, its glasses admitted), where the window's surface
/// tree's origin was on the output (whole physical px), the output's scale, the box the
/// pieces may draw in (its decorated box grown by its decoration's reach, whole physical px
/// from the tree's origin), and the window's geometry they were drawn around (judgment-log
/// 141). A closing window's ghost is dressed in it.
#[derive(Debug)]
pub(crate) struct LatestPieces<T> {
    client_clip: Option<ClientClip>,
    rectangular_fallback: bool,
    pieces: Rc<Vec<UiPiece<T>>>,
    tree: Point<i32, Physical>,
    scale: Scale120,
    covers: Rectangle<i32, Physical>,
    geometry: Rectangle<i32, Logical>,
    /// Where its client's blur lay, if it gave way to the decoration's glasses in the frame.
    gave_way: Option<GlassLie>,
}

impl<T> LatestPieces<T> {
    /// `pieces` drawn with the window's surface tree's origin at `tree` on an output of
    /// `scale`, within `covers` (from that origin), around the window's `geometry`.
    pub(crate) fn new(
        pieces: Rc<Vec<UiPiece<T>>>,
        tree: Point<i32, Physical>,
        scale: Scale120,
        covers: Rectangle<i32, Physical>,
        geometry: Rectangle<i32, Logical>,
    ) -> Self {
        Self {
            client_clip: None,
            rectangular_fallback: false,
            pieces,
            tree,
            scale,
            covers,
            geometry,
            gave_way: None,
        }
    }

    /// The same pieces, in place of whose glasses the client's (`gave_way`) is drawn once the
    /// window is drawn otherwise ([`GlassLie::gives_way`]).
    pub(crate) fn with_blur_given_way(self, gave_way: Option<GlassLie>) -> Self {
        Self { gave_way, ..self }
    }

    /// Where the window's glasses lay on the output, front to back: those the frame drew, and its
    /// client's though it gave way to them.
    pub(crate) fn glasses(&self) -> impl Iterator<Item = &GlassLie> {
        let drawn = self.pieces.iter().filter_map(|piece| match piece {
            UiPiece::Glass(glass) => Some(glass.lie()),
            _ => None,
        });
        drawn.chain(&self.gave_way)
    }

    /// The window's geometry the pieces were drawn around.
    pub(crate) fn geometry(&self) -> Rectangle<i32, Logical> {
        self.geometry
    }

    pub(crate) fn with_client_clip(mut self, clip: Option<ClientClip>) -> Self {
        self.client_clip = clip;
        self
    }

    pub(crate) fn input_clip(&self) -> Option<ClientClip> {
        let clip = self.client_clip?;
        if self.rectangular_fallback {
            Some(ClientClip {
                radii: Radii::SQUARE,
                ..clip
            })
        } else {
            (clip.radii != Radii::SQUARE).then_some(clip)
        }
    }

    pub(crate) fn client_radii(&self) -> Radii {
        self.client_clip.map_or(Radii::SQUARE, |clip| clip.radii)
    }

    /// The pieces, front to back, where they lay on the output.
    pub(crate) fn pieces(&self) -> &Rc<Vec<UiPiece<T>>> {
        &self.pieces
    }

    /// Where the window's surface tree's origin was on the output.
    pub(crate) fn tree(&self) -> Point<i32, Physical> {
        self.tree
    }

    /// The output's scale.
    pub(crate) fn scale(&self) -> Scale120 {
        self.scale
    }

    /// Where the pieces may draw, from the tree's origin.
    pub(crate) fn covers(&self) -> Rectangle<i32, Physical> {
        self.covers
    }
}

/// The clip a window's client took input through as a frame an output submitted drew it
/// ([`UiPaint::adopt_input_clips`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AdoptedClip {
    /// The output's scale then (the clip is in its pixels).
    pub(crate) scale: Scale120,
    /// None where the frame drew the client square.
    pub(crate) clip: Option<ClientClip>,
}

/// What one [`UiPaint::run`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct UiPaintRan {
    /// Something new can be drawn (a text's raster or an image went up), or something drawn
    /// is to go (a text shadow's mask let go of: judgment-log 145): the outputs that show
    /// decorations are to draw again.
    pub(crate) drawn: bool,
    /// The layouts that estimated a run are to be made again (`TextService`'s).
    pub(crate) remeasure: bool,
    /// The requests sent to the text worker.
    pub(crate) asked: usize,
    /// The texts' rasters found of an earlier generation, going up again.
    pub(crate) stale: usize,
    /// Uploads are left that the next loop's budget takes (a raster's bands, an image):
    /// the loop is to come again soon. Those held back by the referenced textures' bound,
    /// or by a failing upload, are not.
    pub(crate) uploads_left: bool,
}

/// Cache key for static decoration pieces that depend only on revision, placement, scale,
/// client clip, and emergency mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::ui::paint) struct StaticPiecesKey {
    revision: UiRevisionId,
    origin_x: u64,
    origin_y: u64,
    scale: Scale120,
    client_clip: Option<([i32; 4], [u64; 4])>,
    emergency: bool,
}

impl StaticPiecesKey {
    pub(in crate::app::ui::paint) fn new(
        revision: UiRevisionId,
        origin: koke_geom::Point<f64, koke_geom::OutputPhysical>,
        scale: Scale120,
        client_clip: Option<ClientClip>,
        emergency: bool,
    ) -> Self {
        Self {
            revision,
            origin_x: origin.x().to_bits(),
            origin_y: origin.y().to_bits(),
            scale,
            client_clip: client_clip.map(|c| {
                (
                    [c.rect.loc.x, c.rect.loc.y, c.rect.size.w, c.rect.size.h],
                    c.radii.0.map(f64::to_bits),
                )
            }),
            emergency,
        }
    }
}

/// Cached static decoration pieces for one `(output, window)`.
pub(in crate::app::ui::paint) struct CachedStaticPieces<T> {
    pub(in crate::app::ui::paint) key: StaticPiecesKey,
    pub(in crate::app::ui::paint) pieces: Rc<Vec<UiPiece<T>>>,
    pub(in crate::app::ui::paint) ops_used: usize,
    pub(in crate::app::ui::paint) radii: Radii,
}

/// True when `scene` contains only pure static items that have no external textures, no
/// shaders, no backdrops, and no per-frame viewer side effects.
pub(in crate::app::ui) fn is_cacheable_static_scene(scene: &koke_ui::UiScene) -> bool {
    scene.items().iter().all(|item| {
        matches!(
            item.paint,
            koke_ui::Paint::Fill(koke_ui::Fill::Solid(_))
                | koke_ui::Paint::Border { .. }
                | koke_ui::Paint::Shadow(_)
                | koke_ui::Paint::Icon { .. }
        )
    })
}

/// The draw path's side of every window's decoration (the module's table); `T` is the
/// renderer's texture handle.
pub(crate) struct UiPaint<T> {
    census: Census,
    shown: BTreeMap<WindowId, UiShows>,
    /// The revisions each window's fading nodes are drawn from, as last published.
    fading: BTreeMap<WindowId, Vec<UiRevisionId>>,
    /// How many publications looked for the nodes a window no longer has.
    #[cfg(test)]
    walks: usize,
    texts: TextCache<T>,
    service: TextService,
    ids: UiElementIds,
    outputs: BTreeSet<OutputId>,
    images_wanted: Vec<Vec<u8>>,
    pub(in crate::app) icons: WindowIcons<T>,
    remeasure: bool,
    images_failing: bool,
    icons_first: bool,
    cut: u64,
    warned_cut: bool,
    uploads_left: bool,
    /// The shader fills' caches (G6).
    fills: UiFills<T>,
    /// The text worker's text shadows' work area, as last counted.
    shadow_work: (usize, Option<Tracked>),
    /// What each output's latest frame made of the windows' decorations.
    latest: BTreeMap<OutputId, BTreeMap<WindowId, LatestPieces<T>>>,
    /// Cached pure-static decoration pieces per `(output, window)`.
    static_pieces: BTreeMap<OutputId, BTreeMap<WindowId, CachedStaticPieces<T>>>,
    /// The clips the windows' input takes on each output: those of the latest frame it
    /// submitted ([`Self::adopt_input_clips`]).
    adopted: BTreeMap<OutputId, BTreeMap<WindowId, AdoptedClip>>,
    /// Generation of `Outputs` last passed to [`Self::follow_outputs`].
    last_outputs_gen: Option<u64>,
    /// Generation of `Windows` last passed to [`Self::follow_windows`], and whether any
    /// closing window ghosts were alive then.
    last_windows_gen: Option<(u64, bool)>,
    /// Whether any frame shares or window screenshot viewers were active at the last
    /// [`Self::follow_frame_shares`].
    had_share_or_shot_viewers: bool,
}

impl<T> std::fmt::Debug for UiPaint<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiPaint")
            .field("windows", &self.shown.len())
            .field("ids", &self.ids.len())
            .field("cut", &self.cut)
            .finish_non_exhaustive()
    }
}

pub(in crate::app::ui::paint) type CachedStaticHit<T> = (Rc<Vec<UiPiece<T>>>, usize, Radii);

impl<T: Clone> UiPaint<T> {
    /// No window yet; its textures and rasters counted in `census`; its texts set in
    /// `fonts` by a worker started on the first text.
    pub(crate) fn new(census: &Census, fonts: FontLibrary) -> Self {
        Self {
            census: census.clone(),
            shown: BTreeMap::new(),
            fading: BTreeMap::new(),
            #[cfg(test)]
            walks: 0,
            texts: TextCache::new(census, TextCacheLimits::default()),
            service: TextService::new(fonts, WorkerLimits::default()),
            ids: UiElementIds::default(),
            outputs: BTreeSet::new(),
            images_wanted: Vec::new(),
            icons: WindowIcons::default(),
            remeasure: false,
            images_failing: false,
            icons_first: false,
            cut: 0,
            warned_cut: false,
            uploads_left: false,
            fills: UiFills::new(census),
            shadow_work: (0, None),
            latest: BTreeMap::new(),
            static_pieces: BTreeMap::new(),
            adopted: BTreeMap::new(),
            last_outputs_gen: None,
            last_windows_gen: None,
            had_share_or_shot_viewers: false,
        }
    }

    /// [`Self::new`] with the text worker's bounds `limits`.
    #[cfg(test)]
    pub(crate) fn with_worker_limits(
        census: &Census,
        fonts: FontLibrary,
        limits: WorkerLimits,
    ) -> Self {
        Self {
            service: TextService::new(fonts.clone(), limits),
            ..Self::new(census, fonts)
        }
    }

    /// [`Self::new`] with the texts' bounds `limits`.
    #[cfg(test)]
    pub(crate) fn with_text_limits(
        census: &Census,
        fonts: FontLibrary,
        limits: TextCacheLimits,
    ) -> Self {
        Self {
            texts: TextCache::new(census, limits),
            ..Self::new(census, fonts)
        }
    }

    /// The text worker, once started, calls `wake` whenever it has something for the next
    /// [`Self::run`] (the loop's wake: `text_cache::worker::loop_wake`).
    pub(crate) fn set_wake(&mut self, wake: Wake) {
        self.service.set_wake(wake);
    }

    /// Whether the last [`Self::run`] left uploads for the next loop ([`UiPaintRan::uploads_left`]).
    pub(crate) fn uploads_left(&self) -> bool {
        self.uploads_left || self.icons.uploads_wanted()
    }

    /// `window` shows `shows` now (`None`: no decoration): the ids and texts of the nodes its
    /// revision does not have go (a node that comes back gets new ids, its geometry damaged).
    #[cfg(test)]
    pub(crate) fn published(&mut self, window: WindowId, shows: Option<UiShows>) {
        self.published_over(window, shows, &[]);
    }

    /// [`Self::published`], the nodes of `fading` (the revisions that nodes left, drawn over
    /// it as they fade) kept too. The nodes it no longer has are looked for only when its tree
    /// or the revisions it fades from are not those it showed last.
    pub(crate) fn published_over(
        &mut self,
        window: WindowId,
        shows: Option<UiShows>,
        fading: &[&UiSceneRevision],
    ) {
        let Some(shows) = shows else {
            self.forget_window(window);
            return;
        };
        let fades: Vec<UiRevisionId> = fading.iter().map(|r| r.id()).collect();
        let same_fades = self.fading.get(&window) == Some(&fades);
        let same = self.shown.get(&window).is_some_and(|before| {
            std::sync::Arc::ptr_eq(before.revision().tree_arc(), shows.revision().tree_arc())
        }) && same_fades;
        let same_revision = same_fades
            && self
                .shown
                .get(&window)
                .is_some_and(|before| before.revision().id() == shows.revision().id());
        if !same_revision {
            let shadows = text_shadow_layers(shows.revision(), fading);
            self.texts.retain(|holder| match holder.layer {
                TextLayer::Shadow(index) if holder.window == window => shadows
                    .get(&holder.node)
                    .is_some_and(|&count| usize::from(index) < count),
                _ => true,
            });
        }
        if !same {
            #[cfg(test)]
            {
                self.walks += 1;
            }
            let tree = shows.revision().tree();
            let kept = |node| tree.contains(node) || fading.iter().any(|r| r.tree().contains(node));
            self.ids
                .retain(|key| key.window != window || kept(key.node));
            self.texts
                .retain(|holder| holder.window != window || kept(holder.node));
        }
        self.fading.insert(window, fades);
        self.shown.insert(window, shows);
        if !same_revision {
            for cached in self.static_pieces.values_mut() {
                cached.remove(&window);
            }
        }
    }

    /// How many publications looked for the nodes a window no longer has.
    #[cfg(test)]
    pub(crate) fn published_walks(&self) -> usize {
        self.walks
    }

    /// The exit, the outputs gone: every texture goes (the texts' rasters, those of the
    /// cache too), and with them what the windows show; the compositor's own textures are the
    /// outputs' (`app::selfcheck`), not the renderer's.
    pub(crate) fn let_go_of_textures(&mut self) {
        self.texts = TextCache::new(&self.census, TextCacheLimits::default());
        self.shown.clear();
        self.fading.clear();
        self.ids = UiElementIds::default();
        self.images_wanted.clear();
        self.icons.clear_gpu();
        self.fills.let_go_of_textures();
        self.latest.clear();
        self.static_pieces.clear();
    }

    /// After `output`'s frame's pieces were made: the shader fills' textures and redraws its
    /// frames asked for go to `store` (`UiFills::queue`).
    pub(crate) fn queue_fills(
        &mut self,
        output: OutputId,
        store: &mut dyn FillStore<Texture = T>,
    ) -> FillsQueued {
        self.fills.queue(output, store)
    }

    /// The fills' redraws queued on `store` that no submission drew yet (`UiFills::pending_count`).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn pending_fills(&self, store: &dyn FillStore<Texture = T>) -> usize {
        self.fills.pending_count(store)
    }

    /// The keys of the UI fill shaders the frames draw (their pipelines are wanted).
    pub(crate) fn fill_shaders(&self) -> Vec<[u8; 32]> {
        self.fills.shaders()
    }

    /// Monotonic counter bumped whenever [`Self::fill_shaders`] may have changed.
    pub(crate) fn fill_shaders_generation(&self) -> u64 {
        self.fills.shaders_generation()
    }

    /// The keys of the UI fill shaders the output frame being painted drew.
    pub(crate) fn painted_fill_shaders(&self) -> Vec<([u8; 32], koke_render::UserDrawKey)> {
        self.fills.painted_shaders()
    }

    /// The UI fill shader of `key` may not draw (its trial refused it, or the user watch sent
    /// it back): its caches and their queued redraws go.
    pub(crate) fn forget_fill_shader(&mut self, key: [u8; 32]) {
        self.fills.forget_shader(key);
    }

    /// `window` went (unmapped): its ids, texts, worker requests and what the frames made of
    /// it go.
    pub(crate) fn forget_window(&mut self, window: WindowId) {
        self.shown.remove(&window);
        self.fading.remove(&window);
        self.ids.forget_window(window);
        self.texts.forget_window(window);
        self.service.cancel_window(window);
        self.fills.forget_window(window);
        for made in self.latest.values_mut() {
            made.remove(&window);
        }
        for cached in self.static_pieces.values_mut() {
            cached.remove(&window);
        }
        for adopted in self.adopted.values_mut() {
            adopted.remove(&window);
        }
    }

    /// Whether [`Self::follow_outputs`] needs to run for `outputs_gen`.
    pub(crate) fn needs_follow_outputs(&self, outputs_gen: u64) -> bool {
        self.last_outputs_gen != Some(outputs_gen)
    }

    pub(crate) fn note_outputs_followed(&mut self, outputs_gen: u64) {
        self.last_outputs_gen = Some(outputs_gen);
    }

    /// Whether [`Self::follow_windows`] needs to run for `windows_gen` and `has_closing`.
    /// Always runs while any closing window ghost is alive so ending ghosts are retired promptly.
    pub(crate) fn needs_follow_windows(&self, windows_gen: u64, has_closing: bool) -> bool {
        has_closing || self.last_windows_gen != Some((windows_gen, false))
    }

    pub(crate) fn note_windows_followed(&mut self, windows_gen: u64, has_closing: bool) {
        self.last_windows_gen = Some((windows_gen, has_closing));
    }

    pub(crate) fn had_share_or_shot_viewers(&self) -> bool {
        self.had_share_or_shot_viewers
    }

    pub(crate) fn note_share_or_shot_viewers(&mut self, any: bool) {
        self.had_share_or_shot_viewers = any;
    }

    /// The windows there are now: what any other showed goes (as its unmap's
    /// [`Self::forget_window`] would: the explicit call's net, once a loop).
    pub(crate) fn follow_windows(&mut self, windows: impl IntoIterator<Item = WindowId>) {
        let now: BTreeSet<WindowId> = windows.into_iter().collect();
        let gone: Vec<WindowId> = self
            .shown
            .keys()
            .filter(|w| !now.contains(w))
            .copied()
            .collect();
        for window in gone {
            self.forget_window(window);
        }
        for made in self.latest.values_mut() {
            made.retain(|window, _| now.contains(window));
        }
        for cached in self.static_pieces.values_mut() {
            cached.retain(|window, _| now.contains(window));
        }
        for adopted in self.adopted.values_mut() {
            adopted.retain(|window, _| now.contains(window));
        }
    }

    /// Keeps the state of attached outputs and the icon pins of outputs that can draw.
    pub(crate) fn follow_outputs(&mut self, outputs: impl IntoIterator<Item = (OutputId, bool)>) {
        let mut now = BTreeSet::new();
        let mut drawing = BTreeSet::new();
        for (output, can_draw) in outputs {
            now.insert(output);
            if can_draw {
                drawing.insert(output);
            }
        }
        for gone in self.outputs.difference(&now) {
            self.texts.forget_output(*gone);
        }
        self.icons.follow_outputs(&drawing);
        self.latest.retain(|output, _| now.contains(output));
        self.static_pieces.retain(|output, _| now.contains(output));
        self.adopted.retain(|output, _| now.contains(output));
        self.outputs = now;
    }

    pub(in crate::app::ui::paint) fn take_cached_static(
        &self,
        output: OutputId,
        window: WindowId,
        key: StaticPiecesKey,
    ) -> Option<CachedStaticHit<T>> {
        let entry = self.static_pieces.get(&output)?.get(&window)?;
        (entry.key == key).then(|| (Rc::clone(&entry.pieces), entry.ops_used, entry.radii))
    }

    pub(in crate::app::ui::paint) fn store_cached_static(
        &mut self,
        output: OutputId,
        window: WindowId,
        entry: CachedStaticPieces<T>,
    ) {
        self.static_pieces
            .entry(output)
            .or_default()
            .insert(window, entry);
    }

    pub(in crate::app::ui::paint) fn is_emergency(&self, window: WindowId) -> bool {
        matches!(self.shown.get(&window), Some(UiShows::Emergency(_)))
    }

    /// Output `output`'s frame made `latest` of the windows' decorations: what its frames made
    /// before goes (a window it no longer drew has none).
    pub(crate) fn keep_latest(
        &mut self,
        output: OutputId,
        latest: Vec<(WindowId, LatestPieces<T>)>,
    ) {
        let kept = self.latest.entry(output).or_default();
        if kept.len() == latest.len() && latest.iter().all(|(window, _)| kept.contains_key(window))
        {
            for (window, piece) in latest {
                *kept.get_mut(&window).expect("checked above") = piece;
            }
            return;
        }
        kept.clear();
        kept.extend(latest);
    }

    /// What output `output`'s latest frame made of `window`'s decoration, if it drew it.
    pub(crate) fn latest_pieces(
        &self,
        window: WindowId,
        output: OutputId,
    ) -> Option<&LatestPieces<T>> {
        self.latest.get(&output)?.get(&window)
    }

    /// Output `output` submitted the frame it made last ([`Self::keep_latest`]): the clips it
    /// drew its windows' clients through ([`LatestPieces::input_clip`]) become those input
    /// takes there ([`Self::adopted_input_clip`]). Whether they changed: what is under a
    /// pointer that does not move may have (UB4-4: a corner's radius springing, a window that
    /// moved or fell back to its rectangle).
    pub(crate) fn adopt_input_clips(&mut self, output: OutputId) -> bool {
        let Some(made) = self.latest.get(&output).filter(|made| !made.is_empty()) else {
            let before = self.adopted.remove(&output);
            return before.is_some_and(|before| !before.is_empty());
        };
        let now = made.iter().map(|(window, latest)| {
            let clip = AdoptedClip {
                scale: latest.scale(),
                clip: latest.input_clip(),
            };
            (*window, clip)
        });
        let adopted = self.adopted.entry(output).or_default();
        let changed = !adopted
            .iter()
            .map(|(window, clip)| (*window, *clip))
            .eq(now.clone());
        if changed {
            *adopted = now.collect();
        }
        changed
    }

    /// The clip input takes for `window`'s client on output `output`: as the latest frame
    /// the output submitted drew it, if that frame drew it.
    pub(crate) fn adopted_input_clip(
        &self,
        window: WindowId,
        output: OutputId,
    ) -> Option<AdoptedClip> {
        self.adopted.get(&output)?.get(&window).copied()
    }

    pub(crate) fn client_fell_back_to_rectangle(&mut self, window: WindowId, output: OutputId) {
        if let Some(latest) = self
            .latest
            .get_mut(&output)
            .and_then(|latest| latest.get_mut(&window))
        {
            latest.rectangular_fallback = true;
        }
    }

    /// The insets of what `window` shows, if the draw path draws it.
    pub(crate) fn insets(&self, window: WindowId) -> Option<Insets> {
        self.shown.get(&window).map(|s| s.revision().insets())
    }

    /// A measure for one layout (`TextService::measure`).
    pub(crate) fn measure(&mut self) -> LayoutMeasure<'_, dyn ShapeMeasures + '_> {
        self.service.measure()
    }

    /// The runs a layout estimated (`LayoutMeasure::into_inexact`): their shapes are asked
    /// for at the next [`Self::run`].
    pub(crate) fn estimated(&mut self, runs: Vec<TextRequest>) {
        self.service.estimated(runs);
    }

    /// Once a loop, before the frames: the worker's exchange, then the uploads into `store`'s
    /// generation within one loop's budget (the texts' bands, then the images of `images`
    /// the frames found not up).
    pub(crate) fn run<S>(
        &mut self,
        store: &mut S,
        images: &mut ImageStore<ImageCopy<T>>,
    ) -> UiPaintRan
    where
        S: UiTextureStore<Texture = T>,
    {
        let exchanged = self.service.exchange(&mut self.texts);
        self.remeasure |= exchanged.remeasure;
        if exchanged.shadow_work != self.shadow_work.0 {
            let bytes = exchanged.shadow_work;
            self.shadow_work = (
                bytes,
                (bytes > 0).then(|| {
                    self.census
                        .track_bytes(UI_TEXT_SHADOW_WORK_BYTES, bytes as u64)
                }),
            );
        }
        let mut budget = UploadBudget::per_loop();
        let icons = self
            .icons_first
            .then(|| self.icons.upload(store, &mut budget, &self.census));
        self.icons_first = !self.icons_first;
        let uploaded = self.texts.upload(store, &mut budget);
        let mut drawn = uploaded.completed > 0 || uploaded.unshown || exchanged.unshown;
        let mut left = uploaded.left;
        let census = &self.census;
        let mut failed = false;
        self.images_wanted.retain(|key| {
            match images::upload(images, key, store, &mut budget, census) {
                ImageUp::Up => {
                    drawn = true;
                    false
                }
                ImageUp::Gone => false,
                ImageUp::Waits => {
                    left = true;
                    true
                }
                ImageUp::Failed => {
                    failed = true;
                    true
                }
            }
        });
        let (icons_drawn, icons_left) =
            icons.unwrap_or_else(|| self.icons.upload(store, &mut budget, &self.census));
        drawn |= icons_drawn;
        left |= icons_left;
        // Told once until an image goes up again (a lost device fails every loop until the
        // rebuild).
        if failed {
            if !std::mem::replace(&mut self.images_failing, true) {
                tracing::warn!("a declared image's upload failed (tried again later)");
            }
        } else if drawn {
            self.images_failing = false;
        }
        self.uploads_left = left;
        UiPaintRan {
            drawn,
            remeasure: exchanged.remeasure,
            asked: exchanged.asked,
            stale: uploaded.stale,
            uploads_left: left,
        }
    }

    /// The pieces of what `window` shows, placed by `place` on `output` (with `motion`'s
    /// draw-only values, if any), from `store`'s generation and `images`, within `ops`;
    /// `None` if the draw path does not draw the window.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pieces<S>(
        &mut self,
        window: WindowId,
        place: &UiPlace,
        output: OutputId,
        store: &S,
        images: &mut ImageStore<ImageCopy<T>>,
        ops: &mut UiOps,
        motion: Option<&dyn Animator>,
    ) -> Option<Vec<UiPiece<T>>>
    where
        S: UiTextureStore<Texture = T>,
    {
        self.pieces_over(
            window,
            place,
            TextViewer::Output(output),
            store,
            images,
            ops,
            motion,
            &[],
            None,
            None,
            |_, _| None,
        )
        .map(|made| made.pieces)
    }

    /// The shares of windows' frames live now, each a window at a scale, and the window
    /// screenshots under way: the texts' holders of the other shares and shots go (their
    /// references and requests with them; judgment-log 144.7, 149.5).
    pub(crate) fn follow_frame_shares(
        &mut self,
        shares: &[(WindowId, Scale120)],
        shots: &[ShotViewer],
    ) {
        self.texts.retain(|holder| match holder.viewer {
            TextViewer::Output(_) => true,
            TextViewer::Share(scale) => shares.contains(&(holder.window, scale)),
            TextViewer::Shot(shot) => shots.contains(&shot),
        });
    }

    /// The window screenshot `shot` ended: its texts' holders go now (their references and
    /// requests with them; judgment-log 149.5).
    pub(crate) fn forget_shot_texts(&mut self, shot: ShotViewer) {
        self.texts
            .retain(|holder| holder.viewer != TextViewer::Shot(shot));
    }

    /// [`Self::pieces`] for `viewer` (an output's frames, the shares of the window's frame at a
    /// scale, or a screenshot of the window: their texts' holders and shadows,
    /// `Painter::viewer`), with `fading` (each revision that nodes left, with what draws those
    /// nodes alone as they fade; the oldest first) drawn over it, the newest in front, its
    /// glasses as the output frame's `aero` lets them (made whole; `aero::admit_frame` admits
    /// them); with the client's radii, and how many lookups drew nothing yet
    /// ([`MadePieces::unready`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pieces_over<S>(
        &mut self,
        window: WindowId,
        place: &UiPlace,
        viewer: TextViewer,
        store: &S,
        images: &mut ImageStore<ImageCopy<T>>,
        ops: &mut UiOps,
        motion: Option<&dyn Animator>,
        fading: &[(&UiSceneRevision, Box<dyn Animator + '_>)],
        aero: Option<&mut AeroFrame>,
        fills: Option<&FillsFrame<'_, T>>,
        setup: impl FnOnce(Radii, Option<&mut AeroFrame>) -> Option<ClientClip>,
    ) -> Option<MadePieces<T>>
    where
        S: UiTextureStore<Texture = T>,
    {
        let sampled = motion.and_then(|motion| {
            self.shown
                .get(&window)
                .map(|shows| std::sync::Arc::new(shows.revision().scene_with(motion)))
        });
        self.pieces_over_scene(
            window, place, viewer, store, images, ops, sampled, fading, aero, fills, setup,
        )
    }

    /// Like [`Self::pieces_over`], using a pre-sampled (possibly cached) `sampled` scene.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pieces_over_scene<S>(
        &mut self,
        window: WindowId,
        place: &UiPlace,
        viewer: TextViewer,
        store: &S,
        images: &mut ImageStore<ImageCopy<T>>,
        ops: &mut UiOps,
        sampled: Option<std::sync::Arc<koke_ui::UiScene>>,
        fading: &[(&UiSceneRevision, Box<dyn Animator + '_>)],
        mut aero: Option<&mut AeroFrame>,
        fills: Option<&FillsFrame<'_, T>>,
        setup: impl FnOnce(Radii, Option<&mut AeroFrame>) -> Option<ClientClip>,
    ) -> Option<MadePieces<T>>
    where
        S: UiTextureStore<Texture = T>,
    {
        if !matches!(viewer, TextViewer::Output(_)) {
            self.had_share_or_shot_viewers = true;
        }
        let shows = self.shown.get(&window)?;
        let revision = shows.revision();
        let scene = sampled.as_deref().unwrap_or_else(|| revision.scene());
        let radii = Radii::from_logical(scene.client_radii(), place.scale);
        let client_clip = setup(radii, aero.as_deref_mut());
        let fills = fills.map(|frame| FillPaint {
            cache: &mut self.fills,
            frame,
            state: 0,
        });
        let emergency = matches!(shows, UiShows::Emergency(_));
        let wanted = &mut self.images_wanted;
        let mut painter = Painter {
            client_clip,
            texts: &mut self.texts,
            store,
            icons: Some(&mut self.icons),
            images: |key: &[u8]| {
                let up = images::drawn(images, key, store);
                if up.is_none() && !wanted.iter().any(|k| k.as_slice() == key) {
                    wanted.push(key.to_vec());
                }
                up
            },
            viewer,
            aero,
            fills,
            under: None,
            unready: 0,
        };
        let before = ops.cut();
        let mut pieces = Vec::new();
        for (revision, fades) in fading.iter().rev() {
            painter.under = Some(revision.names().clone());
            if let Some(fills) = painter.fills.as_mut() {
                fills.state = u32::from(revision.states().fill_bits());
            }
            pieces.extend(revision_pieces(
                revision,
                Some(fades.as_ref()),
                place,
                &mut painter,
                &mut self.ids,
                ops,
                emergency,
            ));
        }
        painter.under = Some(shows.revision().names().clone());
        if let Some(fills) = painter.fills.as_mut() {
            fills.state = u32::from(shows.revision().states().fill_bits());
        }
        pieces.extend(crate::elements::ui::scene_pieces(
            scene,
            place,
            &mut painter,
            &mut self.ids,
            ops,
            emergency,
        ));
        let cut = ops.cut() - before;
        if cut > 0 {
            self.cut += cut as u64;
            if !std::mem::replace(&mut self.warned_cut, true) {
                tracing::warn!(
                    cut,
                    "a frame's decorations are past its draw operations: the rest is not drawn \
                     (told once)"
                );
            }
        }
        Some(MadePieces {
            pieces,
            radii,
            unready: painter.unready,
        })
    }

    /// Sends the text worker what the texts asked since the loop's exchange (`TextService::send`:
    /// the shares' pieces are made after it; judgment-log 144.7).
    pub(crate) fn send_text_requests(&mut self) {
        self.service.send(&mut self.texts);
    }

    /// What the text worker's polls learned since the last call (`TextService::take_notes`).
    pub(crate) fn take_measure_notes(&mut self) -> Vec<MeasureNote> {
        self.service.take_notes()
    }

    /// A copy of what the text worker's polls learned so far (`TextService::measure_copy`).
    pub(crate) fn measure_copy(&self) -> MeasureCopy {
        self.service.measure_copy()
    }

    /// Whether the layouts that estimated a run are to be made again since the last call
    /// ([`UiPaintRan::remeasure`] of the runs since).
    pub(crate) fn take_remeasure(&mut self) -> bool {
        std::mem::take(&mut self.remeasure)
    }

    /// The first step of [`Self::run`] alone, the text worker's exchange: whether layouts are
    /// to be made again (the measurements that drive the fixture's loops, which draw no frame).
    #[cfg(test)]
    pub(crate) fn exchange_texts(&mut self) -> bool {
        self.service.exchange(&mut self.texts).remeasure
    }

    /// The decorations' pieces left out of frames for the draw operations, so far
    /// (`kokectl debug ui`).
    pub(crate) fn cut(&self) -> u64 {
        self.cut
    }

    /// The text shadows' masks the text worker did not make for one raster's bounds, so far
    /// (`kokectl debug ui`; `TextCache::shadows_dropped`).
    pub(crate) fn text_shadows_dropped(&self) -> u64 {
        self.texts.shadows_dropped()
    }

    /// The text rasters, for tests.
    #[cfg(test)]
    pub(crate) fn texts(&self) -> &TextCache<T> {
        &self.texts
    }

    /// The element ids kept, for tests.
    #[cfg(test)]
    pub(crate) fn ids_len(&self) -> usize {
        self.ids.len()
    }

    /// The id of `key`'s element, taken as a frame that draws it takes it (a new one if its
    /// node's was let go of), for tests.
    #[cfg(test)]
    pub(crate) fn element_id(
        &mut self,
        key: crate::elements::ui::UiElementKey,
    ) -> smithay::backend::renderer::element::Id {
        self.ids.id(key)
    }

    /// The decorations' texts are of `fonts` from now on ([`TextService::set_fonts`]).
    pub(crate) fn set_fonts(&mut self, fonts: FontLibrary) {
        self.service.set_fonts(fonts);
    }

    /// Whether every layout was made with its texts' own measures, for tests: none is made
    /// again until something else changes.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn texts_measured(&self) -> bool {
        !self.remeasure && self.service.answered()
    }

    /// The text worker, for tests.
    #[cfg(test)]
    pub(crate) fn service(&self) -> &TextService {
        &self.service
    }

    /// The text worker, for tests.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn service_mut(&mut self) -> &mut TextService {
        &mut self.service
    }
}

/// How many text shadows each text node of `shows` and `fading` draws under its text (the
/// most of them): the nodes whose scene draws a text, with their looks' text shadows (a
/// shadow of no alpha at rest too, which a motion may draw; m8-plan 3.1, J-8429).
fn text_shadow_layers(
    shows: &UiSceneRevision,
    fading: &[&UiSceneRevision],
) -> BTreeMap<NodeId, usize> {
    let mut layers = BTreeMap::new();
    for revision in std::iter::once(shows).chain(fading.iter().copied()) {
        let looks = revision.looks();
        for item in revision.scene().items() {
            if let Paint::Text(_) = item.paint
                && let Some(look) = looks.get(&item.node)
            {
                let count = look
                    .text_shadows
                    .len()
                    .min(koke_ui::limits::MAX_TEXT_SHADOWS);
                let most = layers.entry(item.node).or_insert(0);
                *most = count.max(*most);
            }
        }
    }
    layers
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
