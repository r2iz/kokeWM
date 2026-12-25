// SPDX-License-Identifier: GPL-3.0-or-later
//! Uploads staged in host memory, recorded at the start of the next submission.

use koke_geom::{Buffer, Rect};
use koke_gpu::{
    GpuDevice, GpuError, Image, PxRect, RenderFence, StagedUpload, Submission, SubmitError,
    UploadStaging,
};

use crate::renderer::RenderError;
use crate::texture::FillMark;

/// The uploads waiting for a submission that the queue accepts: pixels already copied into
/// staging memory (`GpuDevice::stage_upload`, or filled straight from their source through
/// `GpuDevice::upload_staging`), recorded with `Submission::record_upload` before the first
/// render pass of the next frame (or by `Renderer::flush_uploads`), and kept until
/// [`settle`](Self::settle) sees that submission queued, which then marks their textures as
/// holding their contents.
///
/// While submissions keep failing the list grows by one staging buffer per staged upload;
/// each retry records all of them again, oldest first, so newer pixels win.
#[derive(Debug, Default)]
pub(crate) struct PendingUploads {
    staged: Vec<(StagedUpload, FillMark)>,
}

impl PendingUploads {
    /// Copies the `rects` of `bytes` (rows of `stride` bytes) into staging memory for
    /// `image` now; the copy into the image waits for the next submission. The rectangles
    /// may overlap: they are staged as [`upload_rects`]. `mark` is the texture's, marked
    /// once a submission the queue accepted recorded the copy.
    pub(crate) fn stage(
        &mut self,
        gpu: &GpuDevice,
        (image, mark): (&Image, FillMark),
        rects: &[Rect<i32, Buffer>],
        stride: u32,
        bytes: &[u8],
    ) -> Result<(), GpuError> {
        let staged = with_regions(rects, |regions| {
            gpu.stage_upload(image, regions, bytes, stride)
        })?;
        if let Some(staged) = staged {
            self.staged.push((staged, mark));
        }
        Ok(())
    }

    /// As [`stage`](Self::stage), with staging memory that `fill` fills row by row from its
    /// source (every row: [`UploadStaging::rows`]). If `fill` fails, nothing is staged and
    /// its error is returned.
    pub(crate) fn stage_filled<E: From<RenderError>>(
        &mut self,
        gpu: &GpuDevice,
        (image, mark): (&Image, FillMark),
        rects: &[Rect<i32, Buffer>],
        fill: impl FnOnce(&mut UploadStaging) -> Result<(), E>,
    ) -> Result<(), E> {
        let gpu_error = |e: GpuError| E::from(RenderError::from(e));
        let staging =
            with_regions(rects, |regions| gpu.upload_staging(image, regions)).map_err(gpu_error)?;
        let Some(mut staging) = staging else {
            return Ok(());
        };
        fill(&mut staging)?;
        self.staged
            .push((staging.staged().map_err(gpu_error)?, mark));
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.staged.is_empty()
    }

    /// Records every staged copy into `s`, in staging order, before its first render pass.
    /// The uploads stay pending until [`settle`](Self::settle); one that cannot be recorded
    /// (a contract error, which a retry would repeat) is dropped with the error.
    pub(crate) fn record_into(&mut self, s: &mut Submission<'_>) -> Result<(), GpuError> {
        for i in 0..self.staged.len() {
            if let Err(e) = s.record_upload(self.staged[i].0.clone()) {
                self.staged.remove(i);
                return Err(e);
            }
        }
        Ok(())
    }

    /// Settles the pending uploads after the submission they were recorded into: gone if
    /// the queue accepted it (their textures then hold their contents; the fence errors come
    /// after the queueing) or the device was lost, kept for the next submission otherwise.
    pub(crate) fn settle(&mut self, submitted: &Result<RenderFence, SubmitError>) {
        match submitted {
            Ok(_) | Err(SubmitError::FenceExport(_) | SubmitError::FenceAttach(_)) => {
                for (_, mark) in self.staged.drain(..) {
                    mark.filled();
                }
            }
            Err(SubmitError::DeviceLost) => self.staged.clear(),
            Err(SubmitError::Gpu(_)) => {}
        }
    }
}

