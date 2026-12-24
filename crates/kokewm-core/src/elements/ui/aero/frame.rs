// SPDX-License-Identifier: GPL-3.0-or-later
//! What the glasses of one output's decorations may do in one frame (m6-plan 4.11's blur row,
//! 4.3a's "ぼかしの落とし" and "ガラスと中身"): whether they blur, the output's blur area that
//! is left, what each window's content surely covers, the glasses that blurred with each
//! window's area of them ([`GlassArea`], which kokewm's log tells for S11's s11-glass), and
//! those past the area ([`PastArea`], which the log and `kokectl effects status` tell): each
//! glass is admitted to blur, to draw only the blur its output kept of it, or not at all
//! ([`Admission`]; judgment-log 134). The output's kept blurs that went stale (something below
//! changed since they were blurred) are told to the frame ([`KeptView`]), which lets those
//! whose wait is over blur again in turn, and tells back what it made ([`KeptReport`]).

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use koke_geom::{Affine2, OutputPhysical};
use smithay::backend::renderer::element::Element;
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Physical, Rectangle, Scale, Size};

use super::MAX_BACKDROP_NODES;
use super::pieces::area;
use crate::elements::commit::DrawnBits;
use crate::wm::WindowId;

/// How fx draws a window this frame whose decoration's glasses it draws mapped with the window
/// (`SceneWindow::glass_map`; judgment-log 136): where its frame is drawn from where it rests,
/// in the output's physical px (the map its tints are drawn under), and its alpha (its
/// glasses' too: none at 0).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct GlassMap {
    pub(crate) map: Affine2<OutputPhysical>,
    /// In `[0, 1]`.
    pub(crate) alpha: f32,
}

/// How an output's frame blurs what clients ask it to, behind their surfaces
/// (`[effects.client_blur]`; ADR-040).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct ClientBlur {
    /// Logical px.
    pub(crate) radius: f64,
    pub(crate) saturation: f32,
}

/// The most glasses one [`GlassHolder`]'s clients blur; any after them are left out.
pub(crate) const MAX_CLIENT_GLASSES: usize = 8;

/// The most glasses all clients blur in one frame, and the most rectangles these draw on (one
/// draw each for each rectangle of the damage); any past either are left out.
const MAX_FRAME_CLIENT_GLASSES: usize = 32;
const MAX_FRAME_CLIENT_RECTS: usize = 2048;

/// Whose glasses a frame admits together ([`super::admit_frame`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum GlassHolder {
    /// A window kokeWM decorates: its decoration's, and its client's lowest.
    Window(WindowId),
    /// A window without a decoration, by its number in the frame.
    Bare(usize),
    /// Surfaces that lie over the windows' own (a panel, popups, subsurfaces), by their number
    /// in the frame.
    Over(usize),
}

impl GlassHolder {
    pub(super) fn is_window(self) -> bool {
        !matches!(self, Self::Over(_))
    }
}

impl From<WindowId> for GlassHolder {
    fn from(window: WindowId) -> Self {
        Self::Window(window)
    }
}

/// How many of a frame's clients' glasses lay past the output's blur area.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClientsPast {
    /// Those that draw the blur their output kept.
    pub(crate) kept: usize,
    /// Those that draw nothing: the surface shows what is behind it unblurred.
    pub(crate) unblurred: usize,
}

/// What a window's content surely covers on an output this frame, the output's physical px:
/// the opaque regions of its surfaces' elements. An element reports a pixel opaque only
/// where it draws it whole and opaque (Smithay's surface elements: the opaque region or a
/// buffer of a format without alpha, at an alpha of 1 (the alpha-modifier and the window's
/// opacity are in it); kokeWM's elements report none where they scale, turn or bend), which
/// is m6-plan 4.3a's rule of where a glass may be left out under the client.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClientCover(Vec<Rectangle<i32, Physical>>);

impl ClientCover {
    /// Nothing is sure: the glass is drawn under all of the client.
    pub(crate) fn none() -> Self {
        Self::default()
    }

