// SPDX-License-Identifier: GPL-3.0-or-later
//! Server-side decorations in the app (m2-plan 3.31; m6-plan U6): who decorates each window,
//! as its client negotiates over xdg-decoration or KDE's server decorations and the policy
//! chooses (`decor::negotiate`); how far its frame reaches past its geometry; its decoration in
//! the scene and what each point of it is; and what a press on it does. The decoration itself
//! is a UI tree's (`app::ui::drive`: the policy's, the default package's, or kokeWM's emergency
//! frame), which draws it, hits it and takes its presses.
//!
//! A window is decorated from the commit that takes the server-side mode on (the mode of the
//! configure its client acknowledged last before that commit), while it is not fullscreen.
//! From the first commit after its client destroyed its xdg decoration it is not, until it
//! is negotiated server-side again (xdg-decoration).
//! The window manager places frames: until the window is decorated, its frame is its
//! geometry. What the client is asked for (a configure's size) uses the mode it was
//! configured with last.
//!
//! Each toplevel surface keeps what was negotiated about it in its data map: which
//! decoration objects its client made (KDE's only weakly: the object holds the surface),
//! what it wished for and what the policy chose.
//!
//! The decoration's buttons act when the left button is pressed and released on them; the
//! title and the resize bands start an interactive move or resize (`app::interactive`), as
//! the tree's roles say (`app::ui::pointer`).

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
#[cfg(all(test, feature = "testkit"))]
mod look;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::sync::{Mutex, PoisonError};

use koke_geom::{GlobalLogical, OutputFrame, OutputPhysical, Point, Rect};
use koke_policy::contract::AnimationTrigger;
use smithay::desktop::Window;
use smithay::input::pointer::CursorIcon;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as XdgMode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration::{
    Mode as KdeMode, OrgKdeKwinServerDecoration,
};
use smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration_manager::Mode as KdeDefaultMode;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Resource, WEnum, Weak};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::kde::decoration::{KdeDecorationHandler, KdeDecorationState};
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::{ToplevelState, ToplevelSurface};

use super::State;
use super::interactive::resize_cursor;
use super::policy::bridge::{Change, Effect};
use super::transitions::TransitionTarget;
use crate::app::ui::emergency;
use crate::app::ui::paint::frames::UiMotions;
use crate::config;
use crate::decor::{self, DecorationButton, Edge, Insets, Mode, Part, Preference};
use crate::elements::layer::{ClientClip, client_geometry};
use crate::elements::scene::{SceneDecoration, tree_origin_at};
use crate::geom_bridge::rect_from_smithay;
use crate::input::OutputId;
use crate::input::constraint::{OutputClip, TreeClip};
use crate::wm::WindowId;
use crate::wm::interactive::ResizeEdges;
use crate::wm::ops::{WindowMode, WmOp};

/// What was negotiated about one toplevel surface's decoration.
#[derive(Debug, Default)]
struct Negotiation {
    /// Its client made the toplevel's xdg-decoration object.
    xdg: bool,
    /// Where its client's destroying of that object stands.
    withdrawal: Withdrawal,
    /// KDE's decoration object of the surface, until it is released.
    kde: Option<Weak<OrgKdeKwinServerDecoration>>,
    /// The mode last sent on `kde`.
    kde_sent: Option<KdeMode>,
    /// The mode the client last asked for on `kde`, as asked (KDE's "none" kept apart from
    /// client-side).
    kde_requested: Option<KdeMode>,
    /// What the client asked for.
    wish: Option<Mode>,
    /// What the policy chose when it placed the window.
    chosen: Option<Mode>,
}

impl Negotiation {
    fn supported(&self) -> bool {
        self.xdg || self.kde.is_some()
    }

