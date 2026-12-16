// SPDX-License-Identifier: GPL-3.0-or-later
//! Chooses the image barriers of a submission. Pure; tested without a GPU.
//!
//! The source masks of an acquire from `QUEUE_FAMILY_FOREIGN_EXT` and the destination
//! masks of a release to it are ignored by the specification, so they are NONE. The
//! dependency chain is made by the semaphore wait and signal stages (ALL_COMMANDS).

use ash::vk;

/// Whether the contents of an image are kept by a barrier.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Contents {
    /// The old layout is the previous one (`GENERAL` for a foreign image).
    Preserve,
    /// The old layout is `UNDEFINED`: the contents are discarded.
    Discard,
}

/// How an image is used by the commands after a barrier.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ImageUse {
    /// Rendered to.
    ColorAttachment,
    /// Sampled by a shader.
    Sampled,
    /// Copied from.
    CopySrc,
    /// Copied to.
    CopyDst,
}

impl ImageUse {
    /// The layout of this use.
    pub(crate) fn layout(self) -> vk::ImageLayout {
        match self {
            ImageUse::ColorAttachment => vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            ImageUse::Sampled => vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            ImageUse::CopySrc => vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            ImageUse::CopyDst => vk::ImageLayout::TRANSFER_DST_OPTIMAL,
        }
    }

    fn stage(self) -> vk::PipelineStageFlags2 {
        match self {
            ImageUse::ColorAttachment => vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
            ImageUse::Sampled => {
                vk::PipelineStageFlags2::VERTEX_SHADER | vk::PipelineStageFlags2::FRAGMENT_SHADER
            }
            ImageUse::CopySrc | ImageUse::CopyDst => vk::PipelineStageFlags2::COPY,
        }
    }

    /// The accesses that later commands must wait for: the writes of this use.
    fn writes(self) -> vk::AccessFlags2 {
        match self {
            ImageUse::ColorAttachment => vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            ImageUse::CopyDst => vk::AccessFlags2::TRANSFER_WRITE,
            ImageUse::Sampled | ImageUse::CopySrc => vk::AccessFlags2::NONE,
        }
    }

    /// Every access of this use.
    fn accesses(self) -> vk::AccessFlags2 {
        match self {
            ImageUse::ColorAttachment => {
                vk::AccessFlags2::COLOR_ATTACHMENT_READ | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE
            }
            ImageUse::Sampled => vk::AccessFlags2::SHADER_SAMPLED_READ,
            ImageUse::CopySrc => vk::AccessFlags2::TRANSFER_READ,
            ImageUse::CopyDst => vk::AccessFlags2::TRANSFER_WRITE,
        }
    }

    fn is_read_only(self) -> bool {
        self.writes() == vk::AccessFlags2::NONE
    }
}

/// The mip levels of an image that a barrier covers (its one array layer, color aspect).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Levels {
    pub(crate) base: u32,
    pub(crate) count: u32,
}

impl Levels {
    /// Every level of an image of `count` levels.
    pub(crate) fn all(count: u32) -> Self {
        Self { base: 0, count }
    }

    /// The range of Vulkan barriers and views.
    pub(crate) fn vk(self) -> vk::ImageSubresourceRange {
        vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: self.base,
            level_count: self.count,
            base_array_layer: 0,
            layer_count: 1,
        }
    }
}