    /// The cover of these rectangles (absolute).
    pub(crate) fn of_rects(rects: impl IntoIterator<Item = Rectangle<i32, Physical>>) -> Self {
        Self(rects.into_iter().filter(|r| !r.is_empty()).collect())
    }

    /// What `elements` (a window's surfaces on the output, at `scale`) surely cover: their
    /// opaque regions, made absolute.
    pub(crate) fn of_elements<'a, E: Element + 'a>(
        elements: impl IntoIterator<Item = &'a E>,
        scale: Scale<f64>,
    ) -> Self {
        Self::of_rects(elements.into_iter().flat_map(|e| {
            let at = e.geometry(scale).loc;
            e.opaque_regions(scale).into_iter().map(move |mut r| {
                r.loc += at;
                r
            })
        }))
    }

    /// The rectangles.
    pub(crate) fn rects(&self) -> &[Rectangle<i32, Physical>] {
        &self.0
    }
}

/// The backdrops table an output's frame draws its glasses with (koke-render's
/// `Backdrops::generation` of the output's scene), at the output's render epoch: another
/// table (the scene replaced, the device rebuilt) holds none of the blurs its glasses kept,
/// and after another epoch (any invalidation of the render state: a frame dropped before its
/// submit by a render error, whose blurs draw nothing, among them; J-5335) they may not hold
/// what they should. A glass's commit carries both, and Smithay asks the glass to blur again
/// (J-4861's (b); ADR-011 decision 6's "always together"). The blurs the output keeps of its
/// glasses are kept under its blur epoch, which moves with the render epoch but on a new
/// plane path (judgment-log 134, J-10045, J-10098).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct BackdropTable {
    generation: u64,
    epoch: u64,
    blur_epoch: u64,
}

/// Its three numbers, as its `Hash` feeds them (its Debug prints the same three).
impl DrawnBits for BackdropTable {
    fn feed<H: Hasher>(&self, h: &mut H) {
        self.hash(h);
    }
}

#[cfg(test)]
impl crate::elements::commit::oracle::Moved for BackdropTable {
    fn sample() -> Self {
        Self::new(3).at_epochs(5, 7)
    }

    fn moved(&self) -> Vec<Self> {
        crate::elements::commit::oracle::moved_fields!(
            self,
            BackdropTable {
                generation,
                epoch,
                blur_epoch
            }
        )
    }
}

impl BackdropTable {
    /// The table of this generation, at the first render and blur epochs.
    pub(crate) fn new(generation: u64) -> Self {
        Self {
            generation,
            epoch: 0,
            blur_epoch: 0,
        }
    }

    /// The same table, drawn at the output's render epoch and blur epoch `epoch` (an
    /// invalidation that moves both).
    #[cfg(test)]
    pub(crate) fn at_epoch(self, epoch: u64) -> Self {
        self.at_epochs(epoch, epoch)
    }

    /// The same table, drawn at the output's render epoch `render` and blur epoch `blurs`.
    pub(crate) fn at_epochs(self, render: u64, blurs: u64) -> Self {
        Self {
            epoch: render,
            blur_epoch: blurs,
            ..self
        }
    }

    /// The output's blur epoch it is drawn at, which each glass's blurs are kept under (the
    /// content cache's key: no kept blur is drawn across an invalidation of the render state
    /// but a new plane path's; judgment-log 134, J-10045, J-10098).
    pub(crate) fn blur_epoch(self) -> u64 {
        self.blur_epoch
    }
}

/// What a frame lets one glass do ([`AeroFrame::admit`]; m6-plan 4.11; judgment-log 134).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Admission {
    /// Within the output's blur area: it may blur anew.
    Blurs,
    /// Past the output's blur area: it stays under its tints and draws only the blur its
    /// output kept of it, never a new one (nothing while it has none).
    KeptOnly,
    /// The output's glasses do not blur (its `BlurGuard`), or the window has
    /// [`MAX_BACKDROP_NODES`] glasses admitted already: it is left out, its tints drawn alone.
    Refused,
}

