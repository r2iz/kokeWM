// SPDX-License-Identifier: GPL-3.0-or-later
//! The input method's popup surfaces (m2-plan 4.8, I3, I6): each is placed by the cursor
//! rectangle of the text input the input method is active for (`ime::placement`, on the
//! outputs' usable areas), and told where that cursor is in its own coordinates. A popup
//! shows only while the input method is active for a text input of a shown window (or of a
//! layer surface) and its surface has a buffer.
//!
//! A popup that shows is on the outputs its surface overlaps (wl_surface.enter and leave)
//! and draws at the scale and transform of the output it is placed on, which paces its frame
//! callbacks (`app::frame_callbacks`). Input popups get no configure: one without a buffer
//! yet is told the scale of the output with the text cursor, so that its first buffer is
//! drawn at it. The outputs draw the popups above every panel (`SceneLayer::ImePopup`), and
//! the pointer there goes to the input method's client (fcitx5 takes clicks on its
//! candidates), while the keyboard stays where it is. A popup that shows, moves or hides
//! under a pointer that does not move takes it or gives it back as soon as Smithay's seat
//! lets the pointer be moved (`State::mark_pointer_stale`): at the end of the request that
//! made it, or of the input event.
//!
//! A popup follows its text cursor: it is placed again after the relay's events (the cursor
//! rectangle), its own commits and those of the text input's surface, any change of the
//! windows (`State::redraw_scene`: a window moved, hidden, shown) and of the outputs.

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_resource::census::Tracked;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::WindowSurfaceType;
use smithay::desktop::utils::{under_from_surface_tree, with_surfaces_surface_tree};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::super::State;
use super::super::census_keys::IME_POPUPS;
use super::super::outputs::Outputs;
use super::super::pointer_surfaces::TreePlace;
use super::super::preferred_scale::tell_tree;
use crate::app::focus::{FocusTarget, Hit};
use crate::elements::scene::SceneSurface;
use crate::geom_bridge::{global_point_f64_to_smithay, global_point_from_smithay};
use crate::ime::placement::{PopupArea, PopupPlacement, cursor_area, place_ime_popup};
use crate::ime::relay::{InputMethodId, PopupAnchor};
use crate::input::OutputId;
use crate::protocols::input_method_v2::{InputPopup, InputPopupId};
use crate::wm::Desk;

/// The popup surfaces of the seat's input method.
#[derive(Default)]
pub(super) struct InputPopups(Vec<ImePopup>);

struct ImePopup {
    input_method: InputMethodId,
    popup: InputPopup,
    /// Where it shows, while it does.
    placement: Option<PopupPlacement<OutputId>>,
    /// The text input rectangle it was last told, as `[x, y, width, height]`.
    told: Option<[i32; 4]>,
    _tracked: Tracked,
}

impl State {
    /// Input method `input_method` made `popup`.
    pub(super) fn add_input_popup(&mut self, input_method: InputMethodId, popup: InputPopup) {
        self.ime.popups.0.push(ImePopup {
            input_method,
            popup,
            placement: None,
            told: None,
            _tracked: self.census.track(IME_POPUPS),
        });
        self.place_input_popups();
    }

    /// Popup surface `id` is gone (its wl_surface may take the role again).
    pub(super) fn remove_input_popup(&mut self, id: InputPopupId) {
        self.forget_input_popups(|entry| entry.popup.id() == id);
    }

    /// Input method `input_method` is gone, and its popups with it.
    pub(super) fn forget_input_popups_of(&mut self, input_method: InputMethodId) {
        self.forget_input_popups(|entry| entry.input_method == input_method);
    }

    /// Forgets the popups that `gone` picks: their surfaces leave every output, and the
    /// outputs draw again without those that showed.
    fn forget_input_popups(&mut self, gone: impl Fn(&ImePopup) -> bool) {
        let (forgotten, kept): (Vec<ImePopup>, Vec<ImePopup>) =
            std::mem::take(&mut self.ime.popups.0)
                .into_iter()
                .partition(|entry| gone(entry));
        self.ime.popups.0 = kept;
        for entry in &forgotten {
            if entry.popup.surface().is_alive() {
                show_on(&self.outputs, entry.popup.surface(), None);
            }
        }
        if forgotten.iter().any(|entry| entry.placement.is_some()) {
            self.redraw_moved();
            self.mark_pointer_stale();
        }
    }

