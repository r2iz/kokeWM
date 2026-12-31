// SPDX-License-Identifier: GPL-3.0-or-later
//! The blur clients ask for behind their surfaces (ADR-040; ext-background-effect and KDE's
//! blur, `protocols::background_effect`), as glasses of an output's frame
//! ([`GlassLie::of_client`]): blurred, kept, budgeted and drawn as the decorations' are.
//!
//! [`client_glasses`] makes them before the frame admits its glasses. Of a surface's region
//! there is left, in whole pixels where its element lies:
//!
//! | Cut away | Why |
//! |---|---|
//! | what lies outside the surface, and outside its window's rounded corners | the blur never shows where the client does not |
//! | what the surface, or one of its tree in front of it, covers opaquely | nothing shows through there |
//! | where the window's decoration has a glass or an opaque fill, if no other surface of the tree lies between | the decoration's blur is there already, or nothing shows through. A glass that leaves the client out is there only while the window is drawn scaled and moved: the client's gives way to it just then ([`GlassLie::gives_way`]) |
//!
//! A surface with nothing left has no glass, nor one that the opaque content of the windows and
//! panels in front hides whole, so that a frame that shows no blur reads nothing of the scene.
//!
//! | The surface | Its glass |
//! |---|---|
//! | the lowest of a window kokeWM decorates | a piece behind all of the decoration's, whose colors lie over the blur and are not in it: it goes wherever the decoration's glasses go (mapped, bent, into the closing window's ghost) |
//! | any other: a popup, a subsurface, a panel, a window without a decoration | [`SceneClientGlasses`], put right behind the element that shows the surface, mapped with it; none while fx bends the window |
//!
//! Where one element shows several surfaces of a window (its corners are rounded, it fades from
//! one content to another), nothing lies between them to blur: only the lowest has a glass.
//! While a user's shader draws the window's plane none of its surfaces has one: the shader may
//! show the desktop there, and only it knows where.
//!
//! A region whose parts lie far apart has a glass for each ([`GlassLie::parts`]), so that what
//! changes between them blurs none again; but that of a decorated window's lowest surface stays
//! one, which bends and closes with the window whole, whatever part of it an output shows.
//!
//! What a client makes the frame do is bounded: of one window or panel, [`MAX_LOOKED_AT`]
//! surfaces are looked at and [`MAX_CLIENT_GLASSES`] glasses made, the lowest of a window and
//! the front ones; of all of them together, [`MAX_LOOKED_AT_IN_ALL`] surfaces.

use std::cell::Cell;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use koke_color::ScanoutEligibility;
use koke_geom::OutputFrame;
use smithay::backend::renderer::ImportAll;
use smithay::backend::renderer::element::{Element as _, Id};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::PopupManager;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale};
use smithay::wayland::compositor::{TraversalAction, with_states, with_surface_tree_downward};

use super::effect::{EffectRenderer, Radii, RoundedArea};
use super::layer::ClientClip;
use super::scene::{OutputElement, PlacedSurface, SceneLayer, SceneSnapshot, SceneWindow};
use super::ui::UiPiece;
use super::ui::aero::{
    AeroElement, AeroFrame, ClientBlur, ClientGlass, GlassDrawn, GlassElement, GlassHolder,
    GlassLie, GlassRegion, MAX_CLIENT_GLASSES, MAX_HOLES, cut, cut_all, largest,
};
use crate::geom_bridge::{point_to_smithay, rect_from_smithay, render_scale_to_smithay};
use crate::protocols::background_effect::{BlurRegion, asks_for_blur, blur_region};
use crate::wm::WindowId;

/// The most rectangles of the content in front that may hide a glass whole, the largest.
const MAX_COVER: usize = 64;

/// The most surfaces of one window or panel (its popups' too) whose regions are looked at.
const MAX_LOOKED_AT: usize = 16;

/// The most of them in one frame, from the front: a client can have any number of windows, and
/// change all their regions at once.
const MAX_LOOKED_AT_IN_ALL: usize = 64;

