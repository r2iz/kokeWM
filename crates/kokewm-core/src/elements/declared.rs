// SPDX-License-Identifier: GPL-3.0-or-later
//! The elements of a declared overview mode on its output (O2; m7-plan 4.6 "描き"): its
//! nodes nearest first (the scene draws them far to near: a painter's algorithm, no depth
//! buffer), then the scene's sky if it has one, and its background over the whole output.
//!
//! | A node's path | What it draws, each part through the node's map and cut at its clip |
//! |---|---|
//! | thumbnails (Expo, Switcher) | its windows from their pictures ([`picture_plane`]: any homography, the part within the clip sampling the part of the picture it shows): a thumbnail, or a large card's window's own layer ([`NodePicture`]); then the output's bottom and background panels when it shows them |
//! | a face (Cube) | the cube's face ([`face_elements`]): its live windows, the panels when it shows them, and black |
//!
//! Every part is tinted by the node (premultiplied; a window of a GROUP node also by its alpha in
//! place, K6) and named in the node's own namespace of the overview's
//! ([`EffectNamespace::overview`]). The windows in place are fx's (`fx::InPlace`), not the
//! scene's. A decorated window's thumbnail carries its decoration (its
//! card's pieces, `app::ui::paint::cards`; judgment-log 142). A face uses the same pieces
//! in a full-resolution window layer.
//!
//! A WINDOW node's card drawn large shows its window's own layer (raw, or decorated with its
//! card's pieces) instead of the half-size thumbnail copied from it (K4', judgment-log
//! 142.6): sampling the layer about 1:1, its contents filling its top-left (`app::thumbnails`
//! chooses which).

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use koke_color::SurfaceDecode;
use koke_geom::{GlobalLogical, Homography, OutputFrame, OutputPhysical, Point, Rect};
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::{ImportAll, Texture as _};
use smithay::desktop::Window;

use super::color::{SceneColor, adapt_key};
use super::commit::commit_of;
use super::cube::{Face, face_elements};
use super::effect::{EffectRenderer, ShapePlace};
use super::folded::SceneFold;
use super::overview::{Pictured, Placed, backdrop_element, picture_map, picture_plane};
use super::scene::{
    EffectNamespace, OutputElement, SceneCover, SceneDecoration, SceneElements, SceneSnapshot,
    SceneThumbnail, SceneWindow,
};
use super::sky::SkyElement;
use super::withheld::blacked_out;
use crate::capture::Names;

/// What a declared overview mode draws on its output (O2): its nodes over its background.
#[derive(Debug)]
pub(crate) struct SceneDeclared {
    /// Over the whole output, behind the nodes; `None`: the scene shows through.
    pub(crate) background: Option<SceneCover>,
    /// Nearest first.
    pub(crate) nodes: Vec<SceneNode>,
}

impl SceneDeclared {
    /// Whether it draws anything over the scene behind it: a node or a background (a mode of
    /// the windows in place alone draws nothing: fx's windows in place do; J-6773).
    pub(crate) fn draws_in_front(&self) -> bool {
        self.background.is_some() || !self.nodes.is_empty()
    }

    /// Whether nothing behind it shows: its background is opaque.
    pub(crate) fn hides_behind(&self) -> bool {
        self.background
            .as_ref()
            .is_some_and(|cover| cover.color.a() >= 1.0)
    }
}

/// One node of a declared mode's frame as its output draws it.
#[derive(Debug)]
pub(crate) struct SceneNode {
    /// The overview's namespace its elements are named in ([`EffectNamespace::overview`]).
    pub(crate) part: usize,
    /// Its clip onto the output, of the output's physical space.
    pub(crate) map: Homography<OutputPhysical, OutputPhysical>,
    /// What it shows of the output's physical space, before the map.
    pub(crate) clip: Rect<f64, OutputPhysical>,
    /// Multiplies its premultiplied colors channel by channel: a brightness `b` at an alpha
    /// `a` is `[b·a, b·a, b·a, a]`.
    pub(crate) tint: [f32; 4],
    pub(crate) content: NodeContent,
}