/// A stale glass's wait, as its output's kept blurs tell its frame (the effects'
/// `KeptGlasses`; judgment-log 134, J-10046-J-10051).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wait {
    /// The output's frame attempt it was first seen stale at: the oldest go first.
    pub(crate) since: u64,
    /// Whether it waited its attempts (K): a frame lets it blur again before the glasses of
    /// the windows in front of it, but the frontmost's.
    pub(crate) due: bool,
    /// Whether it has been stale for too long (KEPT_FOR): past the area it draws nothing (its
    /// tints show) until it blurs again.
    pub(crate) expired: bool,
    /// Whether it may go ahead: no refresh of it was tried since it was last marked stale (one
    /// that did not take, a hidden glass's or a failed frame's, waits for the next mark).
    pub(crate) eligible: bool,
}

impl Wait {
    /// The wait of a glass whose stale pieces wait `waits`: its oldest piece's, due, expired
    /// or eligible if any piece is; `None` without one.
    fn of_pieces(waits: impl IntoIterator<Item = Wait>) -> Option<Wait> {
        waits.into_iter().reduce(|a, b| Wait {
            since: a.since.min(b.since),
            due: a.due || b.due,
            expired: a.expired || b.expired,
            eligible: a.eligible || b.eligible,
        })
    }
}

/// What an output's frame knows of the blurs its output kept of its glasses
/// ([`AeroFrame::with_kept`]; judgment-log 134): the stale pieces (by their glass ids) with
/// their waits, the refresh generation of each glass its latest frame made, and the look each
/// of those had (both by its first piece's id).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeptView {
    stale: BTreeMap<u64, Wait>,
    generations: BTreeMap<u64, u64>,
    looks: BTreeMap<u64, CommitCounter>,
}

impl KeptView {
    /// The view of these stale pieces and these glasses' generations.
    pub(crate) fn new(
        stale: impl IntoIterator<Item = (u64, Wait)>,
        generations: impl IntoIterator<Item = (u64, u64)>,
    ) -> Self {
        Self {
            stale: stale.into_iter().collect(),
            generations: generations.into_iter().collect(),
            looks: BTreeMap::new(),
        }
    }

    /// The same view, told the look ([`MadeGlass::look`]) of each glass the output's latest
    /// frame made, by its first piece's id.
    pub(crate) fn with_looks(self, looks: impl IntoIterator<Item = (u64, CommitCounter)>) -> Self {
        Self {
            looks: looks.into_iter().collect(),
            ..self
        }
    }

    /// Whether the glass whose first piece's id is `key` has another look than `look` in the
    /// output's latest frame, or was not made in it: no blur kept of it can be of `look`
    /// unless one of the frames before made it so.
    pub(crate) fn look_changed(&self, key: u64, look: CommitCounter) -> bool {
        self.looks.get(&key) != Some(&look)
    }

    /// The wait of the glass of the pieces `ids`, if any of them is stale.
    pub(crate) fn wait(&self, ids: impl IntoIterator<Item = u64>) -> Option<Wait> {
        Wait::of_pieces(
            ids.into_iter()
                .filter_map(|id| self.stale.get(&id).copied()),
        )
    }

    /// The refresh generation of the glass whose first piece's id is `key` (0 for one the
    /// output's latest frame did not make).
    pub(crate) fn generation(&self, key: u64) -> u64 {
        self.generations.get(&key).copied().unwrap_or(0)
    }
}