/// The most glasses of one surface, for the parts of its region: they leave some of their
/// window's to its other surfaces.
const MAX_PARTS: usize = 4;

/// A glass drawn right behind the element that shows a surface.
#[derive(Clone, Debug)]
pub(crate) struct SurfaceGlass {
    /// The surface's plain element.
    surface: Id,
    /// The window whose own tree the surface is of, by its place in the scene.
    window: Option<usize>,
    /// Whether the surface is the lowest of its tree.
    lowest: bool,
    glass: GlassElement,
}

/// The glasses of a frame that go behind single surfaces, front to back.
#[derive(Debug, Default)]
pub(crate) struct SceneClientGlasses(Vec<SurfaceGlass>);

/// The glasses of some surfaces of the scene, before the frame admitted them.
#[derive(Debug)]
pub(crate) struct HeldGlasses {
    pub(crate) holder: GlassHolder,
    /// The scene's window they are admitted right before (the number of windows: after all).
    pub(crate) before: usize,
    glasses: Vec<SurfaceGlass>,
}

/// What a frame draws of a window's decoration, whose glasses its client's lowest goes with.
#[derive(Clone, Debug)]
pub(crate) struct DecorationDrawn {
    /// Where it leaves nothing to blur while its window rests ([`UiPiece::hides`]).
    pub(crate) hides: Vec<Rectangle<i32, Physical>>,
    /// Where it leaves nothing besides while its window is drawn scaled and moved
    /// ([`UiPiece::hides_drawn_whole`]).
    pub(crate) hides_drawn_whole: Vec<Rectangle<i32, Physical>>,
    /// How its glasses are drawn.
    pub(crate) glasses: GlassDrawn,
}

/// The lowest glass of a decorated window's client, which its decoration's pieces take.
#[derive(Clone, Debug)]
pub(crate) enum LowestGlass {
    Made(GlassElement),
    /// None in this frame: it gives way to the decoration's ([`GlassLie::gives_way`]). Where it
    /// lies, for the ghost of its window, should that close now.
    GivesWay(GlassLie),
}

/// What clients asked of a frame, before the frame admitted it ([`client_glasses`]).
#[derive(Debug, Default)]
pub(crate) struct ClientGlasses {
    /// The lowest glass of each decorated window that has one, by its place in the scene.
    pub(crate) lowest: Vec<(usize, LowestGlass)>,
    /// The others, front to back.
    pub(crate) held: Vec<HeldGlasses>,
}

impl HeldGlasses {
    /// The glasses as the frame admits them.
    pub(crate) fn pieces<T>(&self) -> Vec<UiPiece<T>> {
        self.glasses
            .iter()
            .map(|g| UiPiece::Glass(Box::new(g.glass.clone())))
            .collect()
    }
}

impl SceneClientGlasses {
    /// What the frame admitted of each of `held`: its [`HeldGlasses::pieces`] afterwards.
    pub(crate) fn admitted<T>(
        held: impl IntoIterator<Item = (HeldGlasses, Vec<UiPiece<T>>)>,
    ) -> Self {
        let mut admitted = Vec::new();
        for (held, pieces) in held {
            admitted.extend(pieces.into_iter().filter_map(|piece| {
                let UiPiece::Glass(glass) = piece else {
                    return None;
                };
                let of = held.glasses.iter().find(|g| g.glass.id() == glass.id())?;
                Some(SurfaceGlass {
                    glass: *glass,
                    ..of.clone()
                })
            }));
        }
        Self(admitted)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `elements` (surfaces of `scene`, front to back) with each glass right behind the element
    /// that shows its surface. A glass whose surface none of them shows is left out, and one
    /// whose surface an element shows with a lower one (a window's layer, its popups in it).
    pub(super) fn behind<R>(
        &self,
        scene: &SceneSnapshot,
        elements: Vec<OutputElement<R>>,
    ) -> Vec<OutputElement<R>>
    where
        R: EffectRenderer + ImportAll,
        R::TextureId: Clone + 'static,
    {
        if self.0.is_empty() {
            return elements;
        }
        let mut behind: Vec<Vec<&GlassElement>> = vec![Vec::new(); elements.len()];
        for glass in &self.0 {
            let pictures = glass.pictures(scene);
            let own = scene.effects.id(&glass.surface);
            let shown = elements
                .iter()
                .enumerate()
                .rev()
                .find_map(|(at, e)| Some((at, glass.shown_by(e, &own, &pictures)?)));
            if let Some((at, Shown::Lowest)) = shown {
                behind[at].push(&glass.glass);
            }
        }
        elements
            .into_iter()
            .zip(behind)
            .flat_map(|(element, glasses)| {
                std::iter::once(element).chain(glasses.into_iter().map(|glass| {
                    let glass = match glass.drawn().mapped() {
                        Some(_) => glass.named(scene.effects.id(glass.id())),
                        None => glass.clone(),
                    };
                    OutputElement::Ui(AeroElement::Glass(glass).into())
                }))
            })
            .collect()
    }
}

/// How an element shows a surface.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Shown {
    /// Alone, or as the lowest one it shows.
    Lowest,
    /// With a lower one, so that nothing can lie right behind the surface.
    OverAnother,
}