/// What a node draws (by its draw path).
#[derive(Debug)]
pub(crate) enum NodeContent {
    /// Windows from their pictures (the expo's and the switcher's paths), front to back,
    /// over the output's bottom and background panels if `panels`. A `card` node is a WINDOW
    /// node (its item's window alone): drawn large, it shows the window's own layer (K4').
    Thumbnails {
        windows: Vec<SceneNodeWindow>,
        panels: bool,
        card: bool,
    },
    /// A face (the cube's path): its live windows front to back, the panels if `panels`, and
    /// black (its element keeps `fill`); bent as `fold` has it, in place of the node's map.
    Face {
        windows: Vec<SceneWindow>,
        panels: bool,
        fill: Id,
        fold: Option<SceneFold>,
    },
}

/// A window a node draws from its picture, where it rests.
#[derive(Debug)]
pub(crate) struct SceneNodeWindow {
    pub(crate) window: Window,
    /// Names its picture's element across frames (in the node's namespace); a card's
    /// choice of picture is kept by it too (`app::thumbnails`).
    pub(crate) id: Id,
    /// Where the top-left corner of its geometry rests (as [`SceneWindow::loc`]).
    pub(crate) loc: Point<f64, GlobalLogical>,
    /// The window's desktop turn on the group's path, before the node's map.
    pub(crate) projection: Option<Homography<GlobalLogical, GlobalLogical>>,
    /// The decoration kokeWM draws around its geometry, if it decorates the window: its
    /// thumbnail shows it (`app::ui::paint::cards`; judgment-log 142).
    pub(crate) decoration: Option<SceneDecoration>,
    /// Its picture, once the frame's preparation resolved it; not drawn otherwise.
    pub(crate) picture: Option<NodePicture>,
    /// Multiplies its node's tint: a GROUP node's window at its alpha in place (K6 of
    /// judgment-log 142: a veil leaves no dark shape where a window is lifted), 1 on a card.
    pub(crate) alpha: f32,
    /// It is a card of a window the mode hides or dims in place once the card has a picture
    /// (K6's picture gate), and it has none yet: its picture takes the frame's first turns
    /// (`app::thumbnails`; once it has one, it takes its turns as the others do).
    pub(crate) hides_in_place: bool,
}

/// What a node draws of a window (K4', judgment-log 142.6).
#[derive(Clone, Debug)]
pub(crate) enum NodePicture {
    /// Its thumbnail: its layer copied at half size with mips.
    Thumbnail(SceneThumbnail),
    /// A large card's window's own layer.
    Layer(SceneCardLayer),
}

impl NodePicture {
    /// Its thumbnail, if it is one.
    pub(crate) fn thumbnail(&self) -> Option<&SceneThumbnail> {
        match self {
            Self::Thumbnail(thumbnail) => Some(thumbnail),
            Self::Layer(_) => None,
        }
    }

    /// The names of what it shows.
    pub(crate) fn names(&self) -> &[Arc<Names>] {
        match self {
            Self::Thumbnail(thumbnail) => &thumbnail.names,
            Self::Layer(layer) => &layer.names,
        }
    }
}

/// A window's layer (raw, or decorated with its card's pieces) as a large card draws it: its
/// texture, the part of it its contents fill, where it rests and what it shows.
#[derive(Clone, Debug)]
pub(crate) struct SceneCardLayer {
    /// The layer's texture, of the renderer that draws the scene (its `TextureId`; another
    /// renderer's is not drawn).
    pub(crate) texture: Rc<dyn Any>,
    /// The part of the texture its contents fill, from its top-left corner (physical px:
    /// the layer's own pixels).
    pub(crate) contents: (i32, i32),
    /// Where it rests on the desktop (as a thumbnail's rest: its window's frame rectangle
    /// with a decorated layer's band on it).
    pub(crate) rest: Rect<f64, GlobalLogical>,
    /// Changes whenever what it shows changes (and differs from a thumbnail's count of the
    /// same revision).
    pub(crate) revision: u64,
    /// The decodes of the surfaces it shows: what its adaptation is made from.
    pub(crate) decodes: Vec<SurfaceDecode>,
    /// The names of what it shows ([`SceneThumbnail::names`]).
    pub(crate) names: Vec<Arc<Names>>,
}

