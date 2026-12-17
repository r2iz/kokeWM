// SPDX-License-Identifier: GPL-3.0-or-later
//! Temporary HDR wishes for foreground fullscreen content, one debounce per driven head.

#[cfg(test)]
mod tests;

use std::{collections::BTreeMap, time::Duration};

use koke_time::MonoTime;

use super::TtyApp;
use crate::app::output_config;
use crate::backend::tty::{color::ConnectorColors, kms::KmsSession, seat::VtSwitch};
use crate::output::{
    configure::{DesiredColor, HeadId},
    drm::ScanoutChain,
};
use crate::wm::WindowId;

const DELAY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) enum Debounce {
    #[default]
    Idle,
    Pending {
        owner: Option<WindowId>,
        due: MonoTime,
    },
    Attempted(Option<WindowId>),
    WithdrawWhenReady,
}

impl Debounce {
    fn hold(&mut self, withdraw: bool) {
        if withdraw && !matches!(self, Self::Attempted(None)) {
            *self = Self::WithdrawWhenReady;
        } else if matches!(self, Self::Pending { .. }) {
            *self = Self::Idle;
        }
    }

    fn deadline(&self) -> Option<MonoTime> {
        if let Self::Pending { due, .. } = self {
            Some(*due)
        } else {
            None
        }
    }

    pub(super) fn step(
        &mut self,
        now: MonoTime,
        owner: Option<WindowId>,
        owned: bool,
        withdraw: bool,
    ) -> Option<bool> {
        if matches!(self, Self::WithdrawWhenReady) {
            *self = Self::Idle;
            if owned {
                *self = Self::Attempted(None);
                return Some(false);
            }
        }
        if owner.is_some() == owned {
            // A later activation may still fall back to SDR for this same owner.
            *self = if owned {
                Self::Attempted(owner)
            } else {
                Self::Idle
            };
            return None;
        }
        match *self {
            Self::Attempted(previous) if previous == owner => return None,
            _ if withdraw => {}
            Self::Pending {
                owner: previous,
                due,
            } if owner == previous => {
                if now < due {
                    return None;
                }
            }
            _ => {
                *self = Self::Pending {
                    owner,
                    due: now.checked_add(DELAY)?,
                };
                return None;
            }
        }
        *self = Self::Attempted(owner);
        Some(owner.is_some())
    }
}

pub(super) struct Policies {
    manual: bool,
    heads: BTreeMap<HeadId, Debounce>,
}

impl Policies {
    pub(super) fn new(manual: bool) -> Self {
        Self {
            manual,
            heads: BTreeMap::new(),
        }
    }
    pub(super) fn forget(&mut self, head: HeadId) {
        self.heads.remove(&head);
    }

    pub(super) fn reset_timers(&mut self) {
        self.heads.clear();
    }
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    pub(super) fn on_auto_hdr_timer(&mut self) {
        self.auto_hdr_timer.fired();
    }

    pub(super) fn follow_auto_hdr(&mut self) {
        if self.auto_hdr.manual || self.stop.is_stopping() {
            return;
        }
        if !self.session.is_active() {
            for policy in self.auto_hdr.heads.values_mut() {
                policy.hold(false);
            }
            self.arm(|app| &mut app.auto_hdr_timer, None);
            return;
        }
        let heads = self.heads.ids();
        self.auto_hdr.heads.retain(|head, _| heads.contains(head));
        for head in heads {
            self.follow_head_hdr(head);
        }
        let next = self
            .auto_hdr
            .heads
            .values()
            .filter_map(Debounce::deadline)
            .min();
        self.arm(|app| &mut app.auto_hdr_timer, next);
    }

    fn follow_head_hdr(&mut self, head: HeadId) {
        let Some(id) = self.identity_of(head) else {
            return;
        };
        let Some(h) = self.heads.get(head) else {
            return;
        };
        if !self.wishes.allows_auto_hdr(&id) {
            self.auto_hdr.heads.remove(&head);
            return;
        }
        if h.hdr.held() || !self.head_on(head) {
            self.auto_hdr
                .heads
                .entry(head)
                .or_default()
                .hold(self.runtime.state().session_locked());
            return;
        }
        let output = h.id;
        if self.wishes.restoring_from(&id).is_some()
            || (self.wishes.owns_hdr(&id)
                && *h.hdr.desired().color() == koke_color::OutputColor::Sdr)
        {
            self.follow_driven_colors();
        }
        let owned = self.wishes.owns_hdr(&id);
        let supported = self
            .heads
            .facts(head)
            .and_then(|facts| facts.sink.as_ref())
            .is_some_and(|sink| sink.takes_pq());
        let state = self.runtime.state();
        let withdraw = state.session_locked() || !supported;
        let owner = if withdraw {
            None
        } else {
            state.fullscreen_hdr_owner(output)
        };
        let policy = self.auto_hdr.heads.entry(head).or_default();
        let Some(on) = policy.step(self.runtime.now(), owner, owned, withdraw) else {
            return;
        };
        let wishes = if on {
            let wishes = self.wishes.request_auto_hdr(&id);
            let candidate = self.wanted(&wishes, &self.shown);
            let rules = output_config::rules(&self.runtime.state().config().outputs);
            if !candidate.get(head).is_some_and(|output| {
                matches!(output.color, DesiredColor::Hdr(_)) && rules.allow_hdr_in(&output.mode)
            }) {
                return;
            }
            wishes
        } else {
            let Some(DesiredColor::Hdr(previous)) = self.shown.get(head).map(|o| o.color) else {
                return;
            };
            self.wishes.restore_sdr(&id, previous)
        };
        match self.want(wishes) {
            Ok(refused) if refused.is_empty() => {
                tracing::info!(output=%id.connector,on,"automatic HDR requested")
            }
            Ok(refused) => tracing::warn!(output=%id.connector,?refused,"automatic HDR refused"),
            Err(e) => tracing::warn!(output=%id.connector,%e,"automatic HDR configuration failed"),
        }
    }
}