    /// What `kde` should have been told last when the window is decorated in `mode` and the
    /// preference is forced, or was until now: what its client asked for last when that is
    /// `mode` (KDE's "none" kept as asked), else `mode`. The client's last request counts: a
    /// client told a mode may answer with a request (KDE's protocol lets it ask again for
    /// another), which kokeWM cannot tell from a wish of its own.
    fn kde_target(&self, mode: Mode) -> KdeMode {
        self.kde_requested
            .filter(|asked| mode_of_kde(*asked) == mode)
            .unwrap_or_else(|| kde_mode(mode))
    }
}

/// Where a client's destroying of a toplevel's xdg decoration stands. xdg-decoration: the
/// toplevel has no server-side decorations from its next commit, unless a new decoration
/// comes first. Whatever negotiates the window server-side again (a new decoration that
/// asks for it, KDE's, the policy's choice) withdraws nothing. A new decoration that does
/// not is no exception: v1 has it made only before the toplevel's first buffer, when
/// nothing is decorated yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Withdrawal {
    /// Nothing withdrawn: the configure the client acknowledged last decides.
    #[default]
    None,
    /// The client destroyed the decoration and has not committed since.
    Destroyed,
    /// It committed since: kokeWM does not decorate the window even if the configure the
    /// client acknowledged last is server-side.
    Withdrawn,
}

/// Runs `f` on what was negotiated about `surface`.
fn negotiation<T>(surface: &WlSurface, f: impl FnOnce(&mut Negotiation) -> T) -> T {
    with_states(surface, |states| {
        let slot = states
            .data_map
            .get_or_insert_threadsafe(|| Mutex::new(Negotiation::default()));
        f(&mut slot.lock().unwrap_or_else(PoisonError::into_inner))
    })
}

impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        negotiation(toplevel.wl_surface(), |n| n.xdg = true);
        self.renegotiate(toplevel.wl_surface(), true);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: XdgMode) {
        let wish = match mode {
            XdgMode::ServerSide => Mode::Server,
            _ => Mode::Client,
        };
        negotiation(toplevel.wl_surface(), |n| n.wish = Some(wish));
        self.renegotiate(toplevel.wl_surface(), true);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        negotiation(toplevel.wl_surface(), |n| n.wish = None);
        self.renegotiate(toplevel.wl_surface(), true);
    }

    /// Its client is told to draw its own decorations, and from its next commit kokeWM
    /// draws none (`decoration_committed`), unless the window is negotiated server-side
    /// again (by its KDE decoration, say).
    fn decoration_destroyed(&mut self, toplevel: ToplevelSurface) {
        negotiation(toplevel.wl_surface(), |n| {
            n.xdg = false;
            n.wish = None;
            n.withdrawal = Withdrawal::Destroyed;
        });
        self.renegotiate(toplevel.wl_surface(), false);
    }
}

impl KdeDecorationHandler for State {
    fn kde_decoration_state(&self) -> &KdeDecorationState {
        &self.globals.shell.kde_decoration
    }

    /// Tells the new decoration the surface's mode at once, as the protocol has it.
    fn new_decoration(&mut self, surface: &WlSurface, decoration: &OrgKdeKwinServerDecoration) {
        let preference = self.decoration_preference();
        let mode = negotiation(surface, |n| {
            n.kde = Some(decoration.downgrade());
            let mode = kde_mode(decor::negotiate(true, n.wish, n.chosen, preference));
            n.kde_sent = Some(mode);
            mode
        });
        decoration.mode(mode);
        self.renegotiate(surface, false);
    }