/// The elements of `declared` on `out` (whose namespace is `effects`), front to back: see
/// the module documentation. The panels come from `scene`; the surfaces are drawn in `color`.
pub(crate) fn declared_elements<R>(
    r: &mut R,
    declared: &SceneDeclared,
    scene: &SceneSnapshot,
    out: &OutputFrame,
    effects: EffectNamespace,
    color: &SceneColor,
) -> SceneElements<R>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let mut drawn = SceneElements {
        elements: Vec::new(),
        unplaced: Vec::new(),
    };
    for node in &declared.nodes {
        let ns = effects.overview(node.part);
        let place = ShapePlace {
            map: node.map,
            clip: Some(node.clip),
        };
        let face = Face {
            place,
            tint: node.tint,
            windows: &[],
            panels: false,
            fill: None,
            fold: None,
        };
        let face = match &node.content {
            NodeContent::Thumbnails {
                windows, panels, ..
            } => {
                for w in windows {
                    let picture = Vec::from_iter(node_picture(r, node, w, out, ns, color));
                    (drawn.elements).extend(if color.withheld.hides_window(&w.window) {
                        blacked_out(picture, None, out, ns)
                    } else {
                        picture
                    });
                }
                if !panels {
                    continue;
                }
                Face {
                    panels: true,
                    ..face
                }
            }
            NodeContent::Face {
                windows,
                panels,
                fill,
                fold,
            } => Face {
                windows,
                panels: *panels,
                fill: Some(fill),
                fold: fold.as_ref(),
                ..face
            },
        };
        let parts = face_elements(r, &face, scene, out, ns, color);
        drawn.elements.extend(parts.elements);
        drawn.unplaced.extend(parts.unplaced);
    }
    let sky = scene.sky.as_ref().and_then(|sky| SkyElement::new(sky, out));
    drawn.elements.extend(sky.map(OutputElement::Sky));
    if let Some(cover) = &declared.background {
        drawn.elements.push(backdrop_element(cover, out));
    }
    drawn
}

/// The element of window `w`'s picture on `node` (in namespace `ns`), if it is drawn: its
/// thumbnail, or a large card's window's layer.
fn node_picture<R>(
    r: &mut R,
    node: &SceneNode,
    w: &SceneNodeWindow,
    out: &OutputFrame,
    ns: EffectNamespace,
    color: &SceneColor,
) -> Option<OutputElement<R>>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let (texture, contents, rest, revision, decodes, kind) = match w.picture.as_ref()? {
        NodePicture::Thumbnail(thumbnail) => {
            // A thumbnail is stretched over its size class: all of its texture.
            let texture = r.thumbnail_texture(thumbnail.key)?;
            let size = (f64::from(texture.width()), f64::from(texture.height()));
            let (rest, revision) = (thumbnail.rest, thumbnail.revision);
            (texture, size, rest, revision, &thumbnail.decodes, 0u8)
        }
        NodePicture::Layer(layer) => {
            // A layer fills its top-left `contents` (D10 (a)).
            let texture = layer.texture.downcast_ref::<R::TextureId>()?.clone();
            let size = (f64::from(layer.contents.0), f64::from(layer.contents.1));
            (
                texture,
                size,
                layer.rest,
                layer.revision,
                &layer.decodes,
                1u8,
            )
        }
    };
    let adapt = color.adapt_of(decodes);
    // At its alpha in place too (K6, D7: a window a step lifts off or puts back under a still
    // veil changes nothing else).
    let tint = node.tint.map(|channel| channel * w.alpha);
    let transform = picture_map(out, w.projection.as_ref(), node.map);
    // Where it rests too: cut at the clip, a move may change what it samples alone; and
    // which picture it is (D10 (b)).
    let commit = commit_of(&(
        kind,
        revision,
        rest,
        transform,
        node.clip,
        tint,
        adapt.as_ref().map(adapt_key),
    ));
    let pictured = Pictured {
        texture,
        contents,
        rest,
        decodes,
    };
    let placed = Placed {
        transform,
        clip: w.projection.is_none().then_some(node.clip),
        tint,
    };
    let mut plane = picture_plane(&pictured, &placed, ns.id(&w.id), commit, out, color)?;
    if w.projection.is_some() {
        plane.clip_to(ShapePlace {
            map: node.map,
            clip: Some(node.clip),
        });
    }
    Some(OutputElement::Picture(plane))
}