impl SurfaceGlass {
    /// The ids of the elements that show all of the surface's window as one picture: its
    /// layer's, its crossfade's.
    fn pictures(&self, scene: &SceneSnapshot) -> Vec<Id> {
        let window = self.window.and_then(|at| scene.windows.get(at));
        let layer = window.and_then(|w| w.layer.as_ref()).map(|l| &l.id);
        let crossfade = window.and_then(|w| w.crossfade.as_ref()).map(|c| &c.id);
        let ids = [layer, crossfade].into_iter().flatten();
        ids.map(|id| scene.effects.id(id)).collect()
    }

    /// How `element` shows the surface, if it does; `own` is the surface's id while fx draws
    /// it, `pictures` are [`Self::pictures`].
    fn shown_by<R>(&self, element: &OutputElement<R>, own: &Id, pictures: &[Id]) -> Option<Shown>
    where
        R: EffectRenderer + ImportAll,
        R::TextureId: Clone + 'static,
    {
        let how = |lowest| match lowest {
            true => Shown::Lowest,
            false => Shown::OverAnother,
        };
        let together = element.surfaces_shown_instead();
        if together.contains(&self.surface) {
            return Some(how(together.last() == Some(&self.surface)));
        }
        if pictures.contains(element.id()) {
            return Some(how(self.lowest));
        }
        let alone = *element.id() == self.surface
            || element.id() == own
            || matches!(element, OutputElement::Effect(e) if *e.surface.id() == self.surface);
        alone.then_some(Shown::Lowest)
    }
}

