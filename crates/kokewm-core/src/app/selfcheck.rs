// SPDX-License-Identifier: GPL-3.0-or-later
//! Exit codes and the census check at exit (`--census-check`).

use std::fmt;

use koke_gpu::census_keys::{
    IMAGE_CAPTURE, IMAGE_COMPOSITOR, IMAGE_EFFECT_CACHE, IMAGE_FOREIGN_TARGET,
    IMAGE_IMPORTED_DMABUF, IMAGE_SCENE, IMAGE_SHM,
};
use koke_resource::census::{CensusChange, CensusKey, CensusSnapshot};

use super::census_keys::{
    CAPTURE_FRAMES, CAPTURE_OFFSCREENS, CAPTURE_REDACTED_SCENES, CAPTURE_SESSIONS, CAPTURE_WAITS,
    CLIENT_BUFFERS_IN_FLIGHT, CLIENTS, COLOR_CREATORS, COLOR_IMAGE_DESCRIPTION_OBJECTS,
    COLOR_SURFACE_PLANS, DMABUF_ATTACHED_UNRELEASED, DMABUF_BUFFERS, DMABUF_NEVER_ATTACHED,
    DMABUF_RELEASED_IDLE, FENCE_WAITS, IDLE_INHIBITORS, IME_INPUT_METHODS, IME_KEYBOARD_GRABS,
    IME_POPUPS, IME_TEXT_INPUTS, IME_VIRTUAL_KEYBOARDS, LAYERS, MIRROR_IMAGES, OUTPUT_GLOBALS,
    PENDING_DMABUF_IMPORTS, POPUPS, SCANOUT_HOLDS, SCREENCAST_BUFFERS, SCREENCAST_CASTS,
    SESSION_HANDLES, SHELL_GAMMA_CONTROLS, SHELL_OUTPUT_CONFIGURATIONS, SHELL_OUTPUT_HEADS,
    SHELL_OUTPUT_MODES, SHELL_OUTPUT_POWERS, SHELL_TOPLEVEL_HANDLES, SHELL_WORKSPACE_HANDLES,
    SHELL_WORKSPACE_MANAGERS, SURFACES, TOPLEVELS, TTY_OUTPUTS, VIRTUAL_OUTPUTS, VIRTUAL_POINTERS,
};
use super::census_keys::{EI_CONNECTIONS, INPUT_CAPTURES, REMOTE_DESKTOPS};
use crate::backend::tty::color::ramp::GAMMA_BLOB;
use crate::backend::tty::color::writer::PROPERTY_BLOB;
use crate::output::nested::chain::{HOST_BUFFERS, IN_FLIGHT};
use crate::vk_smithay::cache::{DMABUF_CACHE, SURFACE_TEXTURES, TARGET_CACHE};
use crate::vk_smithay::renderer::capture::{CAPTURE_BUFFERS, CAPTURE_READBACK};
use crate::vk_smithay::renderer::generation::OFFSCREEN_PENDING;

