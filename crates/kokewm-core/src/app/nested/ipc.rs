// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokectl's requests that act do in the nested mode (m2-plan 4.9, O3): its one output
//! is shown as the host window is, so it neither changes nor powers it; the supervised
//! services restart as in any session.

use super::NestedApp;
use crate::app::control::BackendControl as _;
use crate::app::frame_counts::FrameCounts;
use crate::app::frame_times::RecentFrame;
use crate::app::ipc::IpcTarget;
use crate::app::output_change::{
    HeadsBackend, HeadsChange, HeadsChangeOutcome, HeadsChangeRefusal, OutputChange,
    OutputChangeError, PowerChange,
};
use crate::app::services::RestartError;
use crate::app::shell::heads::Snapshot;
use crate::app::shell::heads::served::{ShowsHeads, outputs_snapshot};
use crate::app::supervisor::ServiceId;
use crate::input::OutputId;

impl IpcTarget for NestedApp {
    fn change_output(&mut self, _change: &OutputChange) -> Result<(), OutputChangeError> {
        Err(OutputChangeError::Unsupported)
    }

    fn power_outputs(&mut self, _change: &PowerChange) -> Result<(), OutputChangeError> {
        Err(OutputChangeError::Unsupported)
    }

    fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError> {
        let handle = self.handle.clone();
        self.runtime
            .restart_service(&handle, |app| &mut app.runtime, svc)
    }

    fn end_session(&mut self) -> bool {
        self.request_exit();
        true
    }

    fn allow_gpu_lost(&self) -> bool {
        self.debug_allow_gpu_lost
    }

    fn unchecked_client_formats(&self) -> Vec<smithay::backend::allocator::Format> {
        self.runtime.unchecked_client_formats()
    }

    fn inject_gpu_lost(&mut self) {
        self.runtime.renderer_mut().gpu().mark_lost();
        self.on_device_lost(crate::app::recovery::LostCause::Injected);
    }

    fn recent_frames(&mut self) -> Vec<(OutputId, Vec<RecentFrame>)> {
        let runtime = &self.runtime;
        self.recent.settle(|point| runtime.frame_times(point));
        vec![(self.output_id, self.recent.frames().copied().collect())]
    }

    fn frame_counts(&self) -> Vec<(OutputId, FrameCounts)> {
        vec![(self.output_id, self.counts.clone())]
    }
}

/// The heads are not changed while running (m6-output-change 0 の 2): an output-management
/// `apply` and `test` fail, and nothing changes.
impl HeadsBackend for NestedApp {
    fn change_heads(&mut self, _change: &HeadsChange) -> HeadsChangeOutcome {
        HeadsChangeOutcome::Refused(HeadsChangeRefusal::Unsupported)
    }

    fn test_heads(&mut self, _change: &HeadsChange) -> Result<(), HeadsChangeRefusal> {
        Err(HeadsChangeRefusal::Unsupported)
    }
}

/// Its heads are its outputs, as the outputs' table shows them.
impl ShowsHeads for NestedApp {
    fn heads_snapshot(&mut self) -> Snapshot {
        outputs_snapshot(&self.runtime.state().outputs)
    }

    fn heads_stamp(&self) -> Option<u64> {
        Some(self.runtime.state().outputs.generation())
    }
}
