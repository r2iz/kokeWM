// SPDX-License-Identifier: GPL-3.0-or-later
//! Who holds the keyboard and what the pointer is on (m2-plan 3.15, 3.16). The policy
//! focuses windows only (`wm`); which surface gets the keys is decided here, from the
//! lock, the panels that take the keyboard, a popup's grab and that window focus. The
//! app hands the result to Smithay, whose focus stays a `WlSurface`.
//!
//! Generic over the surface handle `S` (a `WlSurface` in the app), so that the rules stay
//! pure.

use koke_geom::{GlobalLogical, Point};

use crate::decor::Part;
use crate::wm::WindowId;

/// What holds the keyboard, or what the pointer is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FocusTarget<S> {
    /// A window's toplevel surface.
    Window(WindowId),
    /// The top popup of a grab.
    Popup(S),
    /// A panel or launcher surface.
    Layer(S),
    /// An output's lock surface.
    Lock(S),
    /// The input method's candidate popup (never the keyboard's).
    ImePopup(S),
}

/// The screen lock's hold on the keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LockFocus<S> {
    Unlocked,
    /// Locked: a lock surface, or none while only covers show.
    Locked(Option<S>),
}

/// A popup grab's claim on the keyboard: the top popup of the grab's chain, and what the
/// popups are of (a window, or a panel).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopupGrabFocus<S> {
    pub(crate) top: S,
    pub(crate) parent: FocusTarget<S>,
}

/// What holds the keyboard: the lock while the screen is locked (nothing while only a
/// cover shows); else nothing while an overview mode owns the input (`app::overview`);
/// else the frontmost panel that takes the keyboard exclusively
/// (`exclusive_layers` front to back), else the panel the user focused (`layer_focus`, one
/// that takes the keyboard on demand), else the window the policy focused. A popup grab
/// takes the keyboard from what its popups are of; a panel's grab takes it from the
/// windows and the panels focused on demand too (a panel's menu that takes the keys), not
/// from a panel that takes the keyboard exclusively.
pub(crate) fn effective<S: Clone + PartialEq>(
    lock: &LockFocus<S>,
    overview: bool,
    exclusive_layers: &[S],
    popup_grab: Option<&PopupGrabFocus<S>>,
    layer_focus: Option<&S>,
    wm_focus: Option<WindowId>,
) -> Option<FocusTarget<S>> {
    if let LockFocus::Locked(surface) = lock {
        return surface.clone().map(FocusTarget::Lock);
    }
    if overview {
        return None;
    }
    let owner = exclusive_layers
        .first()
        .or(layer_focus)
        .map(|layer| FocusTarget::Layer(layer.clone()))
        .or(wm_focus.map(FocusTarget::Window));
    match popup_grab {
        Some(grab)
            if owner.as_ref() == Some(&grab.parent)
                || (matches!(grab.parent, FocusTarget::Layer(_))
                    && exclusive_layers.is_empty()) =>
        {
            Some(FocusTarget::Popup(grab.top.clone()))
        }
        _ => owner,
    }
}

/// What a point of the screen is on, by the order the outputs draw in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Hit<S> {
    /// A client surface of `target`, whose (0, 0) is at `origin`.
    Surface {
        target: FocusTarget<S>,
        surface: S,
        origin: Point<f64, GlobalLogical>,
    },
    /// A part of a window's decoration: no client gets the pointer, the app handles it.
    Decoration(WindowId, Part),
    /// The session lock's cover, or an overview mode (which owns the pointer): no client
    /// gets the pointer.
    Cover,
}