/// A glass a frame made and admitted (to blur, or to draw the blur its output kept of it), as
/// the output's kept blurs keep it ([`KeptReport`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MadeGlass {
    /// Its first piece's id: its refresh generation's key.
    pub(crate) key: u64,
    /// Its pieces' glass ids.
    pub(crate) ids: Vec<u64>,
    /// Whether the scene draws its window's glasses: where they lie, bent, or mapped with the
    /// window (judgment-log 136); not while fx draws the window otherwise mapped (J-9087).
    pub(crate) drawn: bool,
    /// Whether a frame can let it blur: it reads no more than the area left after the
    /// frontmost window's glasses, or it is one of those and blurs.
    pub(crate) admissible: bool,
    /// Its refresh generation, which its commit carries.
    pub(crate) generation: u64,
    /// Whether it was stale and blurs again in this frame (its generation moved on).
    pub(crate) refreshed: bool,
    /// What its pieces blur (their regions and clips, filters and blur epoch) as one value:
    /// a glass whose look changes has no kept blur of its new look, and waits again from
    /// that frame (judgment-log 134, J-10097).
    pub(crate) look: CommitCounter,
}

/// The glasses an output's frame made and admitted ([`AeroFrame::kept_report`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeptReport {
    pub(crate) glasses: Vec<MadeGlass>,
}

/// A window's glasses that blurred in one frame, physical px.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GlassArea {
    /// What its glasses' pieces blur.
    pub(crate) glass: u64,
    /// Its client area.
    pub(crate) client: u64,
    /// What of its client area its content surely covers.
    pub(crate) covered: u64,
    /// What of its glasses' pieces lies in its client area.
    pub(crate) under: u64,
}

/// A glass past the output's blur area: the area left was less than it reads (m6-plan 4.11;
/// judgment-log 131, 134), physical px.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PastArea {
    /// The glass's window.
    pub(crate) window: WindowId,
    /// What the glass reads.
    pub(crate) read: u64,
    /// The output's blur area that was left.
    pub(crate) left: u64,
    /// Whether it draws the blur its output kept of it ([`Admission::KeptOnly`]), else its
    /// tint alone.
    pub(crate) kept: bool,
}

/// The glasses of one output's decorations and clients in one frame: see the module
/// documentation.
///
/// The caller makes one for each frame of an output, tells it the output's kept blurs
/// ([`AeroFrame::with_kept`]) and, before it makes a window's decoration's pieces, what the
/// window's content surely covers ([`AeroFrame::window`]) and whether fx draws its glasses
/// mapped with it ([`AeroFrame::drawn_under`]); the pieces of a glass that may blur are made
/// whole. Then each glass is admitted ([`AeroFrame::admit`]) in the order
/// `super::admit_frame` asks them in (the frontmost window's first, then the moving glasses
/// made mapped, then the stale glasses whose wait is over, then the rest from the front:
/// judgment-log 131, 134, 136), whatever order the pieces were made in; what it made is told
/// back ([`AeroFrame::kept_report`]).
#[derive(Clone, Debug)]
pub(crate) struct AeroFrame {
    output: Rectangle<i32, Physical>,
    blurs: bool,
    backdrops: BackdropTable,
    /// The output's kept blurs: the stale glasses' waits and the glasses' generations.
    kept: KeptView,
    /// The blur area, and what is left of it, physical px.
    area: u64,
    area_left: u64,
    /// What was left of it after the frontmost window's glasses, once they were admitted.
    area_after_front: Option<u64>,
    /// The glasses admitted, as the output's kept blurs keep them.
    made: Vec<MadeGlass>,
    /// The glasses past the area, in the order they were asked.
    past_area: Vec<PastArea>,
    /// The window whose decoration's pieces are made, what its content surely covers, and how
    /// fx draws its glasses mapped, if it does.
    window: Option<WindowId>,
    cover: ClientCover,
    mapped: Option<GlassMap>,
    /// How many glasses of each window were admitted so far (to blur or to draw their kept
    /// blur), whatever order the windows' glasses are asked in.
    glasses: BTreeMap<WindowId, usize>,
    /// The glasses admitted (to blur or to draw their kept blur), by window (their pieces'
    /// glass ids).
    blurred: BTreeMap<WindowId, BTreeSet<u64>>,
    /// Each window's client area (told by [`AeroFrame::client_area`]) and its area of the
    /// glasses admitted.
    clients: BTreeMap<WindowId, Rectangle<i32, Physical>>,
    areas: BTreeMap<WindowId, GlassArea>,
    /// The glasses made mapped with their windows that were admitted to blur (judgment-log
    /// 136).
    mapped_blurs: u64,
    /// The clients' glasses (ADR-040): how they blur (`None`: none is made), how many of each
    /// holder's were admitted, those admitted (their pieces' glass ids) and those past the area.
    client_blur: Option<ClientBlur>,
    client_glasses: BTreeMap<GlassHolder, usize>,
    client_rects: usize,
    clients_blurred: BTreeSet<u64>,
    clients_past: ClientsPast,
}

