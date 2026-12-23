// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies the pixels of a client's shm buffer out of its pool, and a capture's pixels into
//! it: the two audited `unsafe` copies of kokewm-core (ADR-014; the write is M3 C2's).
//!
//! Smithay lends a pool only as a raw pointer, valid while `with_buffer_contents` runs, and
//! the client may write the pool at any time. `ShmBuffer::copy_rows` copies each row it is
//! given (or whole rows at once, where the buffer has no padding between them), straight
//! into its destination (the staging memory of the upload, m3-plan Z4), with one
//! `ptr::copy_nonoverlapping` after checking the bytes against the buffer and the pool's
//! length, inside that closure: the pointer never leaves it and no reference into the pool
//! is ever made. Only a row's pixels are read, never the padding of its stride.
//!
//! `ShmBuffer::of` enters the closure on its own before: the size and format it reads decide
//! which texture and staging memory the copy fills, and making those calls Vulkan, allocates
//! and may panic, none of which belongs inside Smithay's guard.
//!
//! A copy past the end of a pool's file, which its client truncated, is `BadMap`, and the
//! client is sent `wl_shm.invalid_fd`, which disconnects it; until the disconnect is
//! processed the pool reads as zeros. Why the copy survives the fault is in `copy_rows`.
//!
//! A pool may be up to 2 GiB, mostly unbacked: `ShmBuffer::check_size` refuses a buffer
//! that no texture of the device can hold before its pool is read.

use std::ptr;
use std::sync::atomic::{Ordering, compiler_fence};

use koke_gpu::StagingRow;
use koke_render::ShmFormat;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::{Buffer, Size};
use smithay::wayland::shm::{
    BufferAccessError, BufferData, shm_format_to_fourcc, with_buffer_contents,
    with_buffer_contents_mut,
};

use crate::vk_smithay::error::VkSmithayError;
use crate::vk_smithay::formats::shm_format;

/// The bytes of a pixel of every memory format.
const BYTES_PER_PIXEL: usize = 4;

/// Pixels to write into a buffer's row `y` from column `x` ([`ShmBuffer::write_rows`]).
#[derive(Debug)]
pub(super) struct SourceRow<'a> {
    pub(super) x: u32,
    pub(super) y: u32,
    pub(super) bytes: &'a [u8],
}

/// An shm buffer of a format that memory textures can have.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShmBuffer {
    pub(super) format: DrmFourcc,
    pub(crate) layout: ShmFormat,
    pub(crate) size: Size<i32, Buffer>,
    pub(super) stride: u32,
}

/// Where a buffer's rows lie in its pool, checked to lie inside it: `height` rows of
/// `stride` bytes from `offset`, each starting with `row` bytes of pixels.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct PoolRows {
    offset: usize,
    stride: usize,
    row: usize,
    height: usize,
}

impl PoolRows {
    /// The offset in the pool of the `len` bytes of row `y` from column `x`, if they are
    /// pixels of the buffer: a part of that row or, from column 0 of rows without padding,
    /// that row and the ones after it. Never panics.
    fn span(&self, x: u32, y: u32, len: usize) -> Option<usize> {
        let x = usize::try_from(x).ok()?.checked_mul(BYTES_PER_PIXEL)?;
        let y = usize::try_from(y).ok()?;
        let rows = if x == 0 && self.row == self.stride {
            self.height.checked_sub(y)?
        } else {
            1
        };
        let within = y < self.height && x.checked_add(len)? <= self.row.checked_mul(rows)?;
        let start = self
            .offset
            .checked_add(y.checked_mul(self.stride)?)?
            .checked_add(x)?;
        within.then_some(start)
    }
}

impl ShmBuffer {
    /// The description of `buffer`. An error if it is not an shm buffer, if its format is
    /// not one of the memory formats, or if its stride is negative.
    pub(crate) fn of(buffer: &WlBuffer) -> Result<Self, VkSmithayError> {
        let data = with_buffer_contents(buffer, |_, _, data| data)?;
        let format = shm_format_to_fourcc(data.format)
            .ok_or(VkSmithayError::UnsupportedShmFormat(data.format))?;
        let layout = shm_format(format).ok_or(VkSmithayError::UnsupportedFormat {
            fourcc: format,
            modifier: smithay::backend::allocator::Modifier::Linear,
        })?;
        let stride = u32::try_from(data.stride).map_err(|_| VkSmithayError::InvalidSize)?;
        Ok(Self {
            format,
            layout,
            size: (data.width, data.height).into(),
            stride,
        })
    }