/// Skip both intermediate vectors for the common single-region upload.
/// The GPU still validates the region against the destination image.
fn with_regions<T>(rects: &[Rect<i32, Buffer>], stage: impl FnOnce(&[PxRect]) -> T) -> T {
    match rects {
        [] => stage(&[]),
        [r] if r.is_empty() => stage(&[]),
        [r] => stage(&[px_rect(r)]),
        _ => {
            let regions: Vec<_> = upload_rects(rects).iter().map(px_rect).collect();
            stage(&regions)
        }
    }
}

/// The most rectangles that one upload copies.
// Keep sparse updates sparse even when more than 16 small regions arrive.
const MAX_UPLOAD_RECTS: usize = 64;

/// `damage` as pairwise disjoint rectangles that cover the same pixels, the regions of one
/// copy, which must not write a texel twice (VUID-vkCmdCopyBufferToImage-pRegions-12483):
/// each rectangle less the ones before it, so the staging holds each damaged pixel once.
/// Damage that this splits into more than [`MAX_UPLOAD_RECTS`] rectangles is its bounding
/// rectangle instead, which lies within the damage's rows and so within the pixels given.
/// Empty rectangles are dropped.
fn upload_rects(damage: &[Rect<i32, Buffer>]) -> Vec<Rect<i32, Buffer>> {
    let mut disjoint: Vec<Rect<i32, Buffer>> = Vec::new();
    for r in damage.iter().filter(|r| !r.is_empty()) {
        // The common disjoint case needs no subtraction or temporary vectors.
        if disjoint.iter().all(|old| old.intersection(r).is_none()) {
            if disjoint.len() == MAX_UPLOAD_RECTS {
                return bounding(damage).into_iter().collect();
            }
            disjoint.push(*r);
            continue;
        }
        let mut parts = vec![*r];
        for before in &disjoint {
            if parts.is_empty() {
                break;
            }
            if before.intersection(r).is_none() {
                continue;
            }
            parts = parts.iter().flat_map(|p| subtract(p, before)).collect();
            if disjoint.len() + parts.len() > MAX_UPLOAD_RECTS {
                return bounding(damage).into_iter().collect();
            }
        }
        disjoint.extend(parts);
    }
    disjoint
}

/// The parts of `r` outside `cut`: at most four disjoint rectangles.
fn subtract(r: &Rect<i32, Buffer>, cut: &Rect<i32, Buffer>) -> Vec<Rect<i32, Buffer>> {
    let Some(i) = r.intersection(cut) else {
        return vec![*r];
    };
    [
        (r.left(), r.top(), r.right(), i.top()),
        (r.left(), i.bottom(), r.right(), r.bottom()),
        (r.left(), i.top(), i.left(), i.bottom()),
        (i.right(), i.top(), r.right(), i.bottom()),
    ]
    .into_iter()
    .filter_map(|(l, t, rt, b)| Rect::from_edges(l, t, rt, b).ok())
    .filter(|part| !part.is_empty())
    .collect()
}

/// The smallest rectangle that holds every non-empty rectangle of `rects`.
fn bounding(rects: &[Rect<i32, Buffer>]) -> Option<Rect<i32, Buffer>> {
    rects
        .iter()
        .filter(|r| !r.is_empty())
        .map(|r| (r.left(), r.top(), r.right(), r.bottom()))
        .reduce(|(l, t, r, b), (l2, t2, r2, b2)| (l.min(l2), t.min(t2), r.max(r2), b.max(b2)))
        .and_then(|(l, t, r, b)| Rect::from_edges(l, t, r, b).ok())
}