/// The barriers that begin `generate_mips` on an image of `levels` levels (at least 2),
/// last used as `from`: level 0 becomes the source of the first blit with its contents, the
/// other levels become blit destinations with theirs discarded. Both wait for the previous
/// use (its writes, and the reads before the levels are overwritten).
pub(crate) fn mip_begin(from: Option<ImageUse>, levels: u32) -> [(Levels, BarrierDesc); 2] {
    let (src_stage, src_access, old_layout) = match from {
        Some(from) => (from.stage(), from.writes(), from.layout()),
        None => (
            vk::PipelineStageFlags2::NONE,
            vk::AccessFlags2::NONE,
            vk::ImageLayout::UNDEFINED,
        ),
    };
    let blit = |dst_access, old_layout, new_layout| BarrierDesc {
        src_stage,
        src_access,
        dst_stage: vk::PipelineStageFlags2::BLIT,
        dst_access,
        old_layout,
        new_layout,
        src_queue_family: vk::QUEUE_FAMILY_IGNORED,
        dst_queue_family: vk::QUEUE_FAMILY_IGNORED,
    };
    [
        (
            Levels { base: 0, count: 1 },
            blit(
                vk::AccessFlags2::TRANSFER_READ,
                old_layout,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            ),
        ),
        (
            Levels {
                base: 1,
                count: levels.saturating_sub(1),
            },
            blit(
                vk::AccessFlags2::TRANSFER_WRITE,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            ),
        ),
    ]
}

/// The barrier after the blit that filled `level`: it becomes the next blit's source.
pub(crate) fn mip_level_filled(level: u32) -> (Levels, BarrierDesc) {
    (
        Levels {
            base: level,
            count: 1,
        },
        BarrierDesc {
            src_stage: vk::PipelineStageFlags2::BLIT,
            src_access: vk::AccessFlags2::TRANSFER_WRITE,
            dst_stage: vk::PipelineStageFlags2::BLIT,
            dst_access: vk::AccessFlags2::TRANSFER_READ,
            old_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            new_layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            src_queue_family: vk::QUEUE_FAMILY_IGNORED,
            dst_queue_family: vk::QUEUE_FAMILY_IGNORED,
        },
    )
}

/// The barriers that end `generate_mips` on an image of `levels` levels (at least 2): every
/// level becomes sampled, the blit sources after their reads and the last level after its
/// write.
pub(crate) fn mip_end(levels: u32) -> [(Levels, BarrierDesc); 2] {
    let last = levels.saturating_sub(1);
    let sampled = |src_access, old_layout| BarrierDesc {
        src_stage: vk::PipelineStageFlags2::BLIT,
        src_access,
        dst_stage: ImageUse::Sampled.stage(),
        dst_access: ImageUse::Sampled.accesses(),
        old_layout,
        new_layout: ImageUse::Sampled.layout(),
        src_queue_family: vk::QUEUE_FAMILY_IGNORED,
        dst_queue_family: vk::QUEUE_FAMILY_IGNORED,
    };
    [
        (
            Levels {
                base: 0,
                count: last,
            },
            sampled(
                vk::AccessFlags2::NONE,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            ),
        ),
        (
            Levels {
                base: last,
                count: 1,
            },
            sampled(
                vk::AccessFlags2::TRANSFER_WRITE,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            ),
        ),
    ]
}

/// An acquire of a foreign image.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ForeignAcquire {
    pub(crate) contents: Contents,
    pub(crate) usage: ImageUse,
}

/// One image memory barrier, without the image.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct BarrierDesc {
    pub(crate) src_stage: vk::PipelineStageFlags2,
    pub(crate) src_access: vk::AccessFlags2,
    pub(crate) dst_stage: vk::PipelineStageFlags2,
    pub(crate) dst_access: vk::AccessFlags2,
    pub(crate) old_layout: vk::ImageLayout,
    pub(crate) new_layout: vk::ImageLayout,
    pub(crate) src_queue_family: u32,
    pub(crate) dst_queue_family: u32,
}

/// The acquire barrier from `QUEUE_FAMILY_FOREIGN_EXT` to `queue_family`. Its source stage
/// and access are NONE. `Preserve` acquires from `GENERAL`, `Discard` from `UNDEFINED`.
pub(crate) fn acquire_foreign(a: ForeignAcquire, queue_family: u32) -> BarrierDesc {
    let old_layout = match a.contents {
        Contents::Preserve => vk::ImageLayout::GENERAL,
        Contents::Discard => vk::ImageLayout::UNDEFINED,
    };
    BarrierDesc {
        src_stage: vk::PipelineStageFlags2::NONE,
        src_access: vk::AccessFlags2::NONE,
        dst_stage: a.usage.stage(),
        dst_access: a.usage.accesses(),
        old_layout,
        new_layout: a.usage.layout(),
        src_queue_family: vk::QUEUE_FAMILY_FOREIGN_EXT,
        dst_queue_family: queue_family,
    }
}

