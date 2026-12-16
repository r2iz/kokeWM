// SPDX-License-Identifier: GPL-3.0-or-later
//! Which frame each host commit carried, until the host tells of that commit.

use std::collections::VecDeque;

use crate::output::FrameId;

/// The frames committed to a host that tells when its commits show, by their host commits,
/// until it tells of each.
///
/// The host tells of each commit once, but not in commit order: a commit that supersedes an
/// older one before the host sampled it gets its `discarded` at once while the older one
/// waits for its flip, and on a host with several outputs one refreshing faster may present
/// a newer commit first. So what it tells is matched exactly, and a frame stays until the
/// host tells of its own commit, or until [`HostCommitFrames::CAP`] newer frames forget it.
#[derive(Debug, Default)]
pub(crate) struct HostCommitFrames {
    /// Oldest first.
    frames: VecDeque<(u64, FrameId)>,
}

impl HostCommitFrames {
    /// The frames remembered at most: a second of 60 Hz and some, so that a host that
    /// stopped telling does not grow it without end.
    pub(crate) const CAP: usize = 64;

    /// Host commit `commit` carried `frame`. Returns the oldest frame, forgotten when
    /// [`Self::CAP`] frames are already remembered (the host is not expected to tell of it
    /// any more).
    pub(crate) fn committed(&mut self, commit: u64, frame: FrameId) -> Option<FrameId> {
        let forgotten = if self.frames.len() == Self::CAP {
            self.frames.pop_front().map(|(_, frame)| frame)
        } else {
            None
        };
        self.frames.push_back((commit, frame));
        forgotten
    }

    /// The host told of its commit `commit`: the frame it carried, now forgotten; `None` if
    /// it carried none (a commit without a buffer) or was already told of or forgotten.
    /// The other frames stay.
    pub(crate) fn told(&mut self, commit: u64) -> Option<FrameId> {
        let at = self.frames.iter().position(|&(c, _)| c == commit)?;
        self.frames.remove(at).map(|(_, frame)| frame)
    }
}

#[cfg(test)]
mod tests {
    use super::{FrameId, HostCommitFrames};

    /// Commits 3, 5 and 8 carried frames 1, 2 and 3.
    fn three_frames() -> HostCommitFrames {
        let mut frames = HostCommitFrames::default();
        assert_eq!(frames.committed(3, FrameId(1)), None);
        assert_eq!(frames.committed(5, FrameId(2)), None);
        assert_eq!(frames.committed(8, FrameId(3)), None);
        frames
    }

    /// The host tells of a newer commit first (it superseded the older one, or another
    /// output presented it first): the older frames stay until it tells of theirs.
    #[test]
    fn a_commit_told_out_of_order_leaves_the_others() {
        let mut frames = three_frames();
        assert_eq!(frames.told(5), Some(FrameId(2)));
        assert_eq!(frames.told(3), Some(FrameId(1)));
        assert_eq!(frames.told(8), Some(FrameId(3)));
    }

    /// A commit that carried no frame (one without a buffer), or one told of already, is
    /// none, and the frames stay.
    #[test]
    fn an_unknown_commit_changes_nothing() {
        let mut frames = three_frames();
        assert_eq!(frames.told(4), None, "a commit without a buffer");
        assert_eq!(frames.told(9), None, "newer than every frame");
        assert_eq!(frames.told(5), Some(FrameId(2)));
        assert_eq!(frames.told(5), None, "told of twice");
        assert_eq!(frames.told(3), Some(FrameId(1)));
        assert_eq!(frames.told(8), Some(FrameId(3)));
    }

    /// Beyond the cap, each new frame forgets the oldest, which is returned; the host
    /// telling of it later is none.
    #[test]
    fn the_cap_forgets_the_oldest_frame() {
        let mut frames = HostCommitFrames::default();
        let cap = HostCommitFrames::CAP as u64;
        for n in 1..=cap {
            assert_eq!(frames.committed(n, FrameId(n)), None);
        }
        assert_eq!(
            frames.committed(cap + 1, FrameId(cap + 1)),
            Some(FrameId(1))
        );
        assert_eq!(frames.told(1), None);
        assert_eq!(frames.told(2), Some(FrameId(2)));
        assert_eq!(frames.told(cap + 1), Some(FrameId(cap + 1)));
    }
}