    /// `surface` committed: if it is an input method's popup, its size may have changed; if
    /// it is the surface of the text input the input method is active for, the text cursor
    /// may have moved on the desktop.
    pub(crate) fn input_popup_committed(&mut self, surface: &WlSurface) {
        let anchor = self
            .input_method_popup()
            .is_some_and(|anchor| anchor.surface == *surface);
        if anchor
            || self
                .ime
                .popups
                .0
                .iter()
                .any(|entry| entry.popup.surface() == surface)
        {
            self.place_input_popups();
        }
    }

    /// Where the input method's popups show (their surfaces and places).
    pub(crate) fn input_popups_shown(&self) -> Vec<(WlSurface, PopupPlacement<OutputId>)> {
        self.ime
            .popups
            .0
            .iter()
            .filter_map(|entry| Some((entry.popup.surface().clone(), entry.placement?)))
            .collect()
    }

    /// The input method's popups output `id` draws: those that show on it.
    pub(crate) fn scene_input_popups(&self, id: OutputId) -> Vec<SceneSurface> {
        let Some(frame) = self.outputs.get(id).map(|entry| entry.frame) else {
            return Vec::new();
        };
        self.input_popups_shown()
            .into_iter()
            .filter(|(_, placement)| {
                self.outputs.desk_of(placement.output) == self.outputs.desk_of(id)
            })
            .map(|(surface, placement)| SceneSurface {
                surface,
                loc: placement.position.to_f64(),
            })
            .filter(|shown| TreePlace::at(shown.loc).is_on(&shown.surface, &frame))
            .collect()
    }

    /// The surface of each popup of the input method, and the output whose frames pace it:
    /// the one it shows on (none while it does not show).
    pub(crate) fn input_popup_outputs(&self) -> Vec<(WlSurface, Option<OutputId>)> {
        self.ime
            .popups
            .0
            .iter()
            .map(|entry| {
                let output = entry.placement.map(|placement| placement.output);
                (entry.popup.surface().clone(), output)
            })
            .collect()
    }

    /// Whether any input method popup is currently present.
    pub(crate) fn has_input_popups(&self) -> bool {
        !self.ime.popups.0.is_empty()
    }

    /// What `at` is on among the input method's popups that show on `desk` (by their input
    /// regions).
    pub(crate) fn input_popup_hit(
        &self,
        desk: Desk,
        at: Point<f64, GlobalLogical>,
    ) -> Option<Hit<WlSurface>> {
        self.ime.popups.0.iter().find_map(|entry| {
            let placement = entry.placement?;
            if self.outputs.desk_of(placement.output) != desk {
                return None;
            }
            let corner = placement.position.to_f64();
            let root = entry.popup.surface();
            let (surface, offset) = under_from_surface_tree(
                root,
                global_point_f64_to_smithay(Point::new(at.x() - corner.x(), at.y() - corner.y())),
                (0, 0),
                WindowSurfaceType::ALL,
            )?;
            let offset = global_point_from_smithay(offset).to_f64();
            Some(Hit::Surface {
                target: FocusTarget::ImePopup(root.clone()),
                surface,
                origin: Point::new(corner.x() + offset.x(), corner.y() + offset.y()),
            })
        })
    }

