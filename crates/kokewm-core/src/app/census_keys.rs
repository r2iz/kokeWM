// SPDX-License-Identifier: GPL-3.0-or-later
//! The resource kinds the application counts in its census.

use koke_resource::census::CensusKey;

/// Connected Wayland clients.
pub const CLIENTS: CensusKey = CensusKey::new("clients");
/// `wl_surface`s whose server-side data is still alive.
pub const SURFACES: CensusKey = CensusKey::new("surfaces");
/// Windows from the moment they get the xdg_toplevel role until they leave the registry.
pub const TOPLEVELS: CensusKey = CensusKey::new("toplevels");
/// Client buffers held until the GPU has finished reading them.
pub const CLIENT_BUFFERS_IN_FLIGHT: CensusKey = CensusKey::new("app.client_buffers_in_flight");
/// Client buffers an output's planes scan out, from the draw that took them until the flip
/// of a later frame or the CRTC's turn-off proves them off screen (`app::scanout_holds`,
/// ADR-028 決定 10).
pub const SCANOUT_HOLDS: CensusKey = CensusKey::new("app.scanout_holds");
/// dmabuf imports waiting for the import check after dispatch.
pub const PENDING_DMABUF_IMPORTS: CensusKey = CensusKey::new("app.pending_dmabuf_imports");
/// The clients' dmabufs whose wl_buffer is alive (those whose import check is pending among
/// them), until the wl_buffer is destroyed or the dmabuf goes (`app::dmabuf::buffers`).
pub const DMABUF_BUFFERS: CensusKey = CensusKey::new("app.dmabuf_buffers");
/// The live buffers of [`DMABUF_BUFFERS`] that no commit has attached yet (count, and bytes of
/// each one's plane files), as of the last sweep (`app::dmabuf::buffers`; judgment-log 135).
pub const DMABUF_NEVER_ATTACHED: CensusKey = CensusKey::new("app.dmabuf_never_attached");
/// The live buffers of [`DMABUF_BUFFERS`] that Smithay has not released since their last
/// commit (count and bytes): shown, queued in a surface's states, or never let go of.
pub const DMABUF_ATTACHED_UNRELEASED: CensusKey = CensusKey::new("app.dmabuf_attached_unreleased");
/// The live buffers of [`DMABUF_BUFFERS`] for which a wl_buffer.release was observed after
/// their most recent attach (count and bytes; another surface may still show one): mostly
/// their client keeps them, idle in its pool or leaked.
pub const DMABUF_RELEASED_IDLE: CensusKey = CensusKey::new("app.dmabuf_released_idle");
/// The clients' dmabufs still alive 2 s or more after their wl_buffer was destroyed: held by
/// kokeWM (a surface that still shows one its client destroyed, or a kokeWM bug if it grows;
/// `app::dmabuf::buffers`).
pub const DMABUF_DESTROYED_ALIVE: CensusKey = CensusKey::new("app.dmabuf_destroyed_alive");
/// Waits for the implicit fence of a client dmabuf, one per client and buffer (shared by
/// the commits of that buffer), or for a commit's acquire point (its own wait), until it
/// signals or the client disconnects.
pub const FENCE_WAITS: CensusKey = CensusKey::new("app.fence_waits");
/// xdg popups, from their creation until their xdg_popup goes.
pub const POPUPS: CensusKey = CensusKey::new("app.popups");
/// Drags between clients, from their start until their drop or cancel.
pub const DRAGS: CensusKey = CensusKey::new("app.drags");
/// Layer surfaces (wlr-layer-shell), from their creation until their client destroys them.
pub const LAYERS: CensusKey = CensusKey::new("app.layers");
/// Text inputs (text-input-v3), from their creation until they or their client go.
pub const IME_TEXT_INPUTS: CensusKey = CensusKey::new("app.ime.text_inputs");
/// Input methods (input-method-v2), the seat's and any told it is unavailable, until they
/// or their client go.
pub const IME_INPUT_METHODS: CensusKey = CensusKey::new("app.ime.input_methods");
/// The seat's input method's keyboard grab (one per activation of fcitx5), until it is
/// released or its input method goes.
pub const IME_KEYBOARD_GRABS: CensusKey = CensusKey::new("app.ime.keyboard_grabs");
/// Virtual pointer devices until destruction or disconnect.
pub const VIRTUAL_POINTERS: CensusKey = CensusKey::new("app.input.virtual_pointers");
/// Remote desktop sessions (ADR-042), from their start until they end.
pub const REMOTE_DESKTOPS: CensusKey = CensusKey::new("app.remote_desktops");
/// Input capture sessions (ADR-042), until their program or kokeWM closes them.
pub const INPUT_CAPTURES: CensusKey = CensusKey::new("app.input_captures");
/// The EI connections of both kinds of session, until they or their session end.
pub const EI_CONNECTIONS: CensusKey = CensusKey::new("app.ei_connections");
/// Virtual keyboards (one per activation of fcitx5), until they or their client go.
pub const IME_VIRTUAL_KEYBOARDS: CensusKey = CensusKey::new("app.ime.virtual_keyboards");
/// The seat's input method's popup surfaces, until their role or their input method goes.
pub const IME_POPUPS: CensusKey = CensusKey::new("app.ime.popups");
/// The TTY's driven heads, each from its output's first frame until the head is let go
/// (M2 B4).
pub const TTY_OUTPUTS: CensusKey = CensusKey::new("tty.outputs");
/// The virtual outputs (ADR-051), each from its making until it goes.
pub const VIRTUAL_OUTPUTS: CensusKey = CensusKey::new("app.virtual_outputs");
/// The `wl_output` globals of the TTY's heads and of the virtual outputs, from their creation
/// until they are destroyed, a while after their heads are let go (m2-plan 3.25, O4).
pub const OUTPUT_GLOBALS: CensusKey = CensusKey::new("app.output_globals");
/// The wlr-output-management head objects (one per head and bound manager), from their
/// announcement until their client releases them or goes (ADR-030 decision 5).
pub const SHELL_OUTPUT_HEADS: CensusKey = CensusKey::new("shell.output_heads");
/// The wlr-output-management mode objects, from their announcement until their client
/// releases them or goes.
pub const SHELL_OUTPUT_MODES: CensusKey = CensusKey::new("shell.output_modes");
/// The wlr-output-management configurations, from their creation until their client
/// destroys them or goes.
pub const SHELL_OUTPUT_CONFIGURATIONS: CensusKey = CensusKey::new("shell.output_configurations");
/// The objects of xdg-session-management (managers, sessions and toplevel sessions), until
/// their client destroys them or goes (ADR-038).
pub const SESSION_HANDLES: CensusKey = CensusKey::new("shell.session_handles");
/// Capture sessions (ext-image-copy-capture's, cursor sessions included), from their start
/// until they stop or their client destroys them (ADR-010 decision 17).
pub const CAPTURE_SESSIONS: CensusKey = CensusKey::new("capture.sessions");
/// Capture frames (ext-image-copy-capture's), from their capture until they succeed or fail
/// (ADR-010 decision 17).
pub const CAPTURE_FRAMES: CensusKey = CensusKey::new("capture.frames");
/// The waits of capture frames for their dmabufs' pending readers and writers (one per
/// frame at most), from the frame's capture until the buffer is idle or the frame ends
/// (CP-M3-1b's E1-01; ADR-010 decision 11 as amended).
pub const CAPTURE_WAITS: CensusKey = CensusKey::new("capture.waits");
/// The offscreens of the captures of windows and of the cursor's own image (count and
/// bytes), from a session's first frame until its session goes (ADR-010 decision 17).
pub const CAPTURE_OFFSCREENS: CensusKey = CensusKey::new("capture.offscreens");
/// The scenes the captures of outputs are encoded from while the rules hide something from them
/// (count and bytes; ADR-045), until a second after the last capture that needed one.
pub const CAPTURE_REDACTED_SCENES: CensusKey = CensusKey::new("capture.redacted_scenes");
/// The images the mirrors show (count and bytes): each its source's scene composed again
/// (ADR-041), while its output mirrors.
pub const MIRROR_IMAGES: CensusKey = CensusKey::new("mirror.images");
/// Screen casts (the ScreenCast face's, each a PipeWire stream), from their start until they
/// stop (m3-plan P5).
pub const SCREENCAST_CASTS: CensusKey = CensusKey::new("screencast.casts");
/// The PipeWire buffers of the screen casts (count and bytes), from when the stream adds
/// them until it removes them or the cast stops (m3-plan P5).
pub const SCREENCAST_BUFFERS: CensusKey = CensusKey::new("screencast.buffers");
/// Sandboxes' listening sockets the loop serves (security-context), from their commit until
/// their launcher closes them or they fail.
pub const SANDBOX_LISTENERS: CensusKey = CensusKey::new("app.sandbox_listeners");
/// The records of the image-description ledger (color-management-v1), from the first
/// object, surface or output that refers to one until the last of them lets go
/// (`app::color::descriptions`; ADR-029 decision 15).
pub const COLOR_IMAGE_DESCRIPTIONS: CensusKey = CensusKey::new("color.image_descriptions");
/// The clients' `wp_image_description_v1` objects, ready or failed, from the request that
/// makes one until it or its client goes (ADR-029 decision 15's per-client budget (a)).
pub const COLOR_IMAGE_DESCRIPTION_OBJECTS: CensusKey =
    CensusKey::new("color.image_description_objects");