/// `r` as pixels of an image. A valid rectangle has non-negative width and height.
fn px_rect(r: &Rect<i32, Buffer>) -> PxRect {
    PxRect {
        x: r.left(),
        y: r.top(),
        width: r.width().unsigned_abs(),
        height: r.height().unsigned_abs(),
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Buffer, Rect};

    use super::{MAX_UPLOAD_RECTS, upload_rects};

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Buffer> {
        Rect::from_edges(l, t, r, b).expect("a valid rectangle")
    }

    fn area(rects: &[Rect<i32, Buffer>]) -> i64 {
        rects
            .iter()
            .map(|r| i64::from(r.width()) * i64::from(r.height()))
            .sum()
    }

    fn covers(rects: &[Rect<i32, Buffer>], x: i32, y: i32) -> bool {
        rects
            .iter()
            .any(|r| (r.left()..r.right()).contains(&x) && (r.top()..r.bottom()).contains(&y))
    }

    /// `rects` are not empty, pairwise disjoint, at most `MAX_UPLOAD_RECTS`, and cover
    /// exactly the pixels of `damage`.
    fn assert_disjoint_cover(
        what: &str,
        damage: &[Rect<i32, Buffer>],
        rects: &[Rect<i32, Buffer>],
    ) {
        assert!(rects.len() <= MAX_UPLOAD_RECTS, "{what}: {rects:?}");
        for (i, r) in rects.iter().enumerate() {
            assert!(!r.is_empty(), "{what}: {rects:?}");
            for other in &rects[..i] {
                assert!(!r.intersects(other), "{what}: {r:?} and {other:?} overlap");
            }
        }
        for y in -1..=130 {
            for x in -1..=260 {
                assert_eq!(
                    covers(rects, x, y),
                    covers(damage, x, y),
                    "{what}: pixel ({x}, {y}) of {rects:?}"
                );
            }
        }
    }

    /// B1-02: the rectangles of one upload are the regions of one copy, which must not
    /// write a texel twice; Smithay passes damage as committed, overlaps included.
    #[test]
    fn upload_rects_are_pairwise_disjoint_cover_the_damage_and_are_bounded() {
        let cases = [
            (
                "the same twice",
                vec![rect(0, 0, 64, 16), rect(0, 0, 64, 16)],
            ),
            ("one inside", vec![rect(0, 0, 64, 64), rect(8, 8, 16, 16)]),
            ("inside first", vec![rect(8, 8, 16, 16), rect(0, 0, 64, 64)]),
            (
                "a partial overlap",
                vec![rect(0, 0, 64, 16), rect(32, 8, 96, 24)],
            ),
            (
                "a chain",
                vec![
                    rect(0, 0, 20, 20),
                    rect(10, 10, 30, 30),
                    rect(20, 20, 40, 40),
                ],
            ),
            (
                "a cross",
                vec![rect(0, 40, 256, 48), rect(100, 0, 108, 128)],
            ),
            (
                "empty ones",
                vec![rect(4, 4, 4, 9), rect(0, 0, 2, 2), rect(1, 1, 1, 1)],
            ),
        ];
        for (what, damage) in cases {
            assert_disjoint_cover(what, &damage, &upload_rects(&damage));
        }

        let touching = [rect(0, 0, 4, 4), rect(4, 0, 8, 4), rect(0, 4, 8, 6)];
        assert_eq!(
            upload_rects(&touching),
            touching,
            "touching rectangles stay apart"
        );

        // Two strips that cross at one end: the union, not the bounding rectangle.
        let strips = [rect(0, 0, 1000, 10), rect(0, 0, 10, 1000)];
        assert_eq!(area(&upload_rects(&strips)), 10_000 + 9_900);
    }

    #[test]
    fn single_region_uploads_preserve_offsets_and_skip_empty_damage() {
        for input in [vec![], vec![rect(1, 2, 1, 5)], vec![rect(3, 5, 8, 12)]] {
            let expected: Vec<_> = upload_rects(&input).iter().map(super::px_rect).collect();
            super::with_regions(&input, |regions| assert_eq!(regions, expected));
        }
    }

    #[test]
    fn sparse_updates_do_not_upload_the_gap_between_tiles() {
        let tiles: Vec<_> = (0..32)
            .map(|i| rect(i * 100, i * 50, i * 100 + 4, i * 50 + 4))
            .collect();
        assert_eq!(upload_rects(&tiles), tiles);
    }

    /// Hostile damage stays bounded: overlapping near-whole rectangles cost no more than
    /// the texture, and pieces past `MAX_UPLOAD_RECTS` become the damage's bounding
    /// rectangle.
    #[test]
    fn upload_rects_of_hostile_damage_are_bounded() {
        let (a, b) = (rect(0, 0, 255, 64), rect(1, 0, 256, 64));
        let alternating: Vec<_> = (0..10_000)
            .map(|i| if i % 2 == 0 { a } else { b })
            .collect();
        let rects = upload_rects(&alternating);
        assert_disjoint_cover("alternating", &[a, b], &rects);
        assert!(area(&rects) <= 256 * 64, "{rects:?}");

        let scattered: Vec<_> = (0..=MAX_UPLOAD_RECTS as i32)
            .map(|i| rect(i * 4, i % 3, i * 4 + 2, i % 3 + 2))
            .collect();
        let bounding = rect(0, 0, MAX_UPLOAD_RECTS as i32 * 4 + 2, 4);
        assert_eq!(upload_rects(&scattered), [bounding]);
        assert!(upload_rects(&[]).is_empty());
    }
}