/// The glasses of what the clients on `out` asked to be blurred, as `frame` blurs it (none if
/// it does not: [`AeroFrame::client_blur`]). `decoration` tells what it draws of the decoration of
/// a scene's window, `None` for one it draws no decoration of.
pub(crate) fn client_glasses(
    scene: &SceneSnapshot,
    out: &OutputFrame,
    frame: &AeroFrame,
    decoration: impl Fn(usize) -> Option<DecorationDrawn>,
) -> ClientGlasses {
    let mut made = ClientGlasses::default();
    let Some(blur) = frame.client_blur() else {
        return made;
    };
    let mut asking = scene
        .ime_popups
        .iter()
        .map(|tree| asks(&tree.surface))
        .chain(
            scene
                .layers
                .iter()
                .map(|l| asks_with_popups(l.surface.wl_surface())),
        )
        .chain(scene.windows.iter().map(|w| {
            w.window
                .toplevel()
                .is_some_and(|t| asks_with_popups(t.wl_surface()))
        }))
        .filter(|asks| *asks)
        .count();
    if asking == 0 {
        return made;
    }
    let mut walk = Walk {
        out,
        frame,
        blur,
        cover: Vec::new(),
        looked_at: Cell::new(MAX_LOOKED_AT_IN_ALL),
    };
    let mut number = 0;
    let mut holds = |held: &mut Vec<HeldGlasses>,
                     holder: fn(usize) -> GlassHolder,
                     before: usize,
                     glasses: Vec<SurfaceGlass>| {
        if !glasses.is_empty() {
            held.push(HeldGlasses {
                holder: holder(number),
                before,
                glasses,
            });
            number += 1;
        }
    };
    let (front, all) = (
        scene.fullscreen.min(scene.windows.len()),
        scene.windows.len(),
    );
    for layer in SceneLayer::FRONT_TO_BACK {
        // Nothing left to blur: what the rest covers matters no more.
        if asking == 0 {
            break;
        }
        match layer {
            SceneLayer::Lock if scene.lock.is_some() => break,
            SceneLayer::Overview if overview_hides_behind(scene) => break,
            SceneLayer::ImePopup => {
                for tree in &scene.ime_popups {
                    let Ok(origin) = out.snap(tree.loc) else {
                        continue;
                    };
                    let origin = point_to_smithay(origin);
                    let ime = Tree::at_rest(&tree.surface, origin, 1.0);
                    let glasses = walk.surfaces(&ime, &mut Share::default());
                    asking -= usize::from(asks(&tree.surface));
                    holds(&mut made.held, GlassHolder::Over, 0, glasses);
                    walk.covers_tree(&tree.surface, origin, 1.0);
                }
            }
            SceneLayer::Overlay | SceneLayer::Top | SceneLayer::Bottom | SceneLayer::Background => {
                let before = match layer {
                    SceneLayer::Overlay => 0,
                    SceneLayer::Top => front,
                    _ => all,
                };
                for panel in scene.layers.iter().filter(|l| l.layer == layer) {
                    let Ok(origin) = out.snap(panel.loc) else {
                        continue;
                    };
                    let origin = point_to_smithay(origin);
                    let root = panel.surface.wl_surface();
                    let alpha = panel.alpha as f32;
                    let mut share = Share::default();
                    let own = Tree::at_rest(root, origin, alpha);
                    let mut glasses =
                        walk.popups(root, origin, Point::default(), alpha, &mut share);
                    glasses.extend(walk.surfaces(&own, &mut share));
                    asking -= usize::from(asks_with_popups(root));
                    holds(&mut made.held, GlassHolder::Over, before, glasses);
                    walk.covers_tree(root, origin, alpha);
                }
            }
            SceneLayer::Fullscreen | SceneLayer::Windows => {
                let shown = if layer == SceneLayer::Fullscreen {
                    0..front
                } else {
                    front..all
                };
                for at in shown {
                    let w = &scene.windows[at];
                    let glasses = walk.window(w, at, decoration(at));
                    asking -= usize::from(
                        w.window
                            .toplevel()
                            .is_some_and(|t| asks_with_popups(t.wl_surface())),
                    );
                    let holder = match glasses.decorated {
                        true => GlassHolder::Over,
                        false => GlassHolder::Bare,
                    };
                    made.lowest.extend(glasses.lowest.map(|glass| (at, glass)));
                    holds(&mut made.held, holder, at, glasses.others);
                    if asking > 0 {
                        walk.covers(w.surely_covered(out));
                    }
                }
            }
            _ => {}
        }
    }
    made
}

/// Whether the scene's overview mode, if one shows, hides the windows behind it.
fn overview_hides_behind(scene: &SceneSnapshot) -> bool {
    scene.overview.as_ref().is_some_and(|o| o.hides_behind())
        || scene
            .cube
            .as_ref()
            .is_some_and(|c| c.background.color.a() >= 1.0)
        || scene.declared.as_ref().is_some_and(|d| d.hides_behind())
}

/// Whether a surface of the tree of `root` asks for a blur.
fn asks(root: &WlSurface) -> bool {
    let mut asks = false;
    with_surface_tree_downward(
        root,
        (),
        |_, states, ()| {
            asks = asks_for_blur(states);
            match asks {
                true => TraversalAction::Break,
                false => TraversalAction::DoChildren(()),
            }
        },
        |_, _, ()| {},
        |_, _, ()| true,
    );
    asks
}