/// The clients' parametric creators, from `create_parametric_creator` until their `create`
/// (its destructor: the interface has no destroy) or their client's going (ADR-029 decision
/// 15's per-client budget (b)). A creator its client gave up on its side stays until the
/// client goes (judgment-log 137).
pub const COLOR_CREATORS: CensusKey = CensusKey::new("color.creators");
/// The surfaces with a color plan (the applied description and buffer format of a surface
/// with a color object; `app::color::surfaces`), from the first commit it applies with one
/// until the surface goes (m5b-plan 4.2's table of roots).
pub const COLOR_SURFACE_PLANS: CensusKey = CensusKey::new("color.surface_plans");
/// The images the policy declared (count and bytes of their pixels), from the
/// `DeclareImage` whose key checks until the store evicts them; kept across GPU generations
/// and the host's restarts (`app::policy::images`; m6-plan 4.10, ADR-031 decision 26).
pub const POLICY_IMAGES: CensusKey = CensusKey::new("policy.images");
/// The images of [`POLICY_IMAGES`] that something drawn or to be drawn names (count and
/// bytes), from the first pin until the trim after the last one goes.
pub const POLICY_IMAGES_PINNED: CensusKey = CensusKey::new("policy.images.pinned");
/// The CPU pictures of the policy's cursors (count and bytes): a declared image's and a still
/// tree's at each scale an output draws it at, and a live cursor's recent rasters (two a scale
/// while it shows, one while it does not), while their cursor is declared
/// (`app::cursor::declared`, `app::cursor::pictures`; m8-plan 3.2).
pub const CURSOR_POLICY_PICTURES: CensusKey = CensusKey::new("cursor.policy_pictures");
/// wlr-foreign-toplevel's handles, from the `toplevel` event that makes one until its client
/// destroys it (Live or closed) or goes (`app::shell::toplevels::taskbars`; m6-plan 4.4a).
pub const SHELL_TOPLEVEL_HANDLES: CensusKey = CensusKey::new("shell.toplevel_handles");
/// The objects of ext-workspace-v1 (each bound manager, and the groups and workspaces it
/// made), from their creation until their client destroys them or goes, inert ones too
/// (`protocols::workspace`; m6-plan 4.4a, ADR-030 decision 5).
pub const SHELL_WORKSPACE_HANDLES: CensusKey = CensusKey::new("shell.workspace_handles");
/// The bound managers of ext-workspace-v1 alone (each is also one of
/// [`SHELL_WORKSPACE_HANDLES`]), from their bind until their client destroys them or goes
/// (`protocols::workspace`; judgment-log 146.3): how many taskbars' managers kokeWM tells each
/// change of the workspaces.
pub const SHELL_WORKSPACE_MANAGERS: CensusKey = CensusKey::new("shell.workspace_managers");
/// The clients' output power controls (wlr-output-power-management), from
/// `get_output_power` on an output that is there until they are told `failed`, are
/// destroyed, or their client goes (m6-plan 4.4a; `app::power`).
pub const SHELL_OUTPUT_POWERS: CensusKey = CensusKey::new("shell.output_powers");
/// The clients' gamma controls (wlr-gamma-control) that hold an output's gamma, from their
/// `gamma_size` until they are told `failed`, are destroyed, or their client goes
/// (`app::gamma_control`; ADR-046).
pub const SHELL_GAMMA_CONTROLS: CensusKey = CensusKey::new("shell.gamma_controls");
/// The clients' idle inhibitors (zwp_idle_inhibitor_v1), from `create_inhibitor` until they
/// are destroyed or their surface's data goes (at once when their client goes;
/// `app::idle`; judgment-log 138). Whether one holds the idleness back (its surface shown on
/// a lit output) is not counted: the INFO lines say.
pub const IDLE_INHIBITORS: CensusKey = CensusKey::new("idle.inhibitors");
/// The cookies programs hold over D-Bus to hold the idleness back (ScreenSaver's and
/// PowerManagement's `Inhibit`), as koke-dbus last told the main loop (`app::idle`;
/// judgment-log 138). Not client-scoped: the programs are no Wayland clients.
pub const IDLE_DBUS_HOLDS: CensusKey = CensusKey::new("idle.dbus_holds");
/// The overlays the policy shows (`app::osd`; ADR-047), from their first showing until they are
/// gone. Not client-scoped.
pub const OSD_OVERLAYS: CensusKey = CensusKey::new("osd.overlays");
/// The IPC connections that subscribed to the events (m6-plan 4.7), from their subscription
/// until they or their client go, with the bytes each holds of its own (its line in
/// mid-send and its queued events; the snapshots they share are not counted). Not
/// client-scoped: kokectl is no Wayland client, and the exit does not end it.
pub const IPC_SUBSCRIBERS: CensusKey = CensusKey::new("ipc.subscribers");