impl AeroFrame {
    /// The frame of an output of `size` (physical px, as it is shown) whose glasses blur if
    /// `blurs` (its `BlurGuard` says), else draw their tint alone. Its blur area is twice its
    /// pixels.
    pub(crate) fn new(size: Size<i32, Physical>, blurs: bool) -> Self {
        let pixels =
            u64::from(size.w.max(0).unsigned_abs()) * u64::from(size.h.max(0).unsigned_abs());
        Self {
            output: Rectangle::from_size(size),
            blurs,
            backdrops: BackdropTable::default(),
            kept: KeptView::default(),
            area: 2 * pixels,
            area_left: 2 * pixels,
            area_after_front: None,
            made: Vec::new(),
            past_area: Vec::new(),
            window: None,
            cover: ClientCover::none(),
            mapped: None,
            glasses: BTreeMap::new(),
            blurred: BTreeMap::new(),
            clients: BTreeMap::new(),
            areas: BTreeMap::new(),
            mapped_blurs: 0,
            client_blur: None,
            client_glasses: BTreeMap::new(),
            client_rects: 0,
            clients_blurred: BTreeSet::new(),
            clients_past: ClientsPast::default(),
        }
    }

    /// The frame blurs what clients ask as `blur` tells (until told: not at all).
    pub(crate) fn with_client_blur(self, blur: Option<ClientBlur>) -> Self {
        Self {
            client_blur: blur,
            ..self
        }
    }

    /// How the frame blurs what clients ask; `None`: not at all (switched off, never asked, or
    /// the output's blur fell back).
    pub(crate) fn client_blur(&self) -> Option<ClientBlur> {
        self.client_blur.filter(|_| self.blurs)
    }

    /// The frame draws its glasses with `backdrops` (the output's scene's; until told, a
    /// table of its own that never changes).
    pub(crate) fn drawn_with(self, backdrops: BackdropTable) -> Self {
        Self { backdrops, ..self }
    }

    /// The backdrops table the frame draws its glasses with.
    pub(crate) fn backdrops(&self) -> BackdropTable {
        self.backdrops
    }

    /// The frame knows the output's kept blurs as `kept` tells them (until told: none stale,
    /// every glass at its first generation).
    pub(crate) fn with_kept(self, kept: KeptView) -> Self {
        Self { kept, ..self }
    }

    /// The output's kept blurs, as the frame was told them.
    pub(crate) fn kept(&self) -> &KeptView {
        &self.kept
    }

    /// The same frame with a blur area of `area` px (a test's, in place of twice the output's
    /// pixels).
    #[cfg(test)]
    pub(crate) fn with_blur_area(self, area: u64) -> Self {
        Self {
            area,
            area_left: area,
            ..self
        }
    }

    /// The next decoration whose pieces are made is `window`'s, whose content surely covers
    /// `cover`, drawn where it lies until told otherwise ([`Self::drawn_under`]).
    pub(crate) fn window(&mut self, window: WindowId, cover: ClientCover) {
        self.window = Some(window);
        self.cover = cover;
        self.mapped = None;
    }

    /// `window`'s decoration, told after [`Self::window`] of it, is drawn under fx's `map`
    /// this frame: its glasses are made mapped with it (judgment-log 136).
    pub(crate) fn drawn_under(&mut self, window: WindowId, map: GlassMap) {
        if self.window == Some(window) {
            self.mapped = Some(map);
        }
    }