fn asks_with_popups(root: &WlSurface) -> bool {
    asks(root) || PopupManager::popups_for_surface(root).any(|(popup, _)| asks(popup.wl_surface()))
}

/// A surface tree whose blur regions are looked for.
struct Tree<'a> {
    root: &'a WlSurface,
    /// Where the root's (0, 0) goes.
    origin: Point<i32, Physical>,
    /// What its surfaces are drawn at where they lie.
    alpha: f32,
    /// The root's window geometry: all of a surface that shadows surround.
    geometry: Option<Rectangle<i32, Physical>>,
    /// The rounded corners its window's surfaces are drawn through.
    clip: Option<ClientClip>,
    /// How its glasses are drawn; `None`: none is.
    drawn: Option<GlassDrawn>,
    window: Option<usize>,
    /// The window whose decoration's pieces take the lowest surface's glass, and that decoration.
    decoration: Option<(WindowId, DecorationDrawn)>,
}

impl<'a> Tree<'a> {
    fn at_rest(root: &'a WlSurface, origin: Point<i32, Physical>, alpha: f32) -> Self {
        Self {
            root,
            origin,
            alpha,
            geometry: None,
            clip: None,
            drawn: Some(GlassDrawn::Lying),
            window: None,
            decoration: None,
        }
    }
}

/// What of one window's or panel's surfaces the frame still looks at ([`MAX_LOOKED_AT`],
/// [`MAX_CLIENT_GLASSES`]).
struct Share {
    looked_at: usize,
    glasses: usize,
}

impl Default for Share {
    fn default() -> Self {
        Self {
            looked_at: MAX_LOOKED_AT,
            glasses: MAX_CLIENT_GLASSES,
        }
    }
}

/// A window's glasses, front to back.
struct WindowGlasses {
    decorated: bool,
    others: Vec<SurfaceGlass>,
    /// The one its decoration's pieces take.
    lowest: Option<LowestGlass>,
}

/// The walk over a frame's surfaces, front to back.
struct Walk<'a> {
    out: &'a OutputFrame,
    frame: &'a AeroFrame,
    blur: ClientBlur,
    /// What the windows and panels so far surely cover.
    cover: Vec<Rectangle<i32, Physical>>,
    /// How many surfaces it still looks at ([`MAX_LOOKED_AT_IN_ALL`]).
    looked_at: Cell<usize>,
}