/// Kinds owned by clients: zero once every client is ended and the GPU has finished. The
/// screen casts, the remote desktops and the input captures end with the clients
/// (`Runtime::close_clients`). The client buffers that pending offscreen draws read are a client's too (ADR-005's M4
/// addendum, 3). The pool's
/// images (`gpu.image.layer`, `snapshot`, `pool_returning`, `pool_idle`) are in neither
/// scope: they are the renderer generation's, device-wide, and go with the renderer. Nor
/// are the image-description records (`color.image_descriptions`): kokeWM's description of
/// the outputs is one, while the clients' color objects are client-scoped. Nor are the
/// programs' D-Bus holds of the idleness (`idle.dbus_holds`): no Wayland client holds them,
/// while the clients' idle inhibitors are client-scoped (judgment-log 138). The clients'
/// dmabufs whose wl_buffer lives, and those by their release state, are client-scoped
/// (G1c-sync-12); the dmabufs alive past their wl_buffer (`app.dmabuf_destroyed_alive`) are
/// kokeWM's holds, in neither scope.
const CLIENT_SCOPED: [CensusKey; 48] = [
    CLIENTS,
    SURFACES,
    TOPLEVELS,
    POPUPS,
    LAYERS,
    IME_TEXT_INPUTS,
    IME_INPUT_METHODS,
    IME_KEYBOARD_GRABS,
    IME_VIRTUAL_KEYBOARDS,
    VIRTUAL_POINTERS,
    IME_POPUPS,
    IMAGE_SHM,
    IMAGE_IMPORTED_DMABUF,
    DMABUF_CACHE,
    SURFACE_TEXTURES,
    CLIENT_BUFFERS_IN_FLIGHT,
    PENDING_DMABUF_IMPORTS,
    DMABUF_BUFFERS,
    DMABUF_NEVER_ATTACHED,
    DMABUF_ATTACHED_UNRELEASED,
    DMABUF_RELEASED_IDLE,
    FENCE_WAITS,
    CAPTURE_SESSIONS,
    CAPTURE_FRAMES,
    CAPTURE_WAITS,
    CAPTURE_OFFSCREENS,
    CAPTURE_BUFFERS,
    CAPTURE_READBACK,
    IMAGE_CAPTURE,
    SCREENCAST_CASTS,
    SCREENCAST_BUFFERS,
    OFFSCREEN_PENDING,
    COLOR_IMAGE_DESCRIPTION_OBJECTS,
    COLOR_CREATORS,
    COLOR_SURFACE_PLANS,
    SHELL_OUTPUT_HEADS,
    SHELL_OUTPUT_MODES,
    SHELL_OUTPUT_CONFIGURATIONS,
    SHELL_TOPLEVEL_HANDLES,
    SHELL_WORKSPACE_HANDLES,
    SHELL_WORKSPACE_MANAGERS,
    SHELL_OUTPUT_POWERS,
    SHELL_GAMMA_CONTROLS,
    SESSION_HANDLES,
    IDLE_INHIBITORS,
    REMOTE_DESKTOPS,
    INPUT_CAPTURES,
    EI_CONNECTIONS,
];

/// Kinds owned by outputs: zero once the outputs and their presenters are destroyed (the
/// TTY's heads too, and the globals of those let go), and the TTY's KMS device let go (its
/// HDR metadata and gamma ramp blobs). The backdrop images of the effects live with the output's scene,
/// the compositor's own textures with the output's render state (the cursor's and the debug
/// overlays' images) and scene (the cursor tile). The client buffers the outputs scan out are
/// held by the outputs, until their CRTCs are turned off (ADR-028 決定 10).
const OUTPUT_SCOPED: [CensusKey; 15] = [
    IMAGE_SCENE,
    IMAGE_EFFECT_CACHE,
    IMAGE_COMPOSITOR,
    IMAGE_FOREIGN_TARGET,
    TARGET_CACHE,
    HOST_BUFFERS,
    IN_FLIGHT,
    PROPERTY_BLOB,
    GAMMA_BLOB,
    TTY_OUTPUTS,
    VIRTUAL_OUTPUTS,
    OUTPUT_GLOBALS,
    SCANOUT_HOLDS,
    MIRROR_IMAGES,
    CAPTURE_REDACTED_SCENES,
];

/// Kinds that a pause of the TTY session leaves as they were while no client acts: what
/// the clients hold, the outputs' scenes, the driven heads and their outputs' globals (the
/// pause keeps the model of the outputs, M2 B4; a hotplug changes them, O4), and the
/// metadata blobs of their color states (the resume writes the same states). Not compared: the client buffers of frames in flight,
/// pending imports, fence waits and fds, which follow the frames of the moment, the
/// backdrop images, which follow the effects of the moment (the resume's frame captures
/// every effect again, and an effect's size can change with its place on the output), and
/// the compositor's own textures, which follow its cursor (its images and its tile, on the
/// outputs it touches) and its debug scene. Nor the scanout holds, which the resume's first
/// flip retires.
const STABLE_ACROSS_PAUSE: [CensusKey; 11] = [
    CLIENTS,
    SURFACES,
    TOPLEVELS,
    IMAGE_SHM,
    IMAGE_IMPORTED_DMABUF,
    IMAGE_SCENE,
    DMABUF_CACHE,
    SURFACE_TEXTURES,
    PROPERTY_BLOB,
    TTY_OUTPUTS,
    OUTPUT_GLOBALS,
];