    /// Places every popup by the text cursor: each is on the outputs it overlaps of the desk
    /// the surface with the cursor is on, told the
    /// scale of its output (of the text cursor's before its first buffer), and told where
    /// the cursor is when that changed. The outputs draw again if a popup moved, showed or
    /// hid.
    pub(crate) fn place_input_popups(&mut self) {
        if self.ime.popups.0.is_empty() {
            return;
        }
        let cursor = self
            .input_method_popup()
            .cloned()
            .and_then(|anchor| self.text_cursor(&anchor));
        let desk = (self.input_method_popup())
            .map_or_else(Desk::default, |anchor| self.surface_desk(&anchor.surface));
        let areas: Vec<PopupArea<OutputId>> = self
            .outputs
            .on_desk(desk)
            .map(|(output, entry)| PopupArea {
                output,
                area: entry.usable,
            })
            .collect();
        let cursor_output = cursor.and_then(|cursor| cursor_area(cursor, &areas).map(|a| a.output));
        let mut moved = false;
        for entry in &mut self.ime.popups.0 {
            let surface = entry.popup.surface();
            let placement = cursor
                .zip(buffer_size(surface))
                .and_then(|(cursor, size)| place_ime_popup(cursor, size, &areas));
            moved |= placement != entry.placement;
            entry.placement = placement;
            let scale_of = placement
                .map(|placement| placement.output)
                .or(cursor_output);
            if let Some(frame) = scale_of
                .and_then(|id| self.outputs.get(id))
                .map(|e| e.frame)
            {
                tell_tree(surface, &frame);
            }
            show_on(&self.outputs, surface, placement);
            let (Some(cursor), Some(placement)) = (cursor, placement) else {
                // Shown again, it is told the cursor again.
                entry.told = None;
                continue;
            };
            let at = placement.position;
            // The cursor may be far off the popup: a client's numbers.
            let rect = [
                cursor.left().saturating_sub(at.x()),
                cursor.top().saturating_sub(at.y()),
                cursor.width(),
                cursor.height(),
            ];
            if entry.told != Some(rect) {
                entry.told = Some(rect);
                let [x, y, width, height] = rect;
                entry.popup.text_input_rectangle(x, y, width, height);
            }
        }
        if moved {
            self.redraw_moved();
            self.mark_pointer_stale();
        }
    }

    /// The text cursor of `anchor` on the desktop: its cursor rectangle on its surface (the
    /// surface's corner without one). None if the surface is of no shown window, or if the
    /// cursor (the client's numbers) lies beyond the desktop's coordinates.
    fn text_cursor(&self, anchor: &PopupAnchor<WlSurface>) -> Option<Rect<i32, GlobalLogical>> {
        let origin = self.surface_origin(&anchor.surface)?;
        // A popup's origin can be past i32 (Smithay's patch 22 accepts popups at its edges):
        // the casts saturate, and checked_add refuses a cursor past the edge.
        let (x, y) = (origin.x().round() as i32, origin.y().round() as i32);
        let Some(cursor) = anchor.cursor else {
            return Rect::new(Point::new(x, y), Size::new(0, 0).ok()?).ok();
        };
        let size = Size::new(cursor.width(), cursor.height()).ok()?;
        let corner = Point::new(x.checked_add(cursor.left())?, y.checked_add(cursor.top())?);
        Rect::new(corner, size).ok()
    }
}

/// Puts the surface tree of popup `root`, placed at `placement` (`None`: it does not show),
/// on the outputs of `outputs` that show it, of the desk it was placed on, and takes it off the
/// others.
fn show_on(outputs: &Outputs, root: &WlSurface, placement: Option<PopupPlacement<OutputId>>) {
    let place = placement.map(|placement| TreePlace::at(placement.position.to_f64()));
    let desk = placement.map(|placement| outputs.desk_of(placement.output));
    for (id, entry) in outputs.iter() {
        let on = desk == Some(outputs.desk_of(id))
            && place.is_some_and(|place| place.is_on(root, &entry.frame));
        with_surfaces_surface_tree(root, |surface, _| {
            if on {
                entry.output.enter(surface);
            } else {
                entry.output.leave(surface);
            }
        });
    }
}

/// The logical size of `surface`'s buffer, if it has one.
fn buffer_size(surface: &WlSurface) -> Option<Size<i32, GlobalLogical>> {
    let size = with_renderer_surface_state(surface, |state| state.surface_size()).flatten()?;
    Size::new(size.w, size.h).ok()
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