impl Walk<'_> {
    fn scale(&self) -> Scale<f64> {
        render_scale_to_smithay(self.out.scale())
    }

    /// Another surface of `share` is looked at, if it may be.
    fn look(&self, share: &mut Share) -> Option<()> {
        share.glasses.checked_sub(1)?;
        let own = share.looked_at.checked_sub(1)?;
        let in_all = self.looked_at.get().checked_sub(1)?;
        share.looked_at = own;
        self.looked_at.set(in_all);
        Some(())
    }

    fn placed(&self, root: &WlSurface, origin: Point<i32, Physical>) -> Vec<PlacedSurface> {
        PlacedSurface::of_tree(root, origin, self.scale(), &|_, _| {
            ScanoutEligibility::Eligible
        })
    }

    /// The glasses of window `w`, the scene's `at`th: its popups', where they lie, then those
    /// of its own tree. `decoration`: see [`client_glasses`].
    fn window(
        &self,
        w: &SceneWindow,
        at: usize,
        decoration: Option<DecorationDrawn>,
    ) -> WindowGlasses {
        let of = w.decoration.as_ref().map(|d| d.ui.window);
        let with_the_decorations = decoration.as_ref().map(|d| d.glasses.clone());
        let decoration = of.zip(decoration);
        let mut made = WindowGlasses {
            decorated: decoration.is_some(),
            others: Vec::new(),
            lowest: None,
        };
        let (Some(toplevel), Ok(origin)) = (w.window.toplevel(), w.tree_origin(self.out)) else {
            return made;
        };
        let root = toplevel.wl_surface();
        let decorated = decoration.is_some();
        let drawn = match with_the_decorations {
            _ if w.shaded_on_a_plane() || w.shaded_crossfade() => None,
            Some(drawn) => Some(drawn),
            None if w.visual.is_none() => Some(GlassDrawn::Lying),
            None => w.glass_map(self.out).map(GlassDrawn::Mapped),
        };
        let tree = Tree {
            geometry: w.client_geometry(origin, self.out.scale()),
            clip: w
                .client_clip(origin, self.out.scale())
                .filter(|clip| clip.radii != Radii::SQUARE),
            drawn,
            window: Some(at),
            decoration,
            ..Tree::at_rest(root, origin, 1.0)
        };
        let placed = match asks(root) {
            true => self.placed(root, origin),
            false => Vec::new(),
        };
        let mut share = Share::default();
        let lowest = placed.len().saturating_sub(1);
        let mut own = Vec::new();
        if decorated {
            // Admitted with the decoration's, apart from the others.
            made.lowest = self.lowest_glass(&tree, &placed, &mut Share::default());
        } else if !placed.is_empty() {
            own = self.surface(&tree, &placed, lowest, &mut share);
        }
        // On a mesh the popups bend with the window, in its picture, but where its corners are
        // rounded: there they stay as they are.
        let square = w.client_radii() == Radii::SQUARE;
        let popups = match &w.visual {
            Some(v) if square && (v.mesh.is_some() || v.squeeze.is_some()) => 0.0,
            Some(v) => v.in_place as f32,
            None => 1.0,
        };
        made.others = self.popups(root, origin, w.window.geometry().loc, popups, &mut share);
        let one_picture = tree.clip.is_some() || w.crossfade.is_some();
        // Through a mask only the decoration's pieces take a glass.
        let masked = matches!(tree.drawn, Some(GlassDrawn::Masked(_)));
        if !masked && !one_picture {
            let others = self.of_placed(&tree, &placed, 0..lowest, &mut share);
            made.others.extend(others);
        }
        made.others.extend(own);
        made
    }

    /// The glasses of the popups of `parent` (its tree's origin at `origin`, its window
    /// geometry's corner at `corner` in it), placed as the scene draws them.
    fn popups(
        &self,
        parent: &WlSurface,
        origin: Point<i32, Physical>,
        corner: Point<i32, Logical>,
        alpha: f32,
        share: &mut Share,
    ) -> Vec<SurfaceGlass> {
        if alpha <= 0.0 {
            return Vec::new();
        }
        let scale = self.scale();
        PopupManager::popups_for_surface(parent)
            .flat_map(|(popup, offset)| {
                let geometry = popup.geometry();
                let offset: Point<i32, Physical> =
                    (corner + offset - geometry.loc).to_physical_precise_round(scale);
                let origin = origin + offset;
                let tree = Tree {
                    geometry: Some(on_pixels(geometry, origin.to_f64(), scale)),
                    ..Tree::at_rest(popup.wl_surface(), origin, alpha)
                };
                self.surfaces(&tree, share)
            })
            .collect()
    }

    /// The glasses of the surfaces of `tree`, front to back.
    fn surfaces(&self, tree: &Tree<'_>, share: &mut Share) -> Vec<SurfaceGlass> {
        if !asks(tree.root) {
            return Vec::new();
        }
        let placed = self.placed(tree.root, tree.origin);
        self.of_placed(tree, &placed, 0..placed.len(), share)
            .collect()
    }

    /// The glasses of the surfaces `which` of `tree`, whose surfaces are `placed` front to back.
    fn of_placed(
        &self,
        tree: &Tree<'_>,
        placed: &[PlacedSurface],
        which: Range<usize>,
        share: &mut Share,
    ) -> impl Iterator<Item = SurfaceGlass> {
        which.flat_map(|at| self.surface(tree, placed, at, share))
    }

    /// The glasses of the `at`th surface of `tree`, whose surfaces are `placed` front to back:
    /// one for each part of its region.
    fn surface(
        &self,
        tree: &Tree<'_>,
        placed: &[PlacedSurface],
        at: usize,
        share: &mut Share,
    ) -> Vec<SurfaceGlass> {
        let Some(drawn) = &tree.drawn else {
            return Vec::new();
        };
        let glasses = self.lies(tree, placed, at, share).into_iter();
        let glasses = glasses.filter_map(|(lie, id)| {
            Some(SurfaceGlass {
                surface: Id::from_wayland_resource(&placed[at].surface),
                window: tree.window,
                lowest: at + 1 == placed.len(),
                glass: self.glass(&lie, id, drawn)?,
            })
        });
        let glasses: Vec<_> = glasses.collect();
        share.glasses -= glasses.len();
        glasses
    }

    /// The glass of the lowest surface of `tree`, a decorated window's.
    fn lowest_glass(
        &self,
        tree: &Tree<'_>,
        placed: &[PlacedSurface],
        share: &mut Share,
    ) -> Option<LowestGlass> {
        let drawn = tree.drawn.as_ref()?;
        let lowest = placed.len().checked_sub(1)?;
        let (lie, id) = self.lies(tree, placed, lowest, share).pop()?;
        match lie.gives_way(drawn) {
            true => Some(LowestGlass::GivesWay(lie)),
            false => self.glass(&lie, id, drawn).map(LowestGlass::Made),
        }
    }

    /// The glass that lies at `lie`, drawn as `drawn` says; `None` where nothing of it would show.
    fn glass(&self, lie: &GlassLie, id: Id, drawn: &GlassDrawn) -> Option<GlassElement> {
        let glass = lie.glass(drawn, &[], self.frame, || id)?;
        let masked = matches!(drawn, GlassDrawn::Masked(_));
        let seen = || !cut(glass.shown().collect(), self.cover.iter().copied()).is_empty();
        (masked || seen()).then_some(glass)
    }

    /// Where the glasses of the `at`th surface of `tree` lie, whose surfaces are `placed` front to
    /// back, and their elements' ids: one for each part of its region.
    fn lies(
        &self,
        tree: &Tree<'_>,
        placed: &[PlacedSurface],
        at: usize,
        share: &mut Share,
    ) -> Vec<(GlassLie, Id)> {
        let shown = &placed[at];
        let alpha = tree.alpha * shown.alpha;
        if alpha <= 0.0 || !with_states(&shown.surface, asks_for_blur) {
            return Vec::new();
        }
        let region = self
            .look(share)
            .and_then(|()| self.region(tree, placed, at));
        let shape = tree.clip.unwrap_or(ClientClip {
            rect: shown.geometry,
            radii: Radii::SQUARE,
        });
        let (Some(region), Ok(rect)) = (region, rect_from_smithay(shape.rect)) else {
            return Vec::new();
        };
        let lowest = at + 1 == placed.len();
        let name = GlassName::of(&shown.surface);
        let decoration = tree.decoration.as_ref().filter(|_| lowest);
        let window = decoration.map(|(window, _)| *window);
        let whole = GlassLie::of_client(ClientGlass {
            surface: name.number,
            window,
            shape: RoundedArea {
                rect: rect.to_f64(),
                radii: shape.radii,
            },
            region,
            radius: self.blur.radius * self.out.scale().as_f64(),
            saturation: self.blur.saturation,
            alpha,
        });
        let most = match window {
            Some(_) => 1,
            None => share.glasses.min(MAX_PARTS),
        };
        whole.parts(most).into_iter().zip(name.ids).collect()
    }

    /// What is left of the region the `at`th surface of `tree` asks for, whose surfaces are
    /// `placed` front to back.
    fn region(&self, tree: &Tree<'_>, placed: &[PlacedSurface], at: usize) -> Option<GlassRegion> {
        let shown = &placed[at];
        let asked = with_states(&shown.surface, blur_region)?;
        let bounds = match &tree.clip {
            Some(clip) => shown.geometry.intersection(clip.rect)?,
            None => shown.geometry,
        };
        let asked = match asked {
            BlurRegion::Whole => {
                let whole = tree.geometry.filter(|_| shown.surface == *tree.root);
                vec![whole.unwrap_or(shown.geometry)]
            }
            BlurRegion::Rects(rects) => rects
                .iter()
                .map(|r| on_pixels(*r, shown.at, self.scale()))
                .collect(),
        };
        let asked = asked.into_iter().filter_map(|r| r.intersection(bounds));
        let opaque = placed[..=at].iter().flat_map(|p| self.opaque(p));
        let mut over = largest(opaque, MAX_HOLES);
        let mut region = cut(asked.collect(), over.iter().copied());
        let mut gives_way = Vec::new();
        if let Some((_, decoration)) = &tree.decoration {
            let below = largest(placed[at + 1..].iter().map(|p| p.geometry), MAX_HOLES);
            // Where the decoration is right under the surface.
            let next_below = |hidden: &[Rectangle<i32, Physical>]| {
                let hidden = hidden.iter().copied().filter(|r| r.overlaps(bounds));
                let next_below = cut(hidden.collect(), below.iter().copied());
                (next_below.len() <= MAX_HOLES).then_some(next_below)
            };
            let hidden = next_below(&decoration.hides)?;
            region = cut_all(region, &hidden)?;
            over.extend(hidden);
            gives_way = next_below(&decoration.hides_drawn_whole).unwrap_or(vec![bounds]);
        }
        let region = GlassRegion::new(region)?;
        Some(region.beside(over).giving_way(gives_way))
    }

    /// What `placed` says of itself that it is opaque, on the pixels a blur region of the same
    /// rectangles goes to: it leaves nothing of that one. (`PlacedSurface::opaque` gives up a
    /// pixel at such an edge that fractional scales cover in part.)
    fn opaque(&self, placed: &PlacedSurface) -> Vec<Rectangle<i32, Physical>> {
        if placed.alpha < 1.0 {
            return Vec::new();
        }
        with_renderer_surface_state(&placed.surface, |state| {
            let opaque = state.opaque_regions().unwrap_or_default().iter();
            opaque
                .map(|r| on_pixels(*r, placed.at, self.scale()))
                .collect()
        })
        .unwrap_or_default()
    }

    /// `rects` lie in front of what the walk comes to next, opaque.
    fn covers(&mut self, rects: impl IntoIterator<Item = Rectangle<i32, Physical>>) {
        let cover = std::mem::take(&mut self.cover);
        self.cover = largest(cover.into_iter().chain(rects), MAX_COVER);
    }

    /// The tree of `root` lies in front of what the walk comes to next.
    fn covers_tree(&mut self, root: &WlSurface, origin: Point<i32, Physical>, alpha: f32) {
        if alpha >= 1.0 {
            let placed = self.placed(root, origin);
            self.covers(placed.into_iter().flat_map(|p| p.opaque));
        }
    }
}