/// The output's scanout buffers, imported as render targets: a pause adds none, but the
/// resume's full redraw may free the one on screen (Smithay's `Swapchain::reset_buffer_ages`
/// replaces a slot it cannot take back, whose buffer goes with the frame it showed). Only
/// more of them is a change: a leak shows as growth.
const SCANOUT_ACROSS_PAUSE: [CensusKey; 2] = [IMAGE_FOREIGN_TARGET, TARGET_CACHE];

/// How kokewm ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExitStatus {
    /// Normal exit (code 0).
    Success,
    /// The GPU failed, or did not finish its work in time, while exiting (code 1).
    GpuFailed,
    /// Validation messages with `--validation fatal` (code 2).
    ValidationFailed,
    /// The `--census-check` failed (code 3).
    CensusCheckFailed,
    /// Presenting failed: more than 8 times in a row, or once for good (needs_sync, swapchain
    /// exhaustion in steady state, a flip that never completed) (code 4).
    PresentFailed,
    /// The host was lost (code 5).
    HostLost,
}

impl ExitStatus {
    /// The process exit code.
    pub fn code(self) -> i32 {
        match self {
            Self::Success => 0,
            Self::GpuFailed => 1,
            Self::ValidationFailed => 2,
            Self::CensusCheckFailed => 3,
            Self::PresentFailed => 4,
            Self::HostLost => 5,
        }
    }

    /// The status of a session that stopped with `self`, once the exit checks are known:
    /// only a clean stop fails a check, with a GPU that failed while exiting (1) before
    /// validation errors (2) before a failed census check (3). A lost host or failing
    /// presents mask them all.
    pub(crate) fn after_checks(self, failed: FailedChecks) -> Self {
        match self {
            Self::Success if failed.gpu => Self::GpuFailed,
            Self::Success if failed.validation => Self::ValidationFailed,
            Self::Success if failed.census || failed.device => Self::CensusCheckFailed,
            status => status,
        }
    }
}

/// The exit checks that failed, among those that count.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FailedChecks {
    /// The GPU failed, or did not finish its work in time, while exiting.
    pub(crate) gpu: bool,
    /// The device reported validation messages (with `--validation fatal`).
    pub(crate) validation: bool,
    /// The census check failed (with `--census-check`).
    pub(crate) census: bool,
    /// Something still held the GPU device at exit, so it was not destroyed (with
    /// `--census-check`).
    pub(crate) device: bool,
}

/// Census kinds that are not zero at exit.
#[derive(Debug)]
pub(crate) struct CensusCheckFailed {
    changes: Vec<CensusChange>,
}

/// Checks the client-scoped kinds once every client is ended and the GPU has finished: they
/// must be zero, whatever clients held at any earlier time (the exit ends every client).
pub(crate) fn check_clients_gone(now: &CensusSnapshot) -> Result<(), CensusCheckFailed> {
    CensusCheckFailed::from_zero(now, &CLIENT_SCOPED)
}

/// Checks the output-scoped kinds once the outputs and presenters are destroyed: they must
/// be zero.
pub(crate) fn check_outputs_gone(now: &CensusSnapshot) -> Result<(), CensusCheckFailed> {
    CensusCheckFailed::from_zero(now, &OUTPUT_SCOPED)
}

