// SPDX-License-Identifier: GPL-3.0-or-later
//! What the login session asks of the runtime at the end of each loop iteration (ADR-024):
//! the idleness (`app::idle`), the machine's sleep (`app::sleep`), the session's locker
//! (`app::locker`), and what logind is told of the lock.

use calloop::LoopHandle;
use koke_time::MonoTime;

use super::{Runtime, RuntimeOf};
use crate::app::services::ServiceLoop;

impl Runtime {
    /// Follows the loop iteration that just ran, at `now`: what became idle, the locker that
    /// was asked for, a sleep that waits, and the session's lock as logind is told it.
    /// Returns when to call this again at the latest (the loop's idle timer).
    pub(crate) fn follow_session<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        now: MonoTime,
    ) -> Option<MonoTime> {
        let idle = self.state.follow_idle(now);
        // Before the services exist no program starts: an ask waits for them.
        let locker = self.services.as_ref().and_then(|services| {
            self.state
                .take_locker(now, |pid| services.runs_program(pid))
        });
        if let Some(command) = locker {
            let pid = ServiceLoop::new(handle.clone(), runtime).start_program(self, &command);
            self.state.locker_started(pid, now);
        }
        let sleep = self.state.follow_sleep(now);
        if let Some(portal) = &self.portal
            && let Some(locked) = self.state.take_locked_hint()
        {
            portal.service.set_locked_hint(locked);
        }
        let locker = self.state.locker_due(now);
        [idle, sleep, locker].into_iter().flatten().min()
    }
}