    /// Acknowledges the mode asked for, which the client's wish makes the surface's (KDE's
    /// "none" is a wish for client-side decorations that the client does not draw).
    ///
    /// A forced preference (`[decoration] force`) breaks KDE's convention of acknowledging
    /// the mode asked for with the same mode: the client is told the mode it is decorated
    /// in instead ([`Negotiation::kde_target`]), and only when it was not told it already.
    /// KDE's protocol lets a client told a mode ask again for another, and leaves the loop
    /// to the server to prevent: GTK 3 asks back whenever it is told a mode it did not ask
    /// for. The wish is kept for when the force goes.
    fn request_mode(
        &mut self,
        surface: &WlSurface,
        decoration: &OrgKdeKwinServerDecoration,
        mode: WEnum<KdeMode>,
    ) {
        let WEnum::Value(mode) = mode else {
            return;
        };
        let preference = self.decoration_preference();
        let answer = negotiation(surface, |n| {
            n.wish = Some(mode_of_kde(mode));
            n.kde_requested = Some(mode);
            let answer = if preference.forced {
                n.kde_target(decor::negotiate(true, n.wish, n.chosen, preference))
            } else {
                mode
            };
            let told = preference.forced && n.kde_sent == Some(answer);
            n.kde_sent = Some(answer);
            (!told).then_some(answer)
        });
        if let Some(answer) = answer {
            decoration.mode(answer);
        }
        self.renegotiate(surface, false);
    }

    fn release(&mut self, _decoration: &OrgKdeKwinServerDecoration, surface: &WlSurface) {
        negotiation(surface, |n| {
            n.kde = None;
            n.kde_sent = None;
            n.kde_requested = None;
            n.wish = None;
        });
        self.renegotiate(surface, false);
    }
}

impl State {
    /// The policy chose `mode` for window `id`, for when its client states no wish.
    pub(super) fn choose_decoration(&mut self, id: WindowId, mode: Mode) {
        let Some(surface) = self.toplevel_surface(id) else {
            return;
        };
        negotiation(&surface, |n| n.chosen = Some(mode));
        self.renegotiate(&surface, false);
    }

    /// Puts who decorates window `id` in its toplevel's state again (Smithay reset that
    /// state when the client unmapped it), for its next configure.
    pub(super) fn renegotiate_window(&mut self, id: WindowId) {
        if let Some(surface) = self.toplevel_surface(id) {
            self.renegotiate(&surface, false);
        }
    }

    /// Decides again who decorates window `id` after a reload of `[decoration]`; the
    /// preference `was_forced` before it.
    fn reconfigure_window(&mut self, id: WindowId, was_forced: bool) {
        if let Some(surface) = self.toplevel_surface(id) {
            self.renegotiate_after(&surface, false, was_forced);
        }
    }

    fn toplevel_surface(&self, id: WindowId) -> Option<WlSurface> {
        self.windows
            .get(id)
            .and_then(|record| record.window().toplevel())
            .map(|toplevel| toplevel.wl_surface().clone())
    }

    /// Decides again who decorates `surface` and tells its client what changed: KDE's
    /// decoration the new mode while its client states no wish (its requests were
    /// acknowledged), and the toplevel a configure once it had its initial one. A client
    /// that `asked` is answered with a configure even if nothing changed, as xdg-decoration
    /// requires; the initial configure answers what came before it.
    fn renegotiate(&mut self, surface: &WlSurface, asked: bool) {
        self.renegotiate_after(surface, asked, false);
    }

