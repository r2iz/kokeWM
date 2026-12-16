// SPDX-License-Identifier: GPL-3.0-or-later
//! A host surface that records what the presenter sends.

use std::collections::{HashMap, HashSet};
use std::io;

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Buffer as _, Modifier};
use smithay::utils::{Buffer as BufferCoords, Rectangle};

use crate::backend::nested::window::CommitPlan;
use crate::backend::nested::{HostBufferId, HostCommit, HostError, HostSurface};

/// One request the presenter sent (and the host accepted).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HostRequest {
    Register {
        id: HostBufferId,
        modifier: Modifier,
    },
    Unregister(HostBufferId),
    /// An unregister of a buffer that is not registered (never, or no longer): a double
    /// destroy that the real host would treat as a protocol error.
    UnregisterUnknown(HostBufferId),
    Commit {
        id: HostBufferId,
        damage: Vec<Rectangle<i32, BufferCoords>>,
        plan: CommitPlan,
    },
    CommitWithoutBuffer {
        ack: Option<u32>,
    },
}

/// A host surface that accepts the probed pairs of `accepted` and records every request.
///
/// Like the real host window, it refuses (and does not record) buffers whose format and
/// modifier the probe did not accept, and commits of buffers it does not know. It keeps
/// the registered buffers until they are unregistered, as the host keeps a `wl_buffer`.
///
/// It is stricter than the real host: a committed buffer is held until the test calls
/// [`Self::release`] (the compositor's `wl_buffer.release`), and committing a held buffer
/// fails; an unregister of an unknown buffer is recorded as
/// [`HostRequest::UnregisterUnknown`].
#[derive(Debug)]
pub struct FakeHostSurface {
    accepted: FormatSet,
    rejected: Vec<Modifier>,
    fail_commit: bool,
    lose_register: bool,
    requests: Vec<HostRequest>,
    buffers: HashMap<HostBufferId, Dmabuf>,
    held: HashSet<HostBufferId>,
    next_id: u32,
}

impl FakeHostSurface {
    /// A surface whose probe accepted `accepted`.
    pub fn new(accepted: FormatSet) -> Self {
        Self {
            accepted,
            rejected: Vec::new(),
            fail_commit: false,
            lose_register: false,
            requests: Vec::new(),
            buffers: HashMap::new(),
            held: HashSet::new(),
            next_id: 1,
        }
    }

    /// Makes registering buffers with `modifier` fail, as if the probe had rejected it.
    pub fn fail_register(&mut self, modifier: Modifier) {
        self.rejected.push(modifier);
    }

    /// Makes the next buffer registration fail as a lost connection would, without
    /// recording it.
    #[cfg(test)]
    pub(crate) fn lose_next_register(&mut self) {
        self.lose_register = true;
    }

    /// Makes the next buffer commit fail (as a lost connection would), without recording it.
    pub fn fail_next_commit(&mut self) {
        self.fail_commit = true;
    }

    /// The host releases `id` (`wl_buffer.release`): it may be committed again. Tests call
    /// this together with the presenter's `released(id)`.
    #[cfg(any(test, feature = "gpu-tests"))]
    pub(crate) fn release(&mut self, id: HostBufferId) {
        let held = self.held.remove(&id);
        assert!(held, "the host released {id:?}, which it does not hold");
    }

    /// The committed buffers not yet released, in registration order.
    #[cfg(any(test, feature = "gpu-tests"))]
    pub(crate) fn held_buffers(&self) -> Vec<HostBufferId> {
        let mut ids: Vec<HostBufferId> = self.held.iter().copied().collect();
        ids.sort_by_key(|id| id.0);
        ids
    }

    /// The requests so far.
    #[cfg(test)]
    pub(crate) fn requests(&self) -> &[HostRequest] {
        &self.requests
    }

    /// The registered buffers that were not unregistered, in registration order.
    #[cfg(test)]
    pub(crate) fn live_buffers(&self) -> Vec<HostBufferId> {
        let mut ids: Vec<HostBufferId> = self.buffers.keys().copied().collect();
        ids.sort_by_key(|id| id.0);
        ids
    }

    /// The live buffer registered as `id`.
    #[cfg(test)]
    pub(crate) fn buffer(&self, id: HostBufferId) -> Option<&Dmabuf> {
        self.buffers.get(&id)
    }

    /// The buffer of the latest buffer commit, if it is still registered.
    #[cfg(any(test, feature = "gpu-tests"))]
    pub(crate) fn last_committed(&self) -> Option<&Dmabuf> {
        self.requests.iter().rev().find_map(|r| match r {
            HostRequest::Commit { id, .. } => Some(self.buffers.get(id)),
            _ => None,
        })?
    }
}

impl HostSurface for FakeHostSurface {
    fn register_buffer(&mut self, buf: &Dmabuf) -> Result<HostBufferId, HostError> {
        if std::mem::take(&mut self.lose_register) {
            return Err(HostError::Io(io::Error::from(io::ErrorKind::BrokenPipe)));
        }
        let format = buf.format();
        if !self.accepted.contains(&format) || self.rejected.contains(&format.modifier) {
            return Err(HostError::UnprobedFormat);
        }
        let id = HostBufferId(self.next_id);
        self.next_id += 1;
        self.buffers.insert(id, buf.clone());
        self.requests.push(HostRequest::Register {
            id,
            modifier: format.modifier,
        });
        Ok(id)
    }

    fn unregister_buffer(&mut self, id: HostBufferId) {
        if self.buffers.remove(&id).is_some() {
            self.held.remove(&id);
            self.requests.push(HostRequest::Unregister(id));
        } else {
            self.requests.push(HostRequest::UnregisterUnknown(id));
        }
    }

