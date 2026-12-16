// SPDX-License-Identifier: GPL-3.0-or-later
//! The checking child's resource limits (m7-plan 4.7, CX2-1, J-5564): its own, set before
//! it reads its input, and the lower ones its tools start with. A tool inherits the child's
//! limits across `posix_spawn`; the child lowers its own soft limits to the tool's just
//! around the spawn and restores them (J-5564's (b): no `pre_exec`, no new unsafe). The hard
//! limits stay the child's, so a tool's ceiling is always the child's.

use std::io;

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

/// The limits of one process.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Limits {
    /// The address space, in bytes.
    pub(super) address_space: u64,
    /// The CPU time, in seconds.
    pub(super) cpu_seconds: u64,
}

const MIB: u64 = 1 << 20;

/// The checking child's own limits. G1 measured its peak at about 68 MiB of address space
/// (the debug build, 69 MiB with 200 nested selections), so 256 MiB (the plan proposed 512)
/// leaves it four times over and stays above the tools' 192 MiB, which it must fit under
/// while it starts them. Its own CPU is milliseconds; its tools' does not count to it.
pub(super) const CHILD: Limits = Limits {
    address_space: 256 * MIB,
    cpu_seconds: 2,
};

/// What `spirv-opt` and `spirv-val` start with (P0-2: AS 192 MiB, CPU 1 s, twice the slowest
/// accepted module's needs).
pub(super) const TOOL: Limits = Limits {
    address_space: 192 * MIB,
    cpu_seconds: 1,
};

/// Sets the calling process's limits to `limits` (soft and hard) and forbids core files.
pub(super) fn apply_own(limits: Limits) -> io::Result<()> {
    let fixed = |value| Rlimit {
        current: Some(value),
        maximum: Some(value),
    };
    setrlimit(Resource::Core, fixed(0))?;
    setrlimit(Resource::As, fixed(limits.address_space))?;
    setrlimit(Resource::Cpu, fixed(limits.cpu_seconds))?;
    Ok(())
}

/// The calling process's soft limits lowered to a tool's, until dropped.
#[derive(Debug)]
pub(super) struct Lowered {
    previous: [(Resource, Rlimit); 2],
}

/// Lowers the calling process's soft address space and CPU limits to `limits` (never above
/// the hard ones), until the returned guard is dropped. Nothing may allocate much while
/// they are lowered: the process's own address space counts against the lowered limit.
pub(super) fn lower(limits: Limits) -> io::Result<Lowered> {
    let previous = [
        (Resource::As, getrlimit(Resource::As)),
        (Resource::Cpu, getrlimit(Resource::Cpu)),
    ];
    let lowered = Lowered { previous };
    for ((resource, now), value) in previous
        .into_iter()
        .zip([limits.address_space, limits.cpu_seconds])
    {
        let soft = now.maximum.map_or(value, |hard| hard.min(value));
        setrlimit(
            resource,
            Rlimit {
                current: Some(soft),
                maximum: now.maximum,
            },
        )?;
    }
    Ok(lowered)
}

impl Drop for Lowered {
    fn drop(&mut self) {
        for (resource, previous) in self.previous {
            // Raising a soft limit back up to (at most) the unchanged hard one cannot fail.
            let _ = setrlimit(resource, previous);
        }
    }
}