    /// [`Self::renegotiate`], the preference having been forced until now if `was_forced`.
    /// While the preference is forced, and when the force goes, KDE's decoration is told
    /// what it was not told yet even if its client stated a wish ([`Negotiation::kde_target`]).
    /// A maximized or snapped window whose mode changes is asked, in the same configure,
    /// for what the new decoration leaves inside the frame it is held to.
    fn renegotiate_after(&mut self, surface: &WlSurface, asked: bool, was_forced: bool) {
        let preference = self.decoration_preference();
        let resync = preference.forced || was_forced;
        let (mode, supported, tell_kde) = negotiation(surface, |n| {
            let mode = decor::negotiate(n.supported(), n.wish, n.chosen, preference);
            if mode == Mode::Server {
                n.withdrawal = Withdrawal::None;
            }
            let target = if resync {
                n.kde_target(mode)
            } else {
                kde_mode(mode)
            };
            let tell = n
                .kde
                .as_ref()
                .filter(|_| (resync || n.wish.is_none()) && n.kde_sent != Some(target))
                .and_then(|kde| kde.upgrade().ok())
                .map(|kde| (kde, target));
            if tell.is_some() {
                n.kde_sent = Some(target);
            }
            (mode, n.supported(), tell)
        });
        if let Some((kde, target)) = tell_kde {
            kde.mode(target);
        }
        let Some((id, window)) = self
            .window_of(surface)
            .and_then(|id| Some((id, self.windows.get(id)?.window().clone())))
        else {
            return;
        };
        let Some(toplevel) = window.toplevel().cloned() else {
            return;
        };
        let changed = toplevel.with_pending_state(|state| {
            // A client that speaks no decoration protocol is told nothing, unless it was
            // decorated before (its KDE decoration was released).
            let new = if supported {
                Some(xdg_mode(mode))
            } else {
                state.decoration_mode.map(|_| XdgMode::ClientSide)
            };
            std::mem::replace(&mut state.decoration_mode, new) != new
        });
        if changed
            && toplevel.is_initial_configure_sent()
            && let Some(frame) = self.held_frame(id)
        {
            let inside = self.client_size(&window, frame.size());
            toplevel.with_pending_state(|state| state.size = Some(inside));
        }
        if toplevel.is_initial_configure_sent() && (changed || asked) {
            toplevel.send_configure();
        }
    }

    /// The configuration's preference (`[decoration]`).
    fn decoration_preference(&self) -> Preference {
        let decoration = &self.config().decoration;
        Preference {
            mode: match decoration.preferred {
                config::DecorationMode::Client => Mode::Client,
                config::DecorationMode::Server => Mode::Server,
            },
            forced: decoration.force,
        }
    }

    /// Advertises the configured preference to the clients that bind KDE's decoration
    /// manager from now on, and, when `[decoration]` differs from `previous`, decides again
    /// who decorates each window.
    pub(super) fn decoration_configured(&mut self, previous: &config::DecorationConfig) {
        let mode = match self.decoration_preference().mode {
            Mode::Client => KdeDefaultMode::Client,
            Mode::Server => KdeDefaultMode::Server,
        };
        self.globals.shell.kde_decoration.set_default_mode(mode);
        if self.config().decoration != *previous {
            let ids: Vec<WindowId> = self.windows.iter().map(|(id, _)| id).collect();
            for id in ids {
                self.reconfigure_window(id, previous.force);
            }
        }
    }

    /// Follows a commit of `surface`: the first since its client destroyed the toplevel's
    /// xdg decoration withdraws kokeWM's decoration. Before the window's own handling of the
    /// commit, which places its frame.
    pub(super) fn decoration_committed(surface: &WlSurface) {
        with_states(surface, |states| {
            if let Some(slot) = states.data_map.get::<Mutex<Negotiation>>() {
                let mut n = slot.lock().unwrap_or_else(PoisonError::into_inner);
                if n.withdrawal == Withdrawal::Destroyed {
                    n.withdrawal = Withdrawal::Withdrawn;
                }
            }
        });
    }

    /// How far window `id`'s frame reaches past its geometry as it shows now, without
    /// searching the window table for `id`.
    pub(super) fn shown_insets_for(&self, id: WindowId, window: &Window) -> Insets {
        if !decorated_now(window) {
            return Insets::NONE;
        }
        self.decoration_shown_insets(id)
            .unwrap_or_else(emergency_insets)
    }

    /// How far `window`'s frame reaches past its geometry as it shows now: its tree's insets,
    /// else the emergency frame's (what shows before its tree is laid out keeps them: 4.5).
    pub(super) fn shown_insets(&self, window: &Window) -> Insets {
        if !decorated_now(window) {
            return Insets::NONE;
        }
        self.window_of_window(window)
            .and_then(|id| self.decoration_shown_insets(id))
            .unwrap_or_else(emergency_insets)
    }