    fn commit_buffer(&mut self, id: HostBufferId, c: &HostCommit<'_>) -> Result<(), HostError> {
        if std::mem::take(&mut self.fail_commit) {
            return Err(HostError::Io(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "injected commit failure",
            )));
        }
        if !self.buffers.contains_key(&id) {
            return Err(HostError::UnknownBuffer(id));
        }
        if !self.held.insert(id) {
            return Err(HostError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("commit of host buffer {id:?}, which the host still holds"),
            )));
        }
        self.requests.push(HostRequest::Commit {
            id,
            damage: c.damage.to_vec(),
            plan: c.plan.clone(),
        });
        Ok(())
    }

    fn commit_without_buffer(&mut self, ack: Option<u32>) -> Result<(), HostError> {
        self.requests.push(HostRequest::CommitWithoutBuffer { ack });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::format::FormatSet;
    use smithay::backend::allocator::{Allocator, Format, Fourcc, Modifier};
    use smithay::utils::Rectangle;

    use super::{FakeHostSurface, HostRequest};
    use crate::backend::nested::window::CommitPlan;
    use crate::backend::nested::{HostBufferId, HostCommit, HostError, HostSurface};
    use crate::testkit::memfd::MemfdAllocator;

    fn xr24(modifier: Modifier) -> Format {
        Format {
            code: Fourcc::Xrgb8888,
            modifier,
        }
    }

    fn plan() -> CommitPlan {
        CommitPlan {
            ack: Some(3),
            viewport_dst: koke_geom::Size::new(8, 8).expect("a valid size"),
        }
    }

    #[test]
    fn records_registered_commits_and_unregisters() {
        let mut host = FakeHostSurface::new(FormatSet::from_iter([xr24(Modifier::Linear)]));
        let buffer = MemfdAllocator::new()
            .create_buffer(8, 8, Fourcc::Xrgb8888, &[Modifier::Linear])
            .expect("a memfd buffer");

        let id = host.register_buffer(&buffer).expect("an accepted pair");
        let damage = [Rectangle::new((0, 0).into(), (8, 8).into())];
        host.commit_buffer(
            id,
            &HostCommit {
                damage: &damage,
                plan: plan(),
            },
        )
        .expect("a known buffer");
        host.commit_without_buffer(None).expect("always accepted");
        assert_eq!(host.live_buffers(), [id]);
        assert_eq!(host.held_buffers(), [id]);
        assert!(host.buffer(id).is_some());
        assert!(host.last_committed().is_some());
        host.release(id);
        assert!(host.held_buffers().is_empty());
        host.unregister_buffer(id);
        host.unregister_buffer(id);

        assert_eq!(
            host.requests(),
            [
                HostRequest::Register {
                    id,
                    modifier: Modifier::Linear
                },
                HostRequest::Commit {
                    id,
                    damage: damage.to_vec(),
                    plan: plan()
                },
                HostRequest::CommitWithoutBuffer { ack: None },
                HostRequest::Unregister(id),
                HostRequest::UnregisterUnknown(id),
            ]
        );
        assert!(host.live_buffers().is_empty());
        assert!(host.buffer(id).is_none());
        assert!(host.last_committed().is_none());
    }

    #[test]
    fn refuses_unprobed_pairs_failed_modifiers_and_unknown_buffers() {
        let mut host = FakeHostSurface::new(FormatSet::from_iter([
            xr24(Modifier::Linear),
            xr24(Modifier::I915_x_tiled),
        ]));
        host.fail_register(Modifier::I915_x_tiled);
        let mut alloc = MemfdAllocator::new();
        let unprobed = alloc
            .create_buffer(8, 8, Fourcc::Argb8888, &[Modifier::Linear])
            .expect("a memfd buffer");
        let failed = alloc
            .create_buffer(8, 8, Fourcc::Xrgb8888, &[Modifier::I915_x_tiled])
            .expect("a memfd buffer");

        for buffer in [&unprobed, &failed] {
            let err = host.register_buffer(buffer).expect_err("must be refused");
            assert!(matches!(err, HostError::UnprobedFormat), "{err}");
        }
        let err = host
            .commit_buffer(
                HostBufferId(7),
                &HostCommit {
                    damage: &[],
                    plan: plan(),
                },
            )
            .expect_err("an unknown buffer");
        assert!(
            matches!(err, HostError::UnknownBuffer(HostBufferId(7))),
            "{err}"
        );
        assert!(host.requests().is_empty());
    }

    #[test]
    fn refuses_a_commit_of_a_held_buffer_until_released_or_unregistered() {
        let mut host = FakeHostSurface::new(FormatSet::from_iter([xr24(Modifier::Linear)]));
        let buffer = MemfdAllocator::new()
            .create_buffer(8, 8, Fourcc::Xrgb8888, &[Modifier::Linear])
            .expect("a memfd buffer");
        let id = host.register_buffer(&buffer).expect("an accepted pair");
        let commit = |host: &mut FakeHostSurface| {
            host.commit_buffer(
                id,
                &HostCommit {
                    damage: &[],
                    plan: plan(),
                },
            )
        };
        commit(&mut host).expect("a free buffer");

        let err = commit(&mut host).expect_err("the host holds the buffer");
        assert!(matches!(err, HostError::Io(_)), "{err}");
        host.release(id);
        commit(&mut host).expect("released");
        host.unregister_buffer(id);

        assert!(
            host.held_buffers().is_empty(),
            "a destroyed buffer is not held"
        );
        let commits = host
            .requests()
            .iter()
            .filter(|r| matches!(r, HostRequest::Commit { .. }))
            .count();
        assert_eq!(commits, 2, "the refused commit is not recorded");
    }
}