impl<S> Hit<S> {
    /// The surface that gets the pointer, and where its (0, 0) is: none on a decoration.
    pub(crate) fn pointer_focus(&self) -> Option<(&S, Point<f64, GlobalLogical>)> {
        match self {
            Self::Surface {
                surface, origin, ..
            } => Some((surface, *origin)),
            Self::Decoration(..) | Self::Cover => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::Point;

    use super::{FocusTarget, Hit, LockFocus, PopupGrabFocus, effective};
    use crate::decor::{DecorationButton, Part};
    use crate::wm::{WindowId, WindowRegistry};

    fn window() -> WindowId {
        WindowRegistry::new().insert(())
    }

    /// The grab of popup `top` of window `w`.
    fn window_grab(top: u32, w: WindowId) -> PopupGrabFocus<u32> {
        PopupGrabFocus {
            top,
            parent: FocusTarget::Window(w),
        }
    }

    /// The grab of popup `top` of panel `layer`.
    fn panel_grab(top: u32, layer: u32) -> PopupGrabFocus<u32> {
        PopupGrabFocus {
            top,
            parent: FocusTarget::Layer(layer),
        }
    }

    #[test]
    fn the_policys_window_has_the_keyboard_unless_something_takes_it() {
        let w = window();
        assert_eq!(
            effective::<u32>(&LockFocus::Unlocked, false, &[], None, None, Some(w)),
            Some(FocusTarget::Window(w))
        );
        assert_eq!(
            effective::<u32>(&LockFocus::Unlocked, false, &[], None, None, None),
            None
        );
    }

    #[test]
    fn a_grab_then_an_exclusive_panel_take_the_keyboard() {
        let w = window();
        let grab = window_grab(1, w);
        assert_eq!(
            effective(&LockFocus::Unlocked, false, &[], Some(&grab), None, Some(w)),
            Some(FocusTarget::Popup(1))
        );
        assert_eq!(
            effective(
                &LockFocus::Unlocked,
                false,
                &[2, 3],
                Some(&grab),
                None,
                Some(w)
            ),
            Some(FocusTarget::Layer(2)),
            "the frontmost panel"
        );
    }

    #[test]
    fn a_panel_focused_on_demand_takes_the_keyboard_from_the_window_not_from_an_exclusive_one() {
        let w = window();
        assert_eq!(
            effective(&LockFocus::Unlocked, false, &[], None, Some(&4), Some(w)),
            Some(FocusTarget::Layer(4))
        );
        assert_eq!(
            effective(&LockFocus::Unlocked, false, &[2], None, Some(&4), Some(w)),
            Some(FocusTarget::Layer(2))
        );
        assert_eq!(
            effective(
                &LockFocus::Unlocked,
                false,
                &[],
                Some(&window_grab(1, w)),
                Some(&4),
                Some(w)
            ),
            Some(FocusTarget::Layer(4)),
            "the window's grab holds only while its window has the keyboard"
        );
    }

    #[test]
    fn a_panels_grab_takes_the_keyboard_unless_another_panel_holds_it_exclusively() {
        let w = window();
        assert_eq!(
            effective(
                &LockFocus::Unlocked,
                false,
                &[],
                Some(&panel_grab(1, 5)),
                None,
                Some(w)
            ),
            Some(FocusTarget::Popup(1)),
            "a menu of a panel that takes no keys"
        );
        assert_eq!(
            effective(
                &LockFocus::Unlocked,
                false,
                &[],
                Some(&panel_grab(1, 5)),
                Some(&4),
                Some(w)
            ),
            Some(FocusTarget::Popup(1))
        );
        assert_eq!(
            effective(
                &LockFocus::Unlocked,
                false,
                &[5],
                Some(&panel_grab(1, 5)),
                None,
                Some(w)
            ),
            Some(FocusTarget::Popup(1)),
            "a menu of the exclusive panel itself"
        );
        assert_eq!(
            effective(
                &LockFocus::Unlocked,
                false,
                &[2, 5],
                Some(&panel_grab(1, 5)),
                None,
                Some(w)
            ),
            Some(FocusTarget::Layer(2)),
            "another panel in front holds the keyboard"
        );
    }

    #[test]
    fn the_lock_holds_the_keyboard_or_nothing_does() {
        let w = window();
        let grab = panel_grab(1, 2);
        assert_eq!(
            effective(
                &LockFocus::Locked(Some(9)),
                true,
                &[2],
                Some(&grab),
                Some(&4),
                Some(w)
            ),
            Some(FocusTarget::Lock(9))
        );
        assert_eq!(
            effective(
                &LockFocus::Locked(None),
                false,
                &[2],
                Some(&grab),
                Some(&4),
                Some(w)
            ),
            None,
            "a cover takes no keys"
        );
    }

    /// An overview mode owns the keyboard: nothing of the desktop has it, whatever would
    /// (M4's N5); the lock goes first (above).
    #[test]
    fn an_overview_mode_takes_the_keyboard_from_the_desktop() {
        let w = window();
        let grab = window_grab(1, w);
        assert_eq!(
            effective(
                &LockFocus::Unlocked,
                true,
                &[2],
                Some(&grab),
                Some(&4),
                Some(w)
            ),
            None
        );
        assert_eq!(
            effective::<u32>(&LockFocus::Unlocked, true, &[], None, None, Some(w)),
            None
        );
    }

    #[test]
    fn a_decoration_gets_no_pointer_focus() {
        let w = window();
        let origin = Point::new(10.0, 20.0);
        let surface = Hit::Surface {
            target: FocusTarget::Window(w),
            surface: 4,
            origin,
        };
        assert_eq!(surface.pointer_focus(), Some((&4, origin)));
        let button = Hit::<u32>::Decoration(w, Part::Button(DecorationButton::Close));
        assert_eq!(button.pointer_focus(), None);
    }
}