    /// How far `window`'s frame reaches past its geometry once its client takes what it was
    /// configured with last: the insets its UI decoration has for that state
    /// (`app::ui::drive`), else the emergency frame's.
    pub(super) fn configured_insets(&self, window: &Window) -> Insets {
        let decorated = window
            .toplevel()
            .is_some_and(|toplevel| toplevel.with_pending_state(|s| decorated(s)));
        if !decorated {
            return Insets::NONE;
        }
        self.decoration_insets_for(window)
            .unwrap_or_else(emergency_insets)
    }

    /// The id of `window`.
    pub(super) fn window_of_window(&self, window: &Window) -> Option<WindowId> {
        self.windows
            .iter()
            .find_map(|(id, record)| (record.window() == window).then_some(id))
    }

    /// The decoration of shown window `id` in the scene: its UI decoration, if kokeWM
    /// decorates it and the draw path draws one for it (from the loop that laid it out:
    /// nothing before).
    pub(super) fn scene_decoration(
        &self,
        id: WindowId,
        window: &Window,
    ) -> Option<SceneDecoration> {
        if !decorated_now(window) {
            return None;
        }
        self.ui_paint.scene_ui(id).map(|ui| SceneDecoration { ui })
    }

    /// How far past its frame window `id`'s decoration may draw, in logical pixels: the
    /// reach of the shadows its tree casts (Wayfire's winshadows: the default package's and
    /// the emergency frame's while the window floats; m4-plan E6), of its texts' shadows
    /// (m8-plan 3.1, J-8430: read as a box's, at rest, through its rest transform:
    /// judgment-log 145) and of any other paint its rest transform moves past the frame
    /// (GR-06, judgment-log 145.6) ([`decoration_reach`]); 0 without one.
    pub(super) fn shadow_reach(&self, id: WindowId, window: &Window) -> f64 {
        if !decorated_now(window) {
            return 0.0;
        }
        self.decoration_revision(id)
            .map_or(0.0, |revision| revision.reach())
    }

    /// The part of shown window `id`'s decoration at `at` on the desktop: the role its tree
    /// has there. Where the window's client tree is cut although its tree's client area has
    /// the point ([`Self::client_cutout_at`]: a corner radius on its way, a sliver along the
    /// arc), what is behind the client area there, as in a cut-out corner (UB4-4): the point
    /// never falls through to what is behind the window. The decoration's hover, presses and
    /// releases take the same point (`State::decoration_hit_point`).
    pub(super) fn decoration_at(
        &self,
        id: WindowId,
        at: Point<f64, GlobalLogical>,
    ) -> Option<Part> {
        let window = self.windows.get(id)?.window();
        if !decorated_now(window) {
            return None;
        }
        self.decoration_part_at(id, self.decoration_hit_point(id, at)?)
    }

    /// Whether the point falls outside a clipped client tree's input shape.
    pub(super) fn client_cutout_at(
        &self,
        id: WindowId,
        window: &Window,
        at: Point<f64, GlobalLogical>,
    ) -> bool {
        let Some((clip, out)) = self.input_clip_at(id, window, at) else {
            return false;
        };
        // The screen point selects the output, but its clip is in the unturned frame.
        let Some(at) = self.window_input_point(id, at) else {
            return true;
        };
        excludes(&clip, out, at)
    }

    /// The same for `at` on the window as it rests, before its turn.
    pub(super) fn client_cutout_at_rest(
        &self,
        id: WindowId,
        window: &Window,
        at: Point<f64, GlobalLogical>,
    ) -> bool {
        self.input_clip_at(id, window, at)
            .is_some_and(|(clip, out)| excludes(&clip, out, at))
    }