/// `rect` of a surface whose (0, 0) goes to `at`, each edge on the pixel its element's edges
/// round to (rectangles that meet still do).
fn on_pixels(
    rect: Rectangle<i32, Logical>,
    at: Point<f64, Physical>,
    scale: Scale<f64>,
) -> Rectangle<i32, Physical> {
    // A client's rectangle reaches as far as the coordinates go: its size must fit them too.
    let within = |v: f64| v.clamp(-f64::from(1 << 29), f64::from(1 << 29));
    let corner = |p: Point<f64, Logical>| {
        let p = p.to_physical(scale) + at;
        Point::from((within(p.x), within(p.y))).to_i32_round()
    };
    let edges = rect.to_f64();
    Rectangle::from_extremities(corner(edges.loc), corner(edges.loc + edges.size))
}

/// What names a surface's glasses while the surface lives: its number (the renderer keeps its
/// blurs by it) and their elements' ids, by the part of its region each is of.
#[derive(Clone, Debug)]
struct GlassName {
    number: u64,
    ids: [Id; MAX_PARTS],
}

impl GlassName {
    fn of(surface: &WlSurface) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        with_states(surface, |states| {
            states
                .data_map
                .get_or_insert_threadsafe(|| Self {
                    number: NEXT.fetch_add(1, Ordering::Relaxed),
                    ids: std::array::from_fn(|_| Id::new()),
                })
                .clone()
        })
    }
}