    /// Refuses (`ShmTooLarge`) a buffer that no texture of the device can hold: one wider
    /// or taller than `max` (the device's largest texture). It reads no pool, so it comes
    /// before [`copy_rows`](Self::copy_rows). What a copy stages is then bounded too: the
    /// pixels of the buffer's rows (`width * 4` bytes a row, whatever the stride), each
    /// once.
    pub(super) fn check_size(&self, max: (u32, u32)) -> Result<(), VkSmithayError> {
        let fits = |edge: i32, max: u32| u32::try_from(edge).is_ok_and(|edge| edge <= max);
        if fits(self.size.w, max.0) && fits(self.size.h, max.1) {
            return Ok(());
        }
        Err(VkSmithayError::ShmTooLarge {
            width: self.size.w,
            height: self.size.h,
            max,
        })
    }

    /// Copies a bounded image into an owned, tightly packed slice, omitting stride padding.
    pub(crate) fn copy_packed(
        &self,
        buffer: &WlBuffer,
        pixels: &mut [u8],
    ) -> Result<(), VkSmithayError> {
        let stride = usize::try_from(self.size.w)
            .ok()
            .and_then(|width| width.checked_mul(BYTES_PER_PIXEL))
            .filter(|&stride| stride > 0)
            .ok_or(VkSmithayError::InvalidSize)?;
        let height = u32::try_from(self.size.h).map_err(|_| VkSmithayError::InvalidSize)?;
        if stride.checked_mul(height as usize) != Some(pixels.len()) || height == 0 {
            return Err(VkSmithayError::InvalidSize);
        }
        let piece = if self.stride as usize == stride {
            pixels.len()
        } else {
            stride
        };
        let mut rows = (0..height)
            .zip(pixels.chunks_exact_mut(piece))
            .map(|(y, bytes)| StagingRow { x: 0, y, bytes });
        self.copy_rows(buffer, &mut rows)
    }