    /// Where shown window `id`'s client tree takes input on the desktop, on each lit output
    /// (in the order [`Self::client_cutout_at`] finds the output of a point), as the clip that
    /// takes there cuts it: its client box less the squares of its rounded corners (each its
    /// radius on a side), which hold every point its arcs cut off; `None` where no clip cuts
    /// the tree on any output. A pointer confined to the tree stays there (UB4-5): the box is
    /// where the hit gives the tree the pointer, on each output as its own frames drew it
    /// (W8-R2#1).
    pub(super) fn client_input_clips(
        &self,
        id: WindowId,
        window: &Window,
    ) -> Option<Vec<OutputClip>> {
        if !decorated_now(window) {
            return None;
        }
        let desk = self.windows.desk(id);
        let clips: Vec<OutputClip> = self
            .outputs
            .on_desk(desk)
            .filter(|(_, entry)| entry.lit)
            .map(|(output, entry)| OutputClip {
                output: entry.frame.logical_rect().to_f64(),
                clip: self
                    .input_clip_on(id, window, output, &entry.frame)
                    .and_then(|clip| tree_clip(clip, &entry.frame)),
            })
            .collect();
        clips.iter().any(|on| on.clip.is_some()).then_some(clips)
    }

    /// Output `output` submitted the frame it made last: it shows its windows' clients as it
    /// clipped them, and input takes those clips from then on ([`Self::input_clip_at`]);
    /// where they changed, the pointer is given to what is under it now (UB4-4 (b): a corner
    /// that rounds or squares under a pointer that does not move). A frame an output did not
    /// submit (nothing changed, or its present failed) leaves the screen, and the clips input
    /// takes, as they were (J-11438 (f)).
    pub(crate) fn adopt_input_clips(&mut self, output: OutputId) {
        if self.ui_paint.adopt_input_clips(output) {
            self.refresh_pointer();
        }
    }

    /// The clip of shown window `id`'s client tree that input takes at `at`, and the output
    /// there (whose pixels it is in): [`Self::input_clip_on`] that output; `None` for a tree
    /// no clip cuts there.
    pub(super) fn input_clip_at(
        &self,
        id: WindowId,
        window: &Window,
        at: Point<f64, GlobalLogical>,
    ) -> Option<(ClientClip, &OutputFrame)> {
        if !decorated_now(window) {
            return None;
        }
        let (output, entry) = self
            .outputs
            .lit()
            .find(|(_, entry)| entry.frame.logical_rect().to_f64().contains_point(at))?;
        let out = &entry.frame;
        Some((self.input_clip_on(id, window, output, out)?, out))
    }

    /// The clip of shown window `id`'s client tree that input takes on output `output` (shown
    /// in `out`), in its pixels: what the latest frame that output submitted drew of it
    /// ([`Self::adopt_input_clips`]), else (no frame yet, or one of another scale) the one
    /// its decoration's radii make now; `None` for a tree no clip cuts (its corners square).
    ///
    /// The one made now differs from the one the output's next frame draws only while a
    /// radius springs (W8-R2#3): before the output's first frame the radii now are those
    /// that frame draws, and after a change of its scale the gap lasts until it submits a
    /// frame at the new one.
    fn input_clip_on(
        &self,
        id: WindowId,
        window: &Window,
        output: OutputId,
        out: &OutputFrame,
    ) -> Option<ClientClip> {
        let adopted = self
            .ui_paint
            .adopted_input_clip(id, output)
            .filter(|adopted| adopted.scale == out.scale());
        if let Some(adopted) = adopted {
            return adopted.clip;
        }
        let loc = self.geometry_corner_for(id, window, self.windows.shown_at(id)?);
        let tree = tree_origin_at(window, loc, out).ok()?;
        let rect = client_geometry(window, tree, out.scale()).ok()?;
        let motions = self.ui.motions_at(koke_time::Clock::now(&self.clock));
        let motion = motions.motion(id);
        let radii = self
            .ui_paint
            .client_radii(id, out.scale(), motion.as_deref());
        (radii != crate::elements::effect::Radii::SQUARE).then_some(ClientClip { rect, radii })
    }