/// What changed from `at_pause` to `now` (after the resume), to log: the kinds of
/// [`STABLE_ACROSS_PAUSE`] that differ, and those of [`SCANOUT_ACROSS_PAUSE`] that grew.
pub(crate) fn changes_across_pause(
    at_pause: &CensusSnapshot,
    now: &CensusSnapshot,
) -> Vec<CensusChange> {
    at_pause
        .diff(now)
        .changes()
        .iter()
        .filter(|change| {
            let grew = change.after.count > change.before.count
                || change.after.bytes > change.before.bytes;
            STABLE_ACROSS_PAUSE.contains(&change.key)
                || (SCANOUT_ACROSS_PAUSE.contains(&change.key) && grew)
        })
        .copied()
        .collect()
}

impl CensusCheckFailed {
    fn from_zero(now: &CensusSnapshot, scope: &[CensusKey]) -> Result<(), Self> {
        let changes: Vec<_> = CensusSnapshot::default()
            .diff(now)
            .changes()
            .iter()
            .filter(|change| scope.contains(&change.key))
            .copied()
            .collect();
        if changes.is_empty() {
            Ok(())
        } else {
            Err(Self { changes })
        }
    }
}

impl fmt::Display for CensusCheckFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("census check failed")?;
        for change in &self.changes {
            write!(f, "\n{change}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CensusCheckFailed {}

impl From<CensusCheckFailed> for ExitStatus {
    fn from(_: CensusCheckFailed) -> Self {
        Self::CensusCheckFailed
    }
}

#[cfg(test)]
mod tests {
    use koke_gpu::census_keys::{FD_SYNC_FILE, IMAGE_FOREIGN_TARGET, IMAGE_SCENE, IMAGE_SHM};
    use koke_resource::census::Census;

    use super::{
        CLIENT_SCOPED, ExitStatus, FailedChecks, GAMMA_BLOB, OFFSCREEN_PENDING, OUTPUT_SCOPED,
        PROPERTY_BLOB, STABLE_ACROSS_PAUSE, changes_across_pause, check_clients_gone,
        check_outputs_gone,
    };
    use crate::app::census_keys::{
        CLIENT_BUFFERS_IN_FLIGHT, CLIENTS, FENCE_WAITS, IDLE_DBUS_HOLDS, IDLE_INHIBITORS,
        OUTPUT_GLOBALS, PENDING_DMABUF_IMPORTS, POPUPS, SESSION_HANDLES, SHELL_GAMMA_CONTROLS,
        SHELL_OUTPUT_CONFIGURATIONS, SHELL_OUTPUT_HEADS, SHELL_OUTPUT_MODES, SHELL_OUTPUT_POWERS,
        SHELL_TOPLEVEL_HANDLES, SHELL_WORKSPACE_HANDLES, SHELL_WORKSPACE_MANAGERS, SURFACES,
        TOPLEVELS,
    };
    use crate::output::nested::chain::{HOST_BUFFERS, IN_FLIGHT};
    use crate::vk_smithay::cache::{DMABUF_CACHE, SURFACE_TEXTURES, TARGET_CACHE};

    /// The HDR_OUTPUT_METADATA blob is the driven output's: gone once the KMS device is let
    /// go, and the one an HDR output shows is the same after a VT round trip (the resume
    /// writes the same metadata with it).
    #[test]
    fn the_metadata_blob_is_output_scoped_and_stable_across_a_pause() {
        let census = Census::default();
        let shown = census.track(PROPERTY_BLOB);
        let failure = check_outputs_gone(&census.snapshot()).unwrap_err();
        assert!(
            failure.to_string().contains("kms.property_blob"),
            "{failure}"
        );
        let at_pause = census.snapshot();

        assert!(changes_across_pause(&at_pause, &census.snapshot()).is_empty());
        let leaked = census.track(PROPERTY_BLOB);
        let keys: Vec<&str> = changes_across_pause(&at_pause, &census.snapshot())
            .iter()
            .map(|c| c.key.name())
            .collect();
        assert_eq!(keys, ["kms.property_blob"]);

        drop((shown, leaked));
        assert!(check_outputs_gone(&census.snapshot()).is_ok());
    }

    /// The blob of a gamma ramp is the driven output's: gone once the KMS device is let go.
    /// Across a pause it is not compared: kokeWM's own VT switch takes the ramps off, and the
    /// resume puts them back (ADR-046).
    #[test]
    fn a_ramps_blob_is_output_scoped_and_comes_back_after_a_pause() {
        let census = Census::default();
        let at_pause = census.snapshot();
        let shown = census.track(GAMMA_BLOB);

        assert!(changes_across_pause(&at_pause, &census.snapshot()).is_empty());
        let failure = check_outputs_gone(&census.snapshot()).unwrap_err();
        assert!(failure.to_string().contains("kms.gamma_blob"), "{failure}");
        drop(shown);
        assert!(check_outputs_gone(&census.snapshot()).is_ok());
    }

    /// The outputs' globals (O4) are output-scoped, and compared across a pause (a head
    /// let go while the session was away shows in the "census after resume", and in the
    /// resume test frame of the hotplug cycles, O7).
    #[test]
    fn output_globals_are_output_scoped_and_stable_across_a_pause() {
        let census = Census::default();
        let global = census.track(OUTPUT_GLOBALS);
        let at_pause = census.snapshot();
        assert!(changes_across_pause(&at_pause, &census.snapshot()).is_empty());

        drop(global);
        let keys: Vec<&str> = changes_across_pause(&at_pause, &census.snapshot())
            .iter()
            .map(|c| c.key.name())
            .collect();

        assert_eq!(keys, [OUTPUT_GLOBALS.name()]);
        assert!(check_outputs_gone(&census.snapshot()).is_ok());
    }

    /// The backdrops of an output's effects (M1b G3) live with its scene: gone with the
    /// outputs, and not compared across a pause (they follow the effects of the moment).
    /// The compositor's own textures (the debug scene's cursor) live with the output: zero
    /// once it is gone, and not compared across a pause (they follow the scene of the
    /// moment).
    #[test]
    fn compositor_textures_are_output_scoped_and_not_compared_across_a_pause() {
        use koke_gpu::census_keys::IMAGE_COMPOSITOR;

        let census = Census::default();
        let at_pause = census.snapshot();
        let cursor = census.track(IMAGE_COMPOSITOR);
        assert!(check_clients_gone(&census.snapshot()).is_ok());
        assert!(changes_across_pause(&at_pause, &census.snapshot()).is_empty());
        assert!(check_outputs_gone(&census.snapshot()).is_err());
        drop(cursor);
        assert!(check_outputs_gone(&census.snapshot()).is_ok());
    }

    /// The client buffers an output scans out (M5a H1) are the output's: a clean exit turns
    /// every CRTC off, which retires them, and the client's own count does not hold them.
    /// Not compared across a pause: the resume's first flip retires them.
    #[test]
    fn scanout_holds_are_output_scoped_and_not_compared_across_a_pause() {
        use crate::app::census_keys::SCANOUT_HOLDS;

        let census = Census::default();
        let at_pause = census.snapshot();
        let hold = census.track(SCANOUT_HOLDS);
        assert!(check_clients_gone(&census.snapshot()).is_ok());
        assert!(changes_across_pause(&at_pause, &census.snapshot()).is_empty());
        let failure = check_outputs_gone(&census.snapshot()).unwrap_err();
        assert!(
            failure.to_string().contains("app.scanout_holds"),
            "{failure}"
        );
        drop(hold);
        assert!(check_outputs_gone(&census.snapshot()).is_ok());
    }

    #[test]
    fn effect_cache_images_are_output_scoped() {
        use koke_gpu::census_keys::IMAGE_EFFECT_CACHE;

        assert!(OUTPUT_SCOPED.contains(&IMAGE_EFFECT_CACHE));
        let census = Census::default();
        let at_pause = census.snapshot();
        let backdrop = census.track(IMAGE_EFFECT_CACHE);
        assert!(changes_across_pause(&at_pause, &census.snapshot()).is_empty());
        let failure = check_outputs_gone(&census.snapshot()).unwrap_err();
        assert!(
            failure.to_string().contains("gpu.image.effect_cache"),
            "{failure}"
        );
        drop(backdrop);
        assert!(check_outputs_gone(&census.snapshot()).is_ok());
    }

    /// ADR-005's M4 addendum, 2: the pool's images live as long as the renderer, not an
    /// output or a client, so the exit's checks do not ask them to be gone; the client
    /// buffers of pending offscreen draws are the clients'.
    #[test]
    fn pool_images_are_device_wide_and_pending_inputs_client_scoped() {
        use koke_gpu::census_keys::{
            IMAGE_LAYER, IMAGE_POOL_IDLE, IMAGE_POOL_RETURNING, IMAGE_SNAPSHOT,
        };

        for key in [
            IMAGE_LAYER,
            IMAGE_SNAPSHOT,
            IMAGE_POOL_RETURNING,
            IMAGE_POOL_IDLE,
        ] {
            assert!(!CLIENT_SCOPED.contains(&key), "{}", key.name());
            assert!(!OUTPUT_SCOPED.contains(&key), "{}", key.name());
            assert!(!STABLE_ACROSS_PAUSE.contains(&key), "{}", key.name());
        }
        let census = Census::default();
        let layer = census.track(IMAGE_LAYER);
        assert!(check_clients_gone(&census.snapshot()).is_ok());
        assert!(check_outputs_gone(&census.snapshot()).is_ok());
        let pending = census.track(OFFSCREEN_PENDING);
        assert!(check_clients_gone(&census.snapshot()).is_err());
        drop((layer, pending));
    }

    #[test]
    fn vk_smithay_caches_are_scoped() {
        assert!(CLIENT_SCOPED.contains(&DMABUF_CACHE));
        assert!(CLIENT_SCOPED.contains(&SURFACE_TEXTURES));
        assert!(OUTPUT_SCOPED.contains(&TARGET_CACHE));
        assert!(OUTPUT_SCOPED.contains(&HOST_BUFFERS));
        assert!(OUTPUT_SCOPED.contains(&IN_FLIGHT));
    }

    #[test]
    fn exit_status_codes() {
        assert_eq!(ExitStatus::Success.code(), 0);
        assert_eq!(ExitStatus::GpuFailed.code(), 1);
        assert_eq!(ExitStatus::ValidationFailed.code(), 2);
        assert_eq!(ExitStatus::CensusCheckFailed.code(), 3);
        assert_eq!(ExitStatus::PresentFailed.code(), 4);
        assert_eq!(ExitStatus::HostLost.code(), 5);
    }

    /// Only a session that stopped as asked becomes a failed check: a GPU that failed while
    /// exiting (1) before validation errors (2) before a failed census check (3). A lost host
    /// (5) or failing presents (4) mask them all.
    #[test]
    fn a_failed_check_changes_only_a_clean_stop() {
        use ExitStatus::{
            CensusCheckFailed, GpuFailed, HostLost, PresentFailed, Success, ValidationFailed,
        };
        let none = FailedChecks::default();
        let gpu = FailedChecks { gpu: true, ..none };
        let validation = FailedChecks {
            validation: true,
            ..none
        };
        let census = FailedChecks {
            census: true,
            ..none
        };
        let device = FailedChecks {
            device: true,
            ..none
        };
        let all = FailedChecks {
            gpu: true,
            validation: true,
            census: true,
            device: true,
        };
        let table = [
            (Success, none, Success),
            (Success, gpu, GpuFailed),
            (Success, validation, ValidationFailed),
            (Success, census, CensusCheckFailed),
            (Success, device, CensusCheckFailed),
            (Success, all, GpuFailed),
            (
                Success,
                FailedChecks {
                    validation: true,
                    census: true,
                    ..none
                },
                ValidationFailed,
            ),
            (HostLost, none, HostLost),
            (HostLost, all, HostLost),
            (PresentFailed, gpu, PresentFailed),
            (PresentFailed, validation, PresentFailed),
            (PresentFailed, census, PresentFailed),
        ];
        for (stopped, failed, expected) in table {
            assert_eq!(
                stopped.after_checks(failed),
                expected,
                "{stopped:?} with {failed:?}"
            );
        }
    }

    #[test]
    fn census_check_exit_code_mapping() {
        let census = Census::default();
        let _unscoped_kind_may_change = census.track(FD_SYNC_FILE);
        assert!(check_clients_gone(&census.snapshot()).is_ok());

        let leaked = census.track(SURFACES);
        let failure = check_clients_gone(&census.snapshot()).unwrap_err();
        assert!(failure.to_string().contains("surfaces"), "{failure}");
        assert_eq!(ExitStatus::from(failure).code(), 3);
        drop(leaked);

        let scene = census.track(IMAGE_SCENE);
        let slot = census.track(HOST_BUFFERS);
        let failure = check_outputs_gone(&census.snapshot()).unwrap_err();
        let message = failure.to_string();
        assert!(message.contains("gpu.image.scene"), "{message}");
        assert!(message.contains("nested.host_buffers"), "{message}");
        assert_eq!(ExitStatus::from(failure).code(), 3);
        drop((scene, slot));
        assert!(check_outputs_gone(&census.snapshot()).is_ok());
    }

    #[test]
    fn fence_waits_are_client_scoped_and_target_cache_output_scoped() {
        let census = Census::default();
        let wait = census.track(FENCE_WAITS);
        assert!(check_clients_gone(&census.snapshot()).is_err());
        drop(wait);

        let target = census.track(TARGET_CACHE);
        assert!(check_outputs_gone(&census.snapshot()).is_err());
        drop(target);
        assert!(check_outputs_gone(&census.snapshot()).is_ok());
    }

    /// G1c-sync-12: the clients' dmabufs whose wl_buffer lives, and those by their release
    /// state, are their clients': a snapshot that keeps any of them fails the check. The
    /// dmabufs alive past their wl_buffer are kokeWM's holds, in no scope.
    #[test]
    fn the_clients_dmabufs_are_client_scoped() {
        use crate::app::census_keys::{
            DMABUF_ATTACHED_UNRELEASED, DMABUF_BUFFERS, DMABUF_DESTROYED_ALIVE,
            DMABUF_NEVER_ATTACHED, DMABUF_RELEASED_IDLE,
        };

        for key in [
            DMABUF_BUFFERS,
            DMABUF_NEVER_ATTACHED,
            DMABUF_ATTACHED_UNRELEASED,
            DMABUF_RELEASED_IDLE,
        ] {
            let census = Census::default();
            let kept = census.track(key);
            let failure =
                check_clients_gone(&census.snapshot()).expect_err("a client's dmabuf is left");
            assert!(failure.to_string().contains(key.name()), "{failure}");
            drop(kept);
            assert!(check_clients_gone(&census.snapshot()).is_ok());
        }
        assert!(!CLIENT_SCOPED.contains(&DMABUF_DESTROYED_ALIVE));
        assert!(!OUTPUT_SCOPED.contains(&DMABUF_DESTROYED_ALIVE));
    }

    /// Popups are their clients': none is left once every client ended.
    #[test]
    fn popups_are_client_scoped() {
        let census = Census::default();
        let popup = census.track(POPUPS);
        let failure = check_clients_gone(&census.snapshot()).unwrap_err();
        assert!(failure.to_string().contains("app.popups"), "{failure}");
        drop(popup);
        assert!(check_clients_gone(&census.snapshot()).is_ok());
    }

    /// The shell protocols' objects (m6-plan 4.4a) are their clients': none is left once
    /// every client ended.
    #[test]
    fn shell_protocol_objects_are_client_scoped() {
        for key in [
            SHELL_OUTPUT_HEADS,
            SHELL_OUTPUT_MODES,
            SHELL_OUTPUT_CONFIGURATIONS,
            SHELL_TOPLEVEL_HANDLES,
            SHELL_WORKSPACE_HANDLES,
            SHELL_WORKSPACE_MANAGERS,
            SHELL_OUTPUT_POWERS,
            SHELL_GAMMA_CONTROLS,
            SESSION_HANDLES,
        ] {
            assert!(CLIENT_SCOPED.contains(&key), "{}", key.name());
        }
    }

    /// judgment-log 138: the clients' idle inhibitors are theirs; the programs' D-Bus holds
    /// of the idleness are no client's (the D-Bus faces end with the session, after the
    /// clients).
    #[test]
    fn idle_inhibitors_are_client_scoped_and_dbus_holds_are_not() {
        assert!(CLIENT_SCOPED.contains(&IDLE_INHIBITORS));
        assert!(!CLIENT_SCOPED.contains(&IDLE_DBUS_HOLDS));
        assert!(!OUTPUT_SCOPED.contains(&IDLE_DBUS_HOLDS));
    }

    /// The exit ends every client, so what clients held at the first frame (the `--run`
    /// clients connect before it) must be gone too.
    #[test]
    fn client_kinds_must_be_zero_whatever_clients_held_earlier() {
        let census = Census::default();
        let toplevel = census.track(TOPLEVELS);
        let image = census.track(IMAGE_SHM);
        assert!(check_clients_gone(&census.snapshot()).is_err());
        drop((toplevel, image));
        assert!(check_clients_gone(&census.snapshot()).is_ok());
    }

    /// A round trip to another VT changes nothing that clients or the output hold; the
    /// frames of the moment (buffers in flight, imports, fence waits, fds) may differ.
    #[test]
    fn changes_across_a_pause_are_those_of_the_stable_kinds() {
        let census = Census::default();
        let _client = census.track(CLIENTS);
        let _target = census.track(TARGET_CACHE);
        let in_flight = census.track(CLIENT_BUFFERS_IN_FLIGHT);
        let fence = census.track(FD_SYNC_FILE);
        let at_pause = census.snapshot();

        drop((in_flight, fence));
        let _import = census.track(PENDING_DMABUF_IMPORTS);
        let _wait = census.track(FENCE_WAITS);
        assert!(
            changes_across_pause(&at_pause, &census.snapshot()).is_empty(),
            "the frames of the moment are not compared"
        );

        let _second_client = census.track(CLIENTS);
        let _scene = census.track(IMAGE_SCENE);
        let changes = changes_across_pause(&at_pause, &census.snapshot());
        let keys: Vec<&str> = changes.iter().map(|c| c.key.name()).collect();
        assert_eq!(keys, ["clients", "gpu.image.scene"]);
        assert_eq!(changes[0].before.count, 1);
        assert_eq!(changes[0].after.count, 2);
    }

    /// The resume's full redraw may free the scanout buffer that was on screen at the pause
    /// (Smithay's `Swapchain::reset_buffer_ages` replaces a slot it cannot take back), so its
    /// imports as a render target may be fewer after the resume; more is a leak. Every other
    /// stable kind must be as it was, fewer too.
    #[test]
    fn a_resume_may_free_a_scanout_buffer_but_not_add_one() {
        const BO_BYTES: u64 = 4096;
        let census = Census::default();
        let scanout_buffer = || {
            (
                census.track_bytes(IMAGE_FOREIGN_TARGET, BO_BYTES),
                census.track(TARGET_CACHE),
            )
        };
        let client = census.track(CLIENTS);
        let _shown = scanout_buffer();
        let orphaned = scanout_buffer();
        let at_pause = census.snapshot();
        let changed = |census: &Census| -> Vec<&'static str> {
            changes_across_pause(&at_pause, &census.snapshot())
                .iter()
                .map(|c| c.key.name())
                .collect()
        };

        drop(orphaned);
        assert!(changed(&census).is_empty(), "one scanout buffer fewer");

        let _new = scanout_buffer();
        let _leaked = scanout_buffer();
        assert_eq!(
            changed(&census),
            ["gpu.image.foreign_target", "vk_smithay.target_cache"],
            "one scanout buffer more"
        );

        drop(client);
        assert!(
            changed(&census).contains(&"clients"),
            "fewer of any other kind is a change"
        );
    }
}