    /// Copies into each of `rows` the pixels of `buffer` (this buffer) at that row and
    /// column: the row's `bytes.len()` bytes, which may go on over the next rows of a buffer
    /// without padding. An error if a row is not within the buffer's pixels or if the client truncated the pool (`BadMap`; Smithay then disconnects the
    /// client); the rows may then hold anything. A caller checks the size first
    /// ([`check_size`](Self::check_size)). `rows` must not panic (`koke_gpu::StagingRows`
    /// never does): they are iterated inside Smithay's guard.
    #[allow(
        unsafe_code,
        reason = "ADR-014: the one audited copy out of a client's shm pool"
    )]
    pub(super) fn copy_rows(
        &self,
        buffer: &WlBuffer,
        mut rows: &mut dyn Iterator<Item = StagingRow<'_>>,
    ) -> Result<(), VkSmithayError> {
        with_buffer_contents(buffer, |pool, pool_len, data| {
            // Nothing in this closure may panic: Smithay does not reset its SIGBUS guard on
            // unwinding.
            let layout = self.pool_rows(&data, pool_len)?;
            // The fences keep every copy between Smithay's setting and resetting of its SIGBUS
            // guard, those before a row that is refused too.
            compiler_fence(Ordering::SeqCst);
            let copied = Iterator::try_for_each(&mut rows, |StagingRow { x, y, bytes }| {
                let len = bytes.len();
                let start = layout.span(x, y, len)?;
                if start.checked_add(len)? > pool_len {
                    return None;
                }
                let from = pool.wrapping_add(start);
                // SAFETY:
                // - `pool` and `pool_len` are what `with_buffer_contents` passed to this
                //   closure, used on this thread before it returns. Smithay holds the pool's
                //   read lock, so the pool is not mapped again, and `pool_len` bytes are
                //   mapped at `pool`.
                // - The check above puts `start..start + len` inside `0..pool_len`. The
                //   destination is the `len` bytes of `bytes`, a unique borrow of the
                //   upload's staging memory (koke-gpu's mapping of a buffer of this
                //   process), which does not overlap the pool.
                // - If the client truncated its file, the copy raises SIGBUS. Smithay's guard
                //   (for this thread and this pool's addresses only) maps anonymous zero
                //   pages over the pool and the copy finishes; `with_buffer_contents` then
                //   returns `BadMap` after the closure and the upload is dropped unstaged.
                //   So the copy must not move to another thread.
                // - Concurrent writes come from another process, outside Rust's memory
                //   model. No reference into the pool is made and the source is read once
                //   (never read again or compared), so a concurrent write can only tear
                //   pixels; `u8` has no invalid values.
                unsafe { ptr::copy_nonoverlapping(from, bytes.as_mut_ptr(), len) };
                Some(())
            });
            compiler_fence(Ordering::SeqCst);
            copied
        })?
        .ok_or(BufferAccessError::BadMap)?;
        Ok(())
    }

    /// Writes each of `rows` into `buffer` (this buffer) at that row and column: the row's
    /// `bytes.len()` bytes, `copy_rows`'s counterpart for a capture's frame (ADR-010 decision
    /// 12). An error if a row is not within the buffer's pixels or if the client truncated
    /// the pool (`BadMap`; Smithay then disconnects the client); the rows written before
    /// stay. `rows` must not panic: they are iterated inside Smithay's guard.
    #[allow(
        unsafe_code,
        reason = "ADR-014: the one audited copy into a client's shm pool"
    )]
    pub(super) fn write_rows(
        &self,
        buffer: &WlBuffer,
        mut rows: &mut dyn Iterator<Item = SourceRow<'_>>,
    ) -> Result<(), VkSmithayError> {
        with_buffer_contents_mut(buffer, |pool, pool_len, data| {
            // Nothing in this closure may panic: Smithay does not reset its SIGBUS guard on
            // unwinding.
            let layout = self.pool_rows(&data, pool_len)?;
            // The fences keep every copy between Smithay's setting and resetting of its SIGBUS
            // guard, those before a row that is refused too.
            compiler_fence(Ordering::SeqCst);
            let copied = Iterator::try_for_each(&mut rows, |SourceRow { x, y, bytes }| {
                let len = bytes.len();
                let start = layout.span(x, y, len)?;
                if start.checked_add(len)? > pool_len {
                    return None;
                }
                let to = pool.wrapping_add(start);
                // SAFETY:
                // - `pool` and `pool_len` are what `with_buffer_contents_mut` passed to this
                //   closure, used on this thread before it returns. Smithay holds the pool's
                //   lock, so the pool is not mapped again, and `pool_len` bytes are mapped at
                //   `pool`, writable (a client's pool is mapped shared and read-write).
                // - The check above puts `start..start + len` inside `0..pool_len`. The source
                //   is the `len` bytes of `bytes`, a borrow of a readback buffer of this
                //   process (koke-gpu's mapping), which does not overlap the pool.
                // - If the client truncated its file, the copy raises SIGBUS. Smithay's guard
                //   (for this thread and this pool's addresses only) maps anonymous zero
                //   pages over the pool and the copy finishes into them;
                //   `with_buffer_contents_mut` then returns `BadMap` after the closure and
                //   the frame fails. So the copy must not move to another thread.
                // - Concurrent accesses come from another process, outside Rust's memory
                //   model. No reference into the pool is made and the pool is only written,
                //   never read back, so a concurrent access can only tear the client's own
                //   pixels.
                unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), to, len) };
                Some(())
            });
            compiler_fence(Ordering::SeqCst);
            copied
        })?
        .ok_or(BufferAccessError::BadMap)?;
        Ok(())
    }

    /// Where `data`'s rows lie in a pool of `pool_len` bytes, if the whole buffer lies
    /// inside it and its rows of pixels fit its stride. Never panics.
    fn pool_rows(&self, data: &BufferData, pool_len: usize) -> Option<PoolRows> {
        let offset = usize::try_from(data.offset).ok()?;
        let stride = usize::try_from(self.stride).ok()?;
        let height = usize::try_from(self.size.h).ok()?;
        let row = usize::try_from(self.size.w)
            .ok()?
            .checked_mul(BYTES_PER_PIXEL)?;
        let fits = row <= stride && offset.checked_add(stride.checked_mul(height)?)? <= pool_len;
        fits.then_some(PoolRows {
            offset,
            stride,
            row,
            height,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fmt;
    use std::hint::black_box;
    use std::time::{Duration, Instant};

    use koke_gpu::StagingRow;
    use smithay::backend::allocator::Fourcc as DrmFourcc;
    use smithay::backend::renderer::utils::with_renderer_surface_state;
    use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
    use smithay::reexports::wayland_server::protocol::wl_shm;
    use smithay::wayland::shm::{BufferAccessError, BufferData, with_buffer_contents};
    use wayland_client::backend::WaylandError;

    use super::{PoolRows, ShmBuffer};
    use crate::testkit::client::{
        ClientError, PATTERN_OFFSET, PATTERN_POOL_LEN, PATTERN_STRIDE, ShmContents, pattern_byte,
    };
    use crate::testkit::fixture::{Fixture, FixtureError};
    use crate::vk_smithay::error::VkSmithayError;

    fn buffer(w: i32, h: i32, stride: u32) -> ShmBuffer {
        ShmBuffer {
            format: DrmFourcc::Argb8888,
            layout: koke_render::ShmFormat::Argb8888,
            size: (w, h).into(),
            stride,
        }
    }

    fn data(offset: i32) -> BufferData {
        BufferData {
            offset,
            width: 4,
            height: 3,
            stride: 20,
            format: wl_shm::Format::Argb8888,
        }
    }

    /// The buffer that the fixture's only toplevel committed last.
    fn committed_buffer(fixture: &Fixture) -> WlBuffer {
        let (_, record) = fixture
            .state()
            .windows()
            .iter()
            .next()
            .expect("the toplevel");
        let surface = record
            .window()
            .toplevel()
            .expect("a Wayland toplevel")
            .wl_surface()
            .clone();
        with_renderer_surface_state(&surface, |s| s.buffer().map(|b| WlBuffer::clone(b)))
            .flatten()
            .expect("the committed buffer")
    }

    /// A rectangle of an image in pixels: x, y, width, height.
    type Px = (u32, u32, u32, u32);

    /// The rows of `rects` (each rectangle's rows from the top, `width * 4` bytes each)
    /// laid out in `bytes`, as an upload's staging memory hands them out.
    fn rows<'a>(bytes: &'a mut [u8], rects: &[Px]) -> Vec<StagingRow<'a>> {
        let mut rest = bytes;
        let mut rows = Vec::new();
        for &(x, y, w, h) in rects {
            for line in 0..h {
                let (row, tail) = std::mem::take(&mut rest).split_at_mut(w as usize * 4);
                rest = tail;
                rows.push(StagingRow {
                    x,
                    y: y + line,
                    bytes: row,
                });
            }
        }
        rows
    }

    /// The bytes of `rects` of a [`ShmContents::Pattern`] buffer, laid out as [`rows`].
    fn pattern_pixels(rects: &[Px]) -> Vec<u8> {
        let (offset, stride) = (PATTERN_OFFSET as usize, PATTERN_STRIDE as usize);
        rects
            .iter()
            .flat_map(|&(x, y, w, h)| {
                (y..y + h).flat_map(move |row| {
                    let start = offset + row as usize * stride + x as usize * 4;
                    (start..start + w as usize * 4).map(pattern_byte)
                })
            })
            .collect()
    }

    /// Copies `rects` of `wl_buffer` as an upload would, into new memory.
    fn copied(
        shm: &ShmBuffer,
        wl_buffer: &WlBuffer,
        rects: &[Px],
    ) -> Result<Vec<u8>, VkSmithayError> {
        let len = rects
            .iter()
            .map(|&(_, _, w, h)| w as usize * 4 * h as usize)
            .sum();
        let mut bytes = vec![0xee; len];
        shm.copy_rows(wl_buffer, &mut rows(&mut bytes, rects).into_iter())?;
        Ok(bytes)
    }

    /// The median of reads of `bytes` each.
    struct ReadRate {
        bytes: usize,
        median: Duration,
        reads: usize,
    }

    impl ReadRate {
        /// Of the timed `reads`, each of `bytes`.
        ///
        /// # Panics
        /// If there are no reads.
        fn of(bytes: usize, reads: &[Duration]) -> Self {
            let mut sorted = reads.to_vec();
            sorted.sort_unstable();
            Self {
                bytes,
                median: sorted[sorted.len() / 2],
                reads: sorted.len(),
            }
        }
    }

    impl fmt::Display for ReadRate {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                f,
                "{:.2} GB/s, {:.3} ms a read (median of {})",
                self.bytes as f64 / self.median.as_secs_f64() / 1e9,
                self.median.as_secs_f64() * 1e3,
                self.reads
            )
        }
    }

    #[test]
    fn a_read_rate_is_the_median_read() {
        let reads = [3, 1, 2].map(Duration::from_millis);
        let rate = ReadRate::of(8_000_000, &reads);
        assert_eq!(rate.to_string(), "4.00 GB/s, 2.000 ms a read (median of 3)");
    }

    #[test]
    fn the_buffer_must_lie_in_the_pool_and_its_rows_fit_the_stride() {
        assert_eq!(
            buffer(4, 3, 20).pool_rows(&data(8), 68),
            Some(PoolRows {
                offset: 8,
                stride: 20,
                row: 16,
                height: 3
            })
        );
        assert_eq!(
            buffer(4, 3, 20).pool_rows(&data(9), 68),
            None,
            "past the pool"
        );
        assert_eq!(
            buffer(6, 3, 20).pool_rows(&data(0), 68),
            None,
            "rows wider than the stride"
        );
        assert_eq!(buffer(4, 3, 20).pool_rows(&data(-1), 68), None);
    }

    /// A row's bytes are pixels of the buffer: within its height, and from its column to
    /// at most the end of the row's pixels (never the stride's padding).
    #[test]
    fn a_row_is_a_part_of_the_buffers_pixels() {
        let rows = buffer(4, 3, 20)
            .pool_rows(&data(8), 68)
            .expect("in the pool");
        assert_eq!(rows.span(0, 0, 16), Some(8));
        assert_eq!(rows.span(1, 2, 12), Some(8 + 40 + 4));
        assert_eq!(rows.span(3, 1, 4), Some(8 + 20 + 12));
        assert_eq!(rows.span(0, 1, 0), Some(28), "no bytes");
        assert_eq!(rows.span(1, 0, 16), None, "into the padding");
        assert_eq!(rows.span(4, 0, 4), None, "past the last column");
        assert_eq!(rows.span(0, 3, 4), None, "past the last row");
        assert_eq!(
            rows.span(u32::MAX, u32::MAX, usize::MAX),
            None,
            "without a panic"
        );
    }

    /// Rows without padding follow each other in the pool, so from column 0 bytes may go on
    /// over the next rows, to the last one's end.
    #[test]
    fn rows_without_padding_are_one_span() {
        let rows = buffer(5, 3, 20)
            .pool_rows(&data(8), 68)
            .expect("in the pool");
        assert_eq!(rows.span(0, 0, 60), Some(8));
        assert_eq!(rows.span(0, 1, 40), Some(8 + 20));
        assert_eq!(rows.span(0, 1, 41), None, "past the last row");
        assert_eq!(rows.span(1, 0, 20), None, "a part of a row ends with it");
        assert_eq!(rows.span(0, 3, 0), None, "past the last row");
        let padded = buffer(4, 3, 20)
            .pool_rows(&data(8), 68)
            .expect("in the pool");
        assert_eq!(padded.span(0, 0, 32), None, "padding lies between the rows");
    }

    /// B2-01: before the pool is read, a buffer is refused if no texture of the device can
    /// hold it. A narrow buffer of a huge stride is not refused: its copy stages its pixels
    /// alone (`width * 4` bytes a row), so a sparse pool of 2 GiB costs 64 KiB.
    #[test]
    fn a_buffer_past_the_largest_texture_is_refused() {
        const MAX: (u32, u32) = (16384, 16384);
        let too_large =
            |r: Result<(), VkSmithayError>| matches!(r, Err(VkSmithayError::ShmTooLarge { .. }));
        assert!(buffer(1, 16384, 131_068).check_size(MAX).is_ok());
        assert!(buffer(16384, 16384, 65536).check_size(MAX).is_ok());
        assert!(too_large(buffer(16385, 1, 65540).check_size(MAX)));
        assert!(too_large(buffer(1, 16385, 4).check_size(MAX)));
    }

    /// The test client's patterned shm buffer: 64x48 ARGB8888 at a pool offset that is not
    /// a row boundary, with padded rows; every pool byte is distinct from its neighbours.
    /// Rows of rectangles of any shape are copied straight, each from its own place.
    #[test]
    fn rows_of_a_client_buffer_are_copied() {
        let mut fixture = Fixture::new().expect("the headless compositor");
        let mut client = fixture.connect().expect("a client");
        fixture
            .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
            .expect("a toplevel with an shm buffer");
        let wl_buffer = committed_buffer(&fixture);
        let shm = ShmBuffer::of(&wl_buffer).expect("an shm buffer");
        assert_eq!(shm, buffer(64, 48, PATTERN_STRIDE as u32));

        for rects in [
            vec![(0, 0, 64, 48)],
            vec![(2, 10, 5, 2)],
            vec![(63, 0, 1, 48), (0, 47, 63, 1)],
            vec![(10, 46, 54, 2), (0, 0, 1, 1)],
            vec![],
        ] {
            let bytes = copied(&shm, &wl_buffer, &rects).expect("readable");
            assert!(bytes == pattern_pixels(&rects), "{rects:?}");
        }
        assert!(
            copied(&shm, &wl_buffer, &[(0, 47, 64, 2)]).is_err(),
            "past the last row"
        );
        assert!(
            copied(&shm, &wl_buffer, &[(60, 0, 5, 1)]).is_err(),
            "past the last column, into the stride's padding"
        );
    }

    /// A buffer without padding is copied in one piece, or in pieces of whole rows, and a
    /// piece that faults past the end of a truncated pool is `BadMap` like a row.
    #[test]
    fn a_client_buffer_without_padding_is_copied_in_one_piece() {
        const WIDTH: i32 = 100;
        const HEIGHT: i32 = 60;
        let mut fixture = Fixture::new().expect("the headless compositor");
        let mut client = fixture.connect().expect("a client");
        let contents = ShmContents::SizedPattern {
            width: WIDTH,
            height: HEIGHT,
        };
        let toplevel = fixture
            .map_toplevel_with(&mut client, contents, |_, _| Ok(()))
            .expect("a toplevel with an shm buffer");
        let wl_buffer = committed_buffer(&fixture);
        let shm = ShmBuffer::of(&wl_buffer).expect("an shm buffer");
        assert_eq!(shm, buffer(WIDTH, HEIGHT, WIDTH as u32 * 4), "no padding");
        let row = WIDTH as usize * 4;
        let expected: Vec<u8> = (0..row * HEIGHT as usize).map(pattern_byte).collect();

        let mut whole = vec![0; expected.len()];
        shm.copy_packed(&wl_buffer, &mut whole).expect("readable");
        let mut pieces = vec![0; 5 * row];
        let (three, two) = pieces.split_at_mut(3 * row);
        let rows = [(7, three), (58, two)].map(|(y, bytes)| StagingRow { x: 0, y, bytes });
        shm.copy_rows(&wl_buffer, &mut rows.into_iter())
            .expect("readable");

        assert!(whole == expected);
        assert!(pieces[..3 * row] == expected[7 * row..10 * row]);
        assert!(pieces[3 * row..] == expected[58 * row..]);

        client
            .truncate_shm_pool(toplevel, rustix::param::page_size() as u64)
            .expect("the pool's file is truncated");
        assert!(matches!(
            shm.copy_packed(&wl_buffer, &mut whole),
            Err(VkSmithayError::ShmAccess(BufferAccessError::BadMap))
        ));
    }

    /// Smithay maps a grown pool again, maybe at another address: a copy after the resize
    /// reads the buffer from the new mapping (no pointer is kept between copies). Rows past
    /// the buffer stay an error though they now lie inside the pool.
    #[test]
    fn a_buffer_is_copied_after_its_pool_grows() {
        let mut fixture = Fixture::new().expect("the headless compositor");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
            .expect("a toplevel with an shm buffer");
        let wl_buffer = committed_buffer(&fixture);
        let shm = ShmBuffer::of(&wl_buffer).expect("an shm buffer");
        let whole = [(0, 0, 64, 48)];
        let before = copied(&shm, &wl_buffer, &whole).expect("readable");

        client
            .grow_shm_pool(toplevel, 64 * PATTERN_POOL_LEN)
            .expect("the pool grows");
        fixture
            .roundtrip(&mut client)
            .expect("the resize is accepted");
        let pool_len = with_buffer_contents(&wl_buffer, |_, len, _| len).expect("an shm buffer");
        let after = copied(&shm, &wl_buffer, &whole).expect("readable");
        let past = copied(&shm, &wl_buffer, &[(0, 47, 64, 2)]);

        assert_eq!(
            pool_len,
            64 * PATTERN_POOL_LEN as usize,
            "the pool was mapped again"
        );
        assert!(before == pattern_pixels(&whole));
        assert!(after == before, "the same buffer after the resize");
        assert!(past.is_err(), "past the last row, inside the pool");
    }

    /// A client truncates its pool below the end of its buffer. The rows before the new end
    /// of the file are still copied; a copy past it faults into Smithay's `SIGBUS` guard,
    /// which is `BadMap`, and the client is told (`wl_shm.invalid_fd`).
    #[test]
    fn a_truncated_pool_is_bad_map_and_the_client_is_told() {
        let mut fixture = Fixture::new().expect("the headless compositor");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
            .expect("a toplevel with an shm buffer");
        let wl_buffer = committed_buffer(&fixture);
        let shm = ShmBuffer::of(&wl_buffer).expect("an shm buffer");
        let two_pages = 2 * rustix::param::page_size();
        client
            .truncate_shm_pool(toplevel, two_pages as u64)
            .expect("the pool's file is truncated");

        let head = copied(&shm, &wl_buffer, &[(0, 0, 64, 2)]);
        let whole = copied(&shm, &wl_buffer, &[(0, 0, 64, 48)]);
        let told = fixture.roundtrip(&mut client);

        assert!(
            head.expect("rows before the new end of the file") == pattern_pixels(&[(0, 0, 64, 2)]),
            "rows 0 and 1"
        );
        assert!(
            matches!(
                whole,
                Err(VkSmithayError::ShmAccess(BufferAccessError::BadMap))
            ),
            "the copy faults past the end of the file: {:?}",
            whole.map(|bytes| bytes.len())
        );
        match told {
            Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
                assert_eq!(e.code, wl_shm::Error::InvalidFd as u32, "{e}");
                assert_eq!(e.object_interface, "wl_buffer", "{e}");
            }
            other => panic!("the client must get a protocol error: {other:?}"),
        }
    }

    /// Writes `bytes` into `rects` of `wl_buffer` as a capture's delivery does (each
    /// rectangle's rows from the top, `width * 4` bytes each, taken from `bytes` in order).
    fn written(
        shm: &ShmBuffer,
        wl_buffer: &WlBuffer,
        rects: &[Px],
        bytes: &[u8],
    ) -> Result<(), VkSmithayError> {
        let mut rest = bytes;
        let mut rows = Vec::new();
        for &(x, y, w, h) in rects {
            for line in 0..h {
                let (row, tail) = rest.split_at(w as usize * 4);
                rest = tail;
                rows.push(super::SourceRow {
                    x,
                    y: y + line,
                    bytes: row,
                });
            }
        }
        shm.write_rows(wl_buffer, &mut rows.into_iter())
    }

    /// m3-plan C2 (ADR-010 decision 12): a capture's rows are written into the client's
    /// buffer, each at its own place, and nothing else of the pool changes; rows past the
    /// buffer's pixels are refused.
    #[test]
    fn rows_of_a_capture_are_written_into_a_client_buffer() {
        let mut fixture = Fixture::new().expect("the headless compositor");
        let mut client = fixture.connect().expect("a client");
        fixture
            .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
            .expect("a toplevel with an shm buffer");
        let wl_buffer = committed_buffer(&fixture);
        let shm = ShmBuffer::of(&wl_buffer).expect("an shm buffer");
        let whole = [(0, 0, 64, 48)];
        let rects = [(2, 10, 5, 2), (63, 0, 1, 48)];
        let len: usize = rects.iter().map(|&(_, _, w, h)| (w * h * 4) as usize).sum();
        let bytes: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();

        written(&shm, &wl_buffer, &rects, &bytes).expect("writable");

        let after = copied(&shm, &wl_buffer, &whole).expect("readable");
        let mut expected = pattern_pixels(&whole);
        let mut from = bytes.iter();
        for &(x, y, w, h) in &rects {
            for row in y..y + h {
                for byte in 0..w * 4 {
                    let at = (row * 64 * 4 + x * 4 + byte) as usize;
                    expected[at] = *from.next().expect("a byte");
                }
            }
        }
        assert!(
            after == expected,
            "the written rows and the pattern elsewhere"
        );
        assert!(
            written(&shm, &wl_buffer, &[(0, 47, 64, 2)], &[0; 64 * 2 * 4]).is_err(),
            "past the last row"
        );
        assert!(
            written(&shm, &wl_buffer, &[(60, 0, 5, 1)], &[0; 5 * 4]).is_err(),
            "into the stride's padding"
        );
    }

    /// A write past the end of a truncated pool faults into Smithay's `SIGBUS` guard, which
    /// is `BadMap`, and the client is told (`wl_shm.invalid_fd`).
    #[test]
    fn a_write_into_a_truncated_pool_is_bad_map() {
        let mut fixture = Fixture::new().expect("the headless compositor");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
            .expect("a toplevel with an shm buffer");
        let wl_buffer = committed_buffer(&fixture);
        let shm = ShmBuffer::of(&wl_buffer).expect("an shm buffer");
        let two_pages = 2 * rustix::param::page_size();
        client
            .truncate_shm_pool(toplevel, two_pages as u64)
            .expect("the pool's file is truncated");

        let whole = written(&shm, &wl_buffer, &[(0, 0, 64, 48)], &[7; 64 * 48 * 4]);
        let told = fixture.roundtrip(&mut client);

        assert!(
            matches!(
                whole,
                Err(VkSmithayError::ShmAccess(BufferAccessError::BadMap))
            ),
            "the write faults past the end of the file: {whole:?}"
        );
        match told {
            Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
                assert_eq!(e.code, wl_shm::Error::InvalidFd as u32, "{e}");
            }
            other => panic!("the client must get a protocol error: {other:?}"),
        }
    }

    /// The production copy, `copy_rows` of a whole ARGB8888 frame, timed `COPIES` times at
    /// 4K (3840x2160, 33.2 MB) and at the size a client draws a 4K output at scale 1.5
    /// (5120x2880, 59.0 MB): out of the test client's pool, a memfd that Smithay maps shared
    /// as a real client's pool, in one piece and row by row into reused memory, as uploads
    /// of a buffer without padding and of one with padding into reused staging memory do
    /// (m3-plan Z4). As anchors, a heap pool of the same size:
    /// `copy_from_slice` into a new zeroed buffer and into a reused one (as M1a acceptance
    /// 7 first measured them against the `/proc/self/mem` read), and `extend_from_slice`
    /// into a new buffer with capacity (a copy without the zero fill). Prints the rates.
    #[test]
    #[ignore = "measurement for ADR-014 (M1a stage 5, the shm copy); run with the user's \
                permission: `scripts/capped.sh --mem 8G -- cargo test --offline --release \
                -p kokewm-core --lib -- --ignored --exact \
                vk_smithay::renderer::shm::tests::measure_shm_copy --nocapture`"]
    #[allow(
        clippy::disallowed_methods,
        reason = "the measurement needs wall time; there is no Clock to inject"
    )]
    fn measure_shm_copy() {
        const COPIES: usize = 50;
        /// The median of `COPIES` timed calls of `copy`, each of `len` bytes; what a call
        /// returns is dropped after its timing.
        fn timed<T>(len: usize, mut copy: impl FnMut() -> T) -> ReadRate {
            let copies: Vec<Duration> = (0..COPIES)
                .map(|_| {
                    let start = Instant::now();
                    let copied = copy();
                    let elapsed = start.elapsed();
                    black_box(&copied);
                    elapsed
                })
                .collect();
            ReadRate::of(len, &copies)
        }

        let mut report = format!(
            "measure_shm_copy: ARGB8888, {COPIES} copies each, debug assertions {}",
            if cfg!(debug_assertions) { "on" } else { "off" }
        );
        for (width, height) in [(3840, 2160), (5120, 2880)] {
            let mut fixture = Fixture::new().expect("the headless compositor");
            let mut client = fixture.connect().expect("a client");
            fixture
                .map_toplevel_with(
                    &mut client,
                    ShmContents::SizedPattern { width, height },
                    |_, _| Ok(()),
                )
                .expect("a toplevel with a frame-sized shm buffer");
            let wl_buffer = committed_buffer(&fixture);
            let shm = ShmBuffer::of(&wl_buffer).expect("an shm buffer");
            let whole = [(0, 0, width.unsigned_abs(), height.unsigned_abs())];
            let len = usize::try_from(width * 4 * height).expect("a size");
            let heap: Vec<u8> = (0..len).map(pattern_byte).collect();
            let mut reused_buffer = vec![0; len];
            shm.copy_rows(
                &wl_buffer,
                &mut rows(&mut reused_buffer, &whole).into_iter(),
            )
            .expect("readable");
            assert!(reused_buffer == heap, "copy_rows copies the pool's bytes");

            let copy_rows = timed(len, || {
                shm.copy_rows(
                    &wl_buffer,
                    &mut rows(&mut reused_buffer, &whole).into_iter(),
                )
                .expect("readable");
            });
            let one_piece = timed(len, || {
                shm.copy_packed(&wl_buffer, &mut reused_buffer)
                    .expect("readable");
            });
            let zeroed = timed(len, || {
                let mut bytes = vec![0; len];
                bytes.copy_from_slice(&heap);
                bytes
            });
            let reused = timed(len, || {
                reused_buffer.copy_from_slice(&heap);
                black_box(&reused_buffer);
            });
            let extended = timed(len, || {
                let mut bytes = Vec::with_capacity(len);
                bytes.extend_from_slice(&heap);
                bytes
            });
            report += &format!(
                "\n{width}x{height}, {len} bytes a copy\n\
                 copy_rows (memfd pool, in one piece into reused memory): {one_piece}\n\
                 copy_rows (memfd pool, row by row into reused memory): {copy_rows}\n\
                 heap pool, copy_from_slice into a new zeroed buffer: {zeroed}\n\
                 heap pool, copy_from_slice into a reused buffer: {reused}\n\
                 heap pool, extend_from_slice into a new buffer with capacity: {extended}"
            );
        }
        println!("{report}");
    }
}