    /// A pointer button went down or up `on` a part of a window's decoration (or off any):
    /// the decoration's tree takes it (`app::ui::drive`): with the left button, its title
    /// starts a move and its bands a resize, and a button acts when it goes down and up on
    /// it.
    pub(super) fn decoration_button(
        &mut self,
        on: Option<(WindowId, Part)>,
        button: u32,
        pressed: bool,
    ) {
        let _taken = self.decoration_ui_button(on.map(|(id, _)| id), button, pressed);
    }

    /// Does what decoration `button` of window `id` does: asks the window to close,
    /// maximizes it (or restores it from maximized), animated as the policy's rules of
    /// trigger `STATE` choose, as its client's own request is, or minimizes it. The policy
    /// is told.
    pub(super) fn decoration_clicked(&mut self, id: WindowId, button: DecorationButton) {
        let focus = self.windows.focus();
        match button {
            DecorationButton::Close => self.apply_effect(Effect::Close(id)),
            DecorationButton::Maximize => {
                let mode = match self.windows.mode(id) {
                    Some(WindowMode::Maximized) => WindowMode::Normal,
                    _ => WindowMode::Maximized,
                };
                tracing::debug!(window = ?id, ?mode, "a decoration button sets the window's size mode");
                let choice = self.transition_by_rules(AnimationTrigger::State, id);
                self.transitions
                    .choose(TransitionTarget::Resize(id), choice);
                self.apply_effect(Effect::Wm(WmOp::SetMode(id, mode)));
                self.tell_policy(Change::Interactive(id, None));
            }
            DecorationButton::Minimize => {
                self.apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
                self.tell_policy(Change::Interactive(id, None));
            }
        }
        self.tell_focus_change(focus);
        self.poll_policy();
    }
}

/// The cursor over decoration part `part`: the resize arrow of its edge or corner, else the
/// arrow.
pub(super) fn part_cursor(part: Part) -> CursorIcon {
    match part {
        Part::Edge(edge) => resize_cursor(resize_edges(edge)),
        Part::TitleBar | Part::Button(_) => CursorIcon::Default,
    }
}

/// The emergency frame's insets (4.5: the default package's too), as the frames take them.
pub(super) fn emergency_insets() -> Insets {
    Insets::from(emergency::INSETS)
}

/// The edges a resize from decoration edge or corner `edge` moves.
fn resize_edges(edge: Edge) -> ResizeEdges {
    let (top, bottom, left, right) = match edge {
        Edge::Top => (true, false, false, false),
        Edge::Bottom => (false, true, false, false),
        Edge::Left => (false, false, true, false),
        Edge::Right => (false, false, false, true),
        Edge::TopLeft => (true, false, true, false),
        Edge::TopRight => (true, false, false, true),
        Edge::BottomLeft => (false, true, true, false),
        Edge::BottomRight => (false, true, false, true),
    };
    ResizeEdges {
        left,
        right,
        top,
        bottom,
    }
}