    /// How fx draws `window`'s glasses mapped this frame, if it does (`None` for a window it
    /// was not told of).
    pub(crate) fn glass_map(&self, window: WindowId) -> Option<GlassMap> {
        self.mapped.filter(|_| self.window == Some(window))
    }

    /// `window`'s client area is `client` (absolute), told after [`Self::window`] of it: how
    /// much of it the content surely covers is counted.
    pub(crate) fn client_area(&mut self, window: WindowId, client: Rectangle<i32, Physical>) {
        let holes = self
            .cover(window)
            .rects()
            .iter()
            .copied()
            .filter(|r| r.overlaps(client));
        let uncovered: u64 = client.subtract_rects(holes).into_iter().map(area).sum();
        let whole = area(client);
        self.clients.insert(window, client);
        self.areas.insert(
            window,
            GlassArea {
                client: whole,
                covered: whole.saturating_sub(uncovered),
                ..GlassArea::default()
            },
        );
    }

    /// The output, physical px.
    pub(crate) fn output(&self) -> Rectangle<i32, Physical> {
        self.output
    }

    /// Whether the output's glasses blur in this frame (else they draw their tint alone).
    pub(crate) fn blurs(&self) -> bool {
        self.blurs
    }

    /// What `window`'s content surely covers (nothing, for a window it was not told of).
    pub(crate) fn cover(&self, window: WindowId) -> &ClientCover {
        static NONE: ClientCover = ClientCover(Vec::new());
        if self.window == Some(window) {
            &self.cover
        } else {
            &NONE
        }
    }

    /// What a glass of `window` that reads `area` px, stale and waiting `wait` if it is, may
    /// do: it is refused if the output's glasses do not blur or the window has
    /// [`MAX_BACKDROP_NODES`] glasses admitted already; else it blurs if the area is left
    /// (which it then takes), and past the area it draws only the blur its output kept of it,
    /// or nothing once that blur has been stale for too long ([`Wait::expired`];
    /// [`Self::past_area`] tells either). Asked of each glass, in the order the area goes in.
    pub(crate) fn admit(&mut self, window: WindowId, area: u64, wait: Option<Wait>) -> Admission {
        if !self.blurs {
            return Admission::Refused;
        }
        let glasses = self.glasses.entry(window).or_default();
        if *glasses >= MAX_BACKDROP_NODES {
            return Admission::Refused;
        }
        *glasses += 1;
        if self.takes(area) {
            return Admission::Blurs;
        }
        self.past_area.push(PastArea {
            window,
            read: area,
            left: self.area_left,
            kept: !wait.is_some_and(|w| w.expired),
        });
        Admission::KeptOnly
    }

    /// As [`Self::admit`], of a glass a client of `holder` asked for, that draws on `rects`
    /// rectangles: from the same area, but [`MAX_CLIENT_GLASSES`] a holder, apart from its
    /// decoration's, within [`MAX_FRAME_CLIENT_GLASSES`] and [`MAX_FRAME_CLIENT_RECTS`].
    pub(crate) fn admit_client(
        &mut self,
        holder: GlassHolder,
        area: u64,
        rects: usize,
        wait: Option<Wait>,
    ) -> Admission {
        let in_all: usize = self.client_glasses.values().sum();
        let rects = self.client_rects + rects;
        if !self.blurs || in_all >= MAX_FRAME_CLIENT_GLASSES || rects > MAX_FRAME_CLIENT_RECTS {
            return Admission::Refused;
        }
        let glasses = self.client_glasses.entry(holder).or_default();
        if *glasses >= MAX_CLIENT_GLASSES {
            return Admission::Refused;
        }
        *glasses += 1;
        self.client_rects = rects;
        if self.takes(area) {
            return Admission::Blurs;
        }
        if wait.is_some_and(|w| w.expired) {
            self.clients_past.unblurred += 1;
        } else {
            self.clients_past.kept += 1;
        }
        Admission::KeptOnly
    }

    /// Takes `area` px of the blur area left, if that much is.
    fn takes(&mut self, area: u64) -> bool {
        match self.area_left.checked_sub(area) {
            Some(left) => {
                self.area_left = left;
                true
            }
            None => false,
        }
    }