/// The release barrier from `queue_family` back to `QUEUE_FAMILY_FOREIGN_EXT` in `GENERAL`,
/// after the image was last used as `from`. Its destination stage and access are NONE.
pub(crate) fn release_foreign(from: ImageUse, queue_family: u32) -> BarrierDesc {
    BarrierDesc {
        src_stage: from.stage(),
        src_access: from.writes(),
        dst_stage: vk::PipelineStageFlags2::NONE,
        dst_access: vk::AccessFlags2::NONE,
        old_layout: from.layout(),
        new_layout: vk::ImageLayout::GENERAL,
        src_queue_family: queue_family,
        dst_queue_family: vk::QUEUE_FAMILY_FOREIGN_EXT,
    }
}

/// The barrier between two uses of an image that this queue owns. `from` is `None` for an
/// image that was never used (its layout is `UNDEFINED`). Returns `None` when no barrier is
/// needed: a read-only use that follows the same use.
pub(crate) fn transition(
    from: Option<ImageUse>,
    to: ImageUse,
    contents: Contents,
) -> Option<BarrierDesc> {
    if from == Some(to) && to.is_read_only() && contents == Contents::Preserve {
        return None;
    }
    let (src_stage, src_access, old_layout) = match (from, contents) {
        (Some(from), Contents::Preserve) => (from.stage(), from.writes(), from.layout()),
        // Discarding still orders the new writes after the old ones (write-after-write).
        (Some(from), Contents::Discard) => {
            (from.stage(), from.writes(), vk::ImageLayout::UNDEFINED)
        }
        (None, _) => (
            vk::PipelineStageFlags2::NONE,
            vk::AccessFlags2::NONE,
            vk::ImageLayout::UNDEFINED,
        ),
    };
    Some(BarrierDesc {
        src_stage,
        src_access,
        dst_stage: to.stage(),
        dst_access: to.accesses(),
        old_layout,
        new_layout: to.layout(),
        src_queue_family: vk::QUEUE_FAMILY_IGNORED,
        dst_queue_family: vk::QUEUE_FAMILY_IGNORED,
    })
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{
        Contents, ForeignAcquire, ImageUse, Levels, acquire_foreign, mip_begin, mip_end,
        mip_level_filled, release_foreign, transition,
    };

    /// generate_mips (ADR-014 addendum M4, 7): level 0 becomes the first blit's source after
    /// its last use, the others are discarded into blit destinations.
    #[test]
    fn mip_generation_begins_after_the_last_use() {
        let [(first, top), (rest, below)] = mip_begin(Some(ImageUse::ColorAttachment), 5);
        assert_eq!(first, Levels { base: 0, count: 1 });
        assert_eq!(rest, Levels { base: 1, count: 4 });
        assert_eq!(top.old_layout, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
        assert_eq!(top.new_layout, vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
        assert_eq!(
            top.src_stage,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
        );
        assert_eq!(top.src_access, vk::AccessFlags2::COLOR_ATTACHMENT_WRITE);
        assert_eq!(top.dst_stage, vk::PipelineStageFlags2::BLIT);
        assert_eq!(top.dst_access, vk::AccessFlags2::TRANSFER_READ);
        assert_eq!(below.old_layout, vk::ImageLayout::UNDEFINED);
        assert_eq!(below.new_layout, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
        // The levels' previous writes and reads finish before they are overwritten.
        assert_eq!(
            below.src_stage,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
        );
        assert_eq!(below.src_access, vk::AccessFlags2::COLOR_ATTACHMENT_WRITE);
        assert_eq!(below.dst_stage, vk::PipelineStageFlags2::BLIT);
        assert_eq!(below.dst_access, vk::AccessFlags2::TRANSFER_WRITE);
        for b in [top, below] {
            assert_eq!(b.src_queue_family, vk::QUEUE_FAMILY_IGNORED);
            assert_eq!(b.dst_queue_family, vk::QUEUE_FAMILY_IGNORED);
        }
        let [(_, fresh), _] = mip_begin(None, 2);
        assert_eq!(fresh.old_layout, vk::ImageLayout::UNDEFINED);
        assert_eq!(fresh.src_stage, vk::PipelineStageFlags2::NONE);
        let [(_, uploaded), _] = mip_begin(Some(ImageUse::CopyDst), 2);
        assert_eq!(uploaded.old_layout, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
        assert_eq!(uploaded.src_access, vk::AccessFlags2::TRANSFER_WRITE);
    }

    #[test]
    fn a_filled_level_becomes_the_next_blit_source() {
        let (levels, b) = mip_level_filled(3);
        assert_eq!(levels, Levels { base: 3, count: 1 });
        assert_eq!(b.old_layout, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
        assert_eq!(b.new_layout, vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
        assert_eq!(b.src_stage, vk::PipelineStageFlags2::BLIT);
        assert_eq!(b.src_access, vk::AccessFlags2::TRANSFER_WRITE);
        assert_eq!(b.dst_stage, vk::PipelineStageFlags2::BLIT);
        assert_eq!(b.dst_access, vk::AccessFlags2::TRANSFER_READ);
    }

    /// The whole image ends sampled: the read sources after their blits, the last level
    /// after its write.
    #[test]
    fn mip_generation_ends_with_every_level_sampled() {
        let [(sources, read), (last, written)] = mip_end(5);
        assert_eq!(sources, Levels { base: 0, count: 4 });
        assert_eq!(last, Levels { base: 4, count: 1 });
        assert_eq!(read.old_layout, vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
        assert_eq!(read.src_access, vk::AccessFlags2::NONE);
        assert_eq!(written.old_layout, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
        assert_eq!(written.src_access, vk::AccessFlags2::TRANSFER_WRITE);
        for b in [read, written] {
            assert_eq!(b.src_stage, vk::PipelineStageFlags2::BLIT);
            assert_eq!(b.new_layout, ImageUse::Sampled.layout());
            assert_eq!(b.dst_access, vk::AccessFlags2::SHADER_SAMPLED_READ);
            assert!(
                b.dst_stage
                    .contains(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            );
        }
    }

    const QUEUE: u32 = 3;
    const USES: [ImageUse; 4] = [
        ImageUse::ColorAttachment,
        ImageUse::Sampled,
        ImageUse::CopySrc,
        ImageUse::CopyDst,
    ];

    #[test]
    fn acquire_foreign_src_masks_are_none() {
        for contents in [Contents::Preserve, Contents::Discard] {
            for usage in USES {
                let b = acquire_foreign(ForeignAcquire { contents, usage }, QUEUE);
                assert_eq!(b.src_stage, vk::PipelineStageFlags2::NONE, "{usage:?}");
                assert_eq!(b.src_access, vk::AccessFlags2::NONE, "{usage:?}");
                assert_eq!(b.src_queue_family, vk::QUEUE_FAMILY_FOREIGN_EXT);
                assert_eq!(b.dst_queue_family, QUEUE);
                assert_eq!(b.new_layout, usage.layout());
                assert_ne!(b.dst_stage, vk::PipelineStageFlags2::NONE, "{usage:?}");
                assert_ne!(b.dst_access, vk::AccessFlags2::NONE, "{usage:?}");
            }
        }
    }

    #[test]
    fn preserve_acquires_from_general_discard_from_undefined() {
        for usage in USES {
            let preserve = acquire_foreign(
                ForeignAcquire {
                    contents: Contents::Preserve,
                    usage,
                },
                QUEUE,
            );
            let discard = acquire_foreign(
                ForeignAcquire {
                    contents: Contents::Discard,
                    usage,
                },
                QUEUE,
            );
            assert_eq!(preserve.old_layout, vk::ImageLayout::GENERAL);
            assert_eq!(discard.old_layout, vk::ImageLayout::UNDEFINED);
        }
    }

    #[test]
    fn release_returns_to_foreign_general() {
        for from in USES {
            let b = release_foreign(from, QUEUE);
            assert_eq!(b.dst_stage, vk::PipelineStageFlags2::NONE, "{from:?}");
            assert_eq!(b.dst_access, vk::AccessFlags2::NONE, "{from:?}");
            assert_eq!(b.old_layout, from.layout());
            assert_eq!(b.new_layout, vk::ImageLayout::GENERAL);
            assert_eq!(b.src_queue_family, QUEUE);
            assert_eq!(b.dst_queue_family, vk::QUEUE_FAMILY_FOREIGN_EXT);
        }
    }

    #[test]
    fn release_after_render_makes_the_writes_available() {
        let b = release_foreign(ImageUse::ColorAttachment, QUEUE);
        assert_eq!(
            b.src_stage,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
        );
        assert_eq!(b.src_access, vk::AccessFlags2::COLOR_ATTACHMENT_WRITE);
    }

    #[test]
    fn repeated_reads_need_no_barrier() {
        assert_eq!(
            transition(
                Some(ImageUse::Sampled),
                ImageUse::Sampled,
                Contents::Preserve
            ),
            None
        );
        assert_eq!(
            transition(
                Some(ImageUse::CopySrc),
                ImageUse::CopySrc,
                Contents::Preserve
            ),
            None
        );
    }

    #[test]
    fn repeated_writes_are_ordered() {
        let b = transition(
            Some(ImageUse::CopyDst),
            ImageUse::CopyDst,
            Contents::Preserve,
        )
        .expect("write after write needs a barrier");
        assert_eq!(b.src_access, vk::AccessFlags2::TRANSFER_WRITE);
        assert_eq!(b.dst_access, vk::AccessFlags2::TRANSFER_WRITE);
        assert_eq!(b.old_layout, b.new_layout);
    }

    #[test]
    fn render_then_sample_waits_for_attachment_writes() {
        let b = transition(
            Some(ImageUse::ColorAttachment),
            ImageUse::Sampled,
            Contents::Preserve,
        )
        .expect("a layout change");
        assert_eq!(
            b.src_stage,
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
        );
        assert_eq!(b.src_access, vk::AccessFlags2::COLOR_ATTACHMENT_WRITE);
        assert_eq!(b.old_layout, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
        assert_eq!(b.new_layout, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        assert!(
            b.dst_stage
                .contains(vk::PipelineStageFlags2::FRAGMENT_SHADER)
        );
        assert_eq!(b.dst_access, vk::AccessFlags2::SHADER_SAMPLED_READ);
        assert_eq!(b.src_queue_family, vk::QUEUE_FAMILY_IGNORED);
        assert_eq!(b.dst_queue_family, vk::QUEUE_FAMILY_IGNORED);
    }

    #[test]
    fn unused_and_discarded_images_transition_from_undefined() {
        for to in USES {
            let fresh = transition(None, to, Contents::Preserve).expect("a first use");
            assert_eq!(fresh.old_layout, vk::ImageLayout::UNDEFINED);
            assert_eq!(fresh.src_stage, vk::PipelineStageFlags2::NONE);
            let discard =
                transition(Some(to), to, Contents::Discard).expect("a discard is a transition");
            assert_eq!(discard.old_layout, vk::ImageLayout::UNDEFINED);
            // The previous use must still finish, and its writes be available, before the
            // layout changes under it and new writes follow (write-after-write).
            assert_eq!(discard.src_stage, to.stage());
            assert_eq!(discard.src_access, to.writes());
        }
    }
}