/// How far past its box decoration `scene` may draw, in logical pixels: how far its paints
/// reach past its decorated box at rest, each read as its item's box (a shadow's and a text
/// shadow's grown by its radius, its spread, its larger offset and a pixel more; a text's and
/// a text shadow's first grown up and down to its run's measured height, on which the run is
/// centred: judgment-log 145) through its item's transform (its ancestors' and its own rest
/// offset, scale and rotation: judgment-log 145, J-8430 revised; a paint with no shadow too,
/// as a fill moved past the box: GR-06, judgment-log 145.6); 0 if none reaches past it.
/// [`State::shadow_reach`]'s rule for a window decorated now, and what an output's frame keeps
/// of a decoration for a closing window's ghost (judgment-log 139).
pub(in crate::app) fn decoration_reach(scene: &koke_ui::UiScene) -> f64 {
    let outer = scene.outer();
    let shadow_grow = |radius: f32, spread: f32, x: f32, y: f32| {
        f64::from(radius + spread + x.abs().max(y.abs())) + 1.0
    };
    scene
        .items()
        .iter()
        .filter_map(|item| {
            let (grow, run) = match &item.paint {
                koke_ui::Paint::Shadow(s) => {
                    (shadow_grow(s.radius, s.spread, s.offset_x, s.offset_y), 0.0)
                }
                koke_ui::Paint::TextShadow { shadow: s, text } => (
                    shadow_grow(s.radius, s.spread, s.offset_x, s.offset_y),
                    f64::from(text.measured.height),
                ),
                koke_ui::Paint::Text(text) => (0.0, f64::from(text.measured.height)),
                _ => (0.0, 0.0),
            };
            let taller = (run - item.frame.height()).max(0.0) / 2.0;
            let frame = Rect::from_edges(
                item.frame.left(),
                item.frame.top() - taller,
                item.frame.right(),
                item.frame.bottom() + taller,
            )
            .ok()?;
            let cast = frame.grown(grow).ok()?;
            let drawn = if item.is_still() {
                cast
            } else {
                item.transform().homography().project(cast).ok()?.bounds()
            };
            Some(
                (outer.left() - drawn.left())
                    .max(outer.top() - drawn.top())
                    .max(drawn.right() - outer.right())
                    .max(drawn.bottom() - outer.bottom()),
            )
        })
        .fold(0.0, f64::max)
}

/// `clip`, in the pixels of the output shown in `out`, on the desktop: its client box and its
/// rounded corners' squares there.
fn tree_clip(clip: ClientClip, out: &OutputFrame) -> Option<TreeClip> {
    let origin = out.origin().to_f64();
    let k = out.scale().as_f64();
    let on_desktop = |r: Rect<f64, OutputPhysical>| {
        Rect::from_edges(
            origin.x() + r.left() / k,
            origin.y() + r.top() / k,
            origin.x() + r.right() / k,
            origin.y() + r.bottom() / k,
        )
        .ok()
    };
    let client = on_desktop(rect_from_smithay(clip.rect).ok()?.to_f64())?;
    let corners = clip
        .corner_squares()
        .into_iter()
        .filter_map(on_desktop)
        .collect();
    Some(TreeClip { client, corners })
}

/// Whether kokeWM decorates `window` as it shows now: as its client took the configure it
/// acknowledged before its current commit, unless the client withdrew its xdg decoration.
pub(super) fn decorated_now(window: &Window) -> bool {
    window.toplevel().is_some_and(|toplevel| {
        toplevel.with_committed_state(|s| s.is_some_and(decorated))
            && !negotiation(toplevel.wl_surface(), |n| {
                n.withdrawal == Withdrawal::Withdrawn
            })
    })
}

/// Whether a toplevel in `state` is decorated by kokeWM: server-side, and not fullscreen.
fn decorated(state: &ToplevelState) -> bool {
    state.decoration_mode == Some(XdgMode::ServerSide)
        && !state.states.contains(xdg_toplevel::State::Fullscreen)
}

fn xdg_mode(mode: Mode) -> XdgMode {
    match mode {
        Mode::Client => XdgMode::ClientSide,
        Mode::Server => XdgMode::ServerSide,
    }
}

fn mode_of_kde(mode: KdeMode) -> Mode {
    match mode {
        KdeMode::Server => Mode::Server,
        _ => Mode::Client,
    }
}

fn kde_mode(mode: Mode) -> KdeMode {
    match mode {
        Mode::Client => KdeMode::Client,
        Mode::Server => KdeMode::Server,
    }
}

/// Whether `clip`, in the pixels of `out`, cuts off `at` of the unturned desktop.
fn excludes(clip: &ClientClip, out: &OutputFrame, at: Point<f64, GlobalLogical>) -> bool {
    let origin = out.origin().to_f64();
    let k = out.scale().as_f64();
    clip.excludes(Point::<f64, OutputPhysical>::new(
        (at.x() - origin.x()) * k,
        (at.y() - origin.y()) * k,
    ))
}