    /// The frontmost window's glasses were admitted: what is left of the area now is what a
    /// stale glass can blur in (whether it is admissible).
    pub(crate) fn front_admitted(&mut self) {
        self.area_after_front = Some(self.area_left);
    }

    /// The area left after the frontmost window's glasses (all of it before they were
    /// admitted).
    pub(crate) fn area_after_front(&self) -> u64 {
        self.area_after_front.unwrap_or(self.area)
    }

    /// `glass` was made and admitted: the output's kept blurs keep it.
    pub(crate) fn made(&mut self, glass: MadeGlass) {
        self.made.push(glass);
    }

    /// The glasses made and admitted in this frame, as the output's kept blurs keep them.
    pub(crate) fn kept_report(&self) -> KeptReport {
        KeptReport {
            glasses: self.made.clone(),
        }
    }

    /// `window`'s glass of these glass ids (its pieces', koke-render's `GlassId`s) was
    /// admitted (to blur, or to draw the blur its output kept of it): the output keeps its
    /// blurs.
    pub(crate) fn blurred(&mut self, window: WindowId, ids: impl IntoIterator<Item = u64>) {
        self.blurred.entry(window).or_default().extend(ids);
    }

    /// A client's glass of these glass ids was admitted: the output keeps its blurs while its
    /// frames admit it.
    pub(crate) fn client_blurred(&mut self, ids: impl IntoIterator<Item = u64>) {
        self.clients_blurred.extend(ids);
    }

    /// The clients' glasses admitted in this frame, taken.
    pub(crate) fn take_clients_blurred(&mut self) -> BTreeSet<u64> {
        std::mem::take(&mut self.clients_blurred)
    }

    /// The clients' glasses past the output's blur area.
    pub(crate) fn clients_past(&self) -> ClientsPast {
        self.clients_past
    }

    /// `window`'s glass admitted blurs `regions` (its pieces', absolute): counted in its area.
    pub(crate) fn blurs_regions(
        &mut self,
        window: WindowId,
        regions: impl IntoIterator<Item = Rectangle<i32, Physical>>,
    ) {
        let client = self.clients.get(&window).copied();
        let counted = self.areas.entry(window).or_default();
        for region in regions {
            counted.glass += area(region);
            if let Some(under) = client.and_then(|c| c.intersection(region)) {
                counted.under += area(under);
            }
        }
    }

    /// A glass made mapped with its window (judgment-log 136) was admitted to blur: counted
    /// ([`Self::mapped_blurs`]).
    pub(crate) fn blurs_mapped(&mut self) {
        self.mapped_blurs += 1;
    }

    /// The glasses made mapped with their windows (fx draws them where it draws the window:
    /// judgment-log 136) that were admitted to blur in this frame.
    pub(crate) fn mapped_blurs(&self) -> u64 {
        self.mapped_blurs
    }

    /// Each window's area of the glasses that blurred in this frame (those with any).
    pub(crate) fn areas(&self) -> Vec<(WindowId, GlassArea)> {
        self.areas
            .iter()
            .filter(|(_, a)| a.glass > 0)
            .map(|(w, a)| (*w, *a))
            .collect()
    }

    /// The glasses admitted in this frame (to blur or to draw their kept blur), by window:
    /// what the output keeps blurs of, which a window's going lets go of.
    pub(crate) fn into_blurred(self) -> BTreeMap<WindowId, BTreeSet<u64>> {
        self.blurred
    }

    /// The output's blur area in this frame (twice its pixels), physical px.
    pub(crate) fn blur_area(&self) -> u64 {
        self.area
    }

    /// The glasses past the blur area in this frame, in the order they were asked.
    pub(crate) fn past_area(&self) -> &[PastArea] {
        &self.past_area
    }

    /// The blur area left, physical px.
    #[cfg(test)]
    pub(crate) fn area_left(&self) -> u64 {
        self.area_left
    }
}
