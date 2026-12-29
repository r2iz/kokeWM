// SPDX-License-Identifier: GPL-3.0-or-later
//! A consumer of a video stream for tests (m3-plan 6.2: the private PipeWire's reader): it
//! takes the formats it is told, links itself to a producer's node (no session manager
//! links nodes in a test's PipeWire) and records each frame it reads (a buffer marked as
//! corrupted holds none, for it as for other consumers): its sequence number
//! and time, its damage, transform and cursor metadata, its size, and what its pixels show
//! (the first pixel and a sample of the frame on a grid) when its memory could be mapped
//! (memfds, and dmabufs the producer says are mappable): which sampled pixels changed since
//! the frame read before, and how many of those lie outside the frame's damage (none may:
//! the damage covers what changed). Safe pipewire-rs only.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use pipewire::core::CoreRc;
use pipewire::link::Link;
use pipewire::properties::properties;
use pipewire::registry::RegistryRc;
use pipewire::spa::buffer::meta::{MetaCursor, MetaHeader, MetaVideoDamage, Metadata};
use pipewire::spa::buffer::{ChunkFlags, Data};
use pipewire::spa::param::ParamType;
use pipewire::spa::pod::Pod;
use pipewire::spa::sys as spa_sys;
use pipewire::spa::utils::Direction;
use pipewire::stream::{StreamFlags, StreamListener, StreamRc, StreamState};
use pipewire::types::ObjectType;

use crate::format::{self, Memory, Negotiated, StreamOffer, VideoFormat};
use crate::{PipeWire, StreamError};

/// The pixels a frame's sample reads: every `step`th pixel of every `step`th row, the step
/// at least `SAMPLE_STEP` and large enough that at most about [`SAMPLES`] pixels are read
/// (cheap enough for a 4K stream at 60 Hz, and for a dmabuf mapped uncached).
const SAMPLE_STEP: usize = 8;
const SAMPLES: usize = 1024;

/// One frame a [`Reader`] read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadFrame {
    /// Its sequence number (`None` without a header).
    pub seq: Option<u64>,
    /// Its time, in nanoseconds (`None` without a header).
    pub pts_ns: Option<i64>,
    /// What changed (x, y, width, height), as its damage metadata says (`None` without
    /// one; empty: nothing).
    pub damage: Option<Vec<(i32, i32, u32, u32)>>,
    /// Its transform (`None` without the metadata).
    pub transform: Option<u32>,
    /// Its cursor metadata (`None` without one).
    pub cursor: Option<ReadCursor>,
    /// The bytes its first plane's chunk holds.
    pub size: u32,
    /// The bytes of its first pixel, when its memory could be mapped.
    pub first_pixel: Option<[u8; 4]>,
    /// A hash of its pixels sampled on a grid (every eighth pixel of every eighth row, or
    /// sparser for a large frame), when its memory could be mapped: frames that show
    /// different contents differ.
    pub sample: Option<u64>,
    /// How many sampled pixels changed since the frame read before (`None` for the first
    /// frame, one of another size, or one whose memory could not be mapped).
    pub changed: Option<usize>,
    /// How many of the [`Self::changed`] pixels lie outside the frame's damage (`None`
    /// without both).
    pub uncovered: Option<usize>,
    /// Where it shows the colors the reader looks for ([`Reader::look_for`]), in their order
    /// (none if its memory could not be mapped).
    pub colors: Vec<ColorShown>,
    /// Its buffer was written again while the reader had it.
    pub rewritten: bool,
}

/// Where a frame shows a color, all of its pixels looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorShown {
    /// How many pixels show it.
    pub pixels: usize,
    /// The rectangle about them (x, y, width, height), empty without one.
    pub within: (usize, usize, usize, usize),
}

/// The cursor metadata of a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadCursor {
    /// Its id: 0 (invalid) when the cursor is not on the frame.
    pub id: u32,
    /// Where its hotspot is in the frame.
    pub position: (i32, i32),
    /// Where the hotspot is in its image.
    pub hotspot: (i32, i32),
    /// Its image, on a frame that carries one.
    pub bitmap: Option<ReadBitmap>,
}

/// PipeWire's RGBA (`SPA_VIDEO_FORMAT_RGBA`), the format of the cursor images kokeWM
/// writes.
pub const BITMAP_RGBA: u32 = spa_sys::SPA_VIDEO_FORMAT_RGBA;

/// A cursor's image a frame carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadBitmap {
    /// Its format (`SPA_VIDEO_FORMAT_*`: [`BITMAP_RGBA`] for kokeWM's).
    pub format: u32,
    /// Its size, in pixels.
    pub width: u32,
    /// Its size, in pixels.
    pub height: u32,
    /// The bytes of a row.
    pub stride: i32,
    /// Its pixels (`None`: an invisible cursor's bitmap, without data).
    pub pixels: Option<Vec<u8>>,
}

/// A frame's transform metadata (pipewire-rs's own type needs a newer PipeWire feature).
#[repr(transparent)]
struct VideoTransform(spa_sys::spa_meta_videotransform);

impl Metadata for VideoTransform {
    const META_TYPE: u32 = spa_sys::SPA_META_VideoTransform;
}

/// Asks the daemon, over `pipewire`, to remove the object `id`, another client's.
///
/// # Errors
/// PipeWire cannot send it.
pub fn remove_global(pipewire: &PipeWire, id: u32) -> Result<(), StreamError> {
    let registry = (pipewire.core().get_registry())
        .map_err(|e| StreamError::pipewire("make a registry", e))?;
    (registry.destroy_global(id).into_result())
        .map(drop)
        .map_err(|e| StreamError::pipewire("remove an object", e.into()))
}

/// The output ports the daemon has, by the nodes they are on.
struct OutputPorts {
    by_node: Rc<RefCell<HashMap<u32, u32>>>,
    // Dropped before the registry it listens to.
    _listener: pipewire::registry::Listener,
    _registry: RegistryRc,
}

impl OutputPorts {
    fn follow(core: &CoreRc) -> Result<Self, StreamError> {
        let registry =
            (core.get_registry_rc()).map_err(|e| StreamError::pipewire("make a registry", e))?;
        let by_node: Rc<RefCell<HashMap<u32, u32>>> = Rc::default();
        let (came, went) = (Rc::clone(&by_node), Rc::clone(&by_node));
        let listener = registry
            .add_listener_local()
            .global(move |global| {
                let Some(props) = global.props.filter(|_| global.type_ == ObjectType::Port) else {
                    return;
                };
                let node = props.get(*pipewire::keys::NODE_ID);
                if let Some(node) = node.and_then(|node| node.parse().ok())
                    && props.get(*pipewire::keys::PORT_DIRECTION) == Some("out")
                {
                    came.borrow_mut().insert(node, global.id);
                }
            })
            .global_remove(move |id| went.borrow_mut().retain(|_, port| *port != id))
            .register();
        Ok(Self {
            by_node,
            _listener: listener,
            _registry: registry,
        })
    }
}

/// What a [`Reader`] saw so far.
#[derive(Debug, Default)]
struct Seen {
    frames: Vec<ReadFrame>,
    /// The colors looked for: their first three bytes.
    look_for: Vec<[u8; 3]>,
    /// The frames to read whose buffers do not go back.
    keeps: usize,
    /// How long the reader has each buffer.
    lingers: Duration,
    /// The sampled pixels of the frame read last.
    previous: Option<Grid>,
    format: Option<VideoFormat>,
    node: Option<u32>,
    streaming: bool,
    ended: Option<String>,
}

/// A test's consumer of one video stream.
pub struct Reader {
    seen: Rc<RefCell<Seen>>,
    link: Option<Link>,
    ports: OutputPorts,
    _listener: StreamListener<Rc<RefCell<Seen>>>,
    stream: StreamRc,
    pipewire: Rc<pipewire::core::CoreRc>,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader")
            .field("seen", &self.seen)
            .finish_non_exhaustive()
    }
}

impl Reader {
    /// A consumer named `name` on `pipewire` taking `accepts` (its formats as memfds, and as
    /// dmabufs of their modifiers when `dmabuf`; the cursor's metadata when it asks for
    /// it), not linked yet.
    ///
    /// # Errors
    /// PipeWire cannot make or connect the stream.
    pub fn new(
        pipewire: &PipeWire,
        name: &str,
        accepts: &StreamOffer,
        dmabuf: bool,
    ) -> Result<Self, StreamError> {
        let properties = properties! {
            *pipewire::keys::MEDIA_TYPE => "Video",
            *pipewire::keys::MEDIA_CATEGORY => "Capture",
            *pipewire::keys::MEDIA_ROLE => "Screen",
            *pipewire::keys::NODE_NAME => name,
        };
        let cursor = accepts.cursor;
        let core = pipewire.core();
        let stream = StreamRc::new(core.clone(), name, properties)
            .map_err(|e| StreamError::pipewire("make a reader", e))?;
        let seen = Rc::new(RefCell::new(Seen::default()));
        let listener = stream
            .add_local_listener_with_user_data(Rc::clone(&seen))
            .state_changed(|stream, seen, _, new| {
                let mut seen = seen.borrow_mut();
                match new {
                    StreamState::Paused => {
                        seen.node.get_or_insert(stream.node_id());
                        seen.streaming = false;
                    }
                    StreamState::Streaming => seen.streaming = true,
                    StreamState::Error(e) => seen.ended = Some(e),
                    StreamState::Unconnected => seen.ended = Some("unconnected".into()),
                    StreamState::Connecting => {}
                }
            })
            .param_changed(move |stream, seen, id, pod| {
                if id != ParamType::Format.as_raw() {
                    return;
                }
                let format = pod.and_then(|pod| match format::negotiated(pod.as_bytes()) {
                    Some(Negotiated::Fixed(format)) => Some(format),
                    _ => None,
                });
                seen.borrow_mut().format = format;
                if format.is_some() {
                    // A consumer gets the metadata it asks for.
                    let metas = format::meta_params(cursor);
                    let mut pods: Vec<&Pod> =
                        metas.iter().filter_map(|p| Pod::from_bytes(p)).collect();
                    let _ = stream.update_params(&mut pods);
                }
            })
            .process(|stream, seen| {
                while let Some(mut buffer) = stream.dequeue_buffer() {
                    let marked = |data: &Data| data.chunk().flags().contains(ChunkFlags::CORRUPTED);
                    if buffer.datas_mut().iter().any(marked) {
                        continue;
                    }
                    let header = buffer.find_meta::<MetaHeader>();
                    let seq = header.map(MetaHeader::seq);
                    let pts_ns = header.map(MetaHeader::pts);
                    let damage = buffer.find_meta::<MetaVideoDamage>().map(|damage| {
                        damage
                            .iter()
                            .map(|r| {
                                let (at, size) = (r.position(), r.size());
                                (at.x, at.y, size.width, size.height)
                            })
                            .collect()
                    });
                    let transform = buffer.find_meta::<VideoTransform>().map(|t| t.0.transform);
                    let cursor = buffer.find_meta::<MetaCursor>().map(read_cursor);
                    let format = seen.borrow().format;
                    let datas = buffer.datas_mut();
                    let Some(data) = datas.first_mut() else {
                        continue;
                    };
                    let size = data.chunk().size();
                    let offset = data.chunk().offset() as usize;
                    let stride = usize::try_from(data.chunk().stride()).unwrap_or(0);
                    let bytes = data.data().and_then(|bytes| bytes.get(offset..));
                    let first_pixel = bytes
                        .and_then(|bytes| bytes.get(..4))
                        .map(|b| [b[0], b[1], b[2], b[3]]);
                    let grid = bytes
                        .zip(format)
                        .and_then(|(bytes, format)| grid(bytes, stride, &format));
                    let lingers = seen.borrow().lingers;
                    std::thread::sleep(lingers);
                    let sample = grid.as_ref().map(|g| hash(&g.pixels));
                    let mut seen = seen.borrow_mut();
                    let colors = bytes
                        .zip(format)
                        .and_then(|(bytes, format)| shown(bytes, stride, &format, &seen.look_for))
                        .unwrap_or_default();
                    let now = bytes
                        .zip(format)
                        .and_then(|(bytes, format)| self::grid(bytes, stride, &format));
                    let rewritten = buffer.find_meta::<MetaHeader>().map(MetaHeader::seq) != seq
                        || now.map(|g| g.pixels) != grid.as_ref().map(|g| g.pixels.clone());
                    let compared = match (&seen.previous, &grid) {
                        (Some(before), Some(after)) if before.size == after.size => {
                            Some(compare(before, after, damage.as_deref()))
                        }
                        _ => None,
                    };
                    seen.previous = grid;
                    seen.frames.push(ReadFrame {
                        seq,
                        pts_ns,
                        damage,
                        transform,
                        cursor,
                        size,
                        first_pixel,
                        sample,
                        changed: compared.map(|c| c.0),
                        uncovered: compared.and_then(|c| c.1),
                        colors,
                        rewritten,
                    });
                    if let Some(keeps) = seen.keeps.checked_sub(1) {
                        seen.keeps = keeps;
                        std::mem::forget(buffer);
                    }
                }
            })
            .register()
            .map_err(|e| StreamError::pipewire("follow a reader", e))?;
        let params = format::consumer_formats(accepts, dmabuf);
        let mut pods: Vec<&Pod> = params.iter().filter_map(|p| Pod::from_bytes(p)).collect();
        stream
            .connect(Direction::Input, None, StreamFlags::MAP_BUFFERS, &mut pods)
            .map_err(|e| StreamError::pipewire("connect a reader", e))?;
        Ok(Self {
            seen,
            link: None,
            ports: OutputPorts::follow(core)?,
            _listener: listener,
            stream,
            pipewire: Rc::new(core.clone()),
        })
    }

    /// The reader's node, once placed.
    pub fn node(&self) -> Option<u32> {
        self.seen.borrow().node
    }

    /// Whether the reader's connection was told of an output port of the node `producer`.
    pub fn knows_port_of(&self, producer: u32) -> bool {
        self.ports.by_node.borrow().contains_key(&producer)
    }

    /// Links the producer's node `producer` to this reader (its node must be placed). A
    /// producer that has a consumer already gets another one only once this reader
    /// [knows its port](Self::knows_port_of): the daemon picks unlinked ports.
    ///
    /// # Errors
    /// The reader has no node yet, or PipeWire cannot make the link.
    pub fn link(&mut self, producer: u32) -> Result<(), StreamError> {
        let Some(node) = self.node() else {
            return Err(StreamError::Disconnected(
                "the reader has no node yet".into(),
            ));
        };
        let mut properties = properties! {
            *pipewire::keys::LINK_OUTPUT_NODE => producer.to_string(),
            *pipewire::keys::LINK_INPUT_NODE => node.to_string(),
            *pipewire::keys::OBJECT_LINGER => "false",
        };
        if let Some(port) = self.ports.by_node.borrow().get(&producer) {
            properties.insert(*pipewire::keys::LINK_OUTPUT_PORT, port.to_string());
        }
        let link = self
            .pipewire
            .create_object::<Link>("link-factory", &properties)
            .map_err(|e| StreamError::pipewire("link a reader", e))?;
        self.link = Some(link);
        Ok(())
    }

    /// Pauses the reader (it takes no frame), or lets it go on.
    ///
    /// # Errors
    /// PipeWire refused it.
    pub fn set_active(&self, active: bool) -> Result<(), StreamError> {
        self.stream
            .set_active(active)
            .map_err(|e| StreamError::pipewire("pause a reader", e))
    }

    /// Has the reader look at every pixel of the frames from now on for `colors`, the first
    /// three bytes of a pixel each ([`ReadFrame::colors`]).
    pub fn look_for(&self, colors: &[[u8; 3]]) {
        self.seen.borrow_mut().look_for = colors.to_vec();
    }

    /// Has the reader keep the buffers of the next `count` frames, never to give them back.
    pub fn keep(&self, count: usize) {
        self.seen.borrow_mut().keeps = count;
    }

    /// Has the reader take `time` over each frame from now on, with its buffer.
    pub fn linger(&self, time: Duration) {
        self.seen.borrow_mut().lingers = time;
    }

    /// The frames read since the last call.
    pub fn take_frames(&self) -> Vec<ReadFrame> {
        std::mem::take(&mut self.seen.borrow_mut().frames)
    }

    /// The format the reader took, while it has one.
    pub fn format(&self) -> Option<VideoFormat> {
        self.seen.borrow().format
    }

    /// Whether frames flow.
    pub fn streaming(&self) -> bool {
        self.seen.borrow().streaming
    }

    /// Why the reader ended, if it did.
    pub fn ended(&self) -> Option<String> {
        self.seen.borrow().ended.clone()
    }

    /// Whether the reader took dmabufs.
    pub fn takes_dmabufs(&self) -> bool {
        matches!(
            self.format(),
            Some(VideoFormat {
                memory: Memory::Dmabuf { .. },
                ..
            })
        )
    }
}

/// The cursor metadata `cursor`, with its image if it carries one.
fn read_cursor(cursor: &MetaCursor) -> ReadCursor {
    let (position, hotspot) = (cursor.position(), cursor.hotspot());
    ReadCursor {
        id: cursor.id(),
        position: (position.x, position.y),
        hotspot: (hotspot.x, hotspot.y),
        bitmap: cursor.bitmap().map(|bitmap| ReadBitmap {
            format: bitmap.format().0,
            width: bitmap.size().width,
            height: bitmap.size().height,
            stride: bitmap.stride(),
            pixels: bitmap.bitmap_data().map(<[u8]>::to_vec),
        }),
    }
}

/// A frame's pixels sampled on a grid.
#[derive(Debug)]
struct Grid {
    /// The frame's size.
    size: (u32, u32),
    /// Every `step`th pixel of every `step`th row, row by row.
    pixels: Vec<[u8; 4]>,
    step: usize,
}

/// The step of the grid of a frame of `width` × `height` pixels.
fn step(width: usize, height: usize) -> usize {
    let mut step = SAMPLE_STEP;
    while width.div_ceil(step) * height.div_ceil(step) > SAMPLES {
        step += SAMPLE_STEP;
    }
    step
}

/// The size in pixels of the frame `bytes` of `format`, rows `stride` bytes apart; `None` if
/// the bytes hold less than the frame.
fn whole(bytes: &[u8], stride: usize, format: &VideoFormat) -> Option<(usize, usize)> {
    let (width, height) = (format.width as usize, format.height as usize);
    let holds = stride >= width * 4 && bytes.len() >= stride * height.checked_sub(1)? + width * 4;
    holds.then_some((width, height))
}

/// Where the frame `bytes` of `format`, rows `stride` bytes apart, shows each of `colors`;
/// `None` if the bytes hold less than the frame.
fn shown(
    bytes: &[u8],
    stride: usize,
    format: &VideoFormat,
    colors: &[[u8; 3]],
) -> Option<Vec<ColorShown>> {
    let (width, height) = whole(bytes, stride, format)?;
    let of = |color: &[u8; 3]| {
        let (mut pixels, mut left, mut top, mut right, mut bottom) = (0, width, height, 0, 0);
        for (y, row) in bytes.chunks(stride).take(height).enumerate() {
            for (x, pixel) in row[..width * 4].chunks(4).enumerate() {
                if pixel[..3] == *color {
                    pixels += 1;
                    (left, top) = (left.min(x), top.min(y));
                    (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
                }
            }
        }
        let within = if pixels == 0 {
            (0, 0, 0, 0)
        } else {
            (left, top, right - left, bottom - top)
        };
        ColorShown { pixels, within }
    };
    Some(colors.iter().map(of).collect())
}

/// The pixels of the frame `bytes` of `format`, rows `stride` bytes apart, on the sample's
/// grid; `None` if the bytes hold less than the frame.
fn grid(bytes: &[u8], stride: usize, format: &VideoFormat) -> Option<Grid> {
    let (width, height) = whole(bytes, stride, format)?;
    let step = step(width, height);
    let mut pixels = Vec::new();
    for row in (0..height).step_by(step) {
        for column in (0..width).step_by(step) {
            let at = row * stride + column * 4;
            pixels.push([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        }
    }
    Some(Grid {
        size: (format.width, format.height),
        pixels,
        step,
    })
}

/// A hash (FNV-1a) of sampled pixels.
fn hash(pixels: &[[u8; 4]]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in pixels.iter().flatten() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// How many sampled pixels differ between `before` and `after` (of the same size), and
/// how many of those lie outside `damage` (`None` without it).
fn compare(
    before: &Grid,
    after: &Grid,
    damage: Option<&[(i32, i32, u32, u32)]>,
) -> (usize, Option<usize>) {
    let step = after.step;
    let columns = (after.size.0 as usize).div_ceil(step).max(1);
    let changed: Vec<(i64, i64)> = before
        .pixels
        .iter()
        .zip(&after.pixels)
        .enumerate()
        .filter(|(_, (b, a))| b != a)
        .map(|(i, _)| {
            let x = (i % columns) * step;
            let y = (i / columns) * step;
            (x as i64, y as i64)
        })
        .collect();
    let uncovered = damage.map(|rects| {
        changed
            .iter()
            .filter(|(x, y)| {
                !rects.iter().any(|&(rx, ry, w, h)| {
                    let (rx, ry) = (i64::from(rx), i64::from(ry));
                    *x >= rx && *x < rx + i64::from(w) && *y >= ry && *y < ry + i64::from(h)
                })
            })
            .count()
    });
    (changed.len(), uncovered)
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.link = None;
        let _ = self.stream.disconnect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16 × 16 XRGB frame of zeros, its pixel at (`x`, `y`) set to 1.
    fn frame(changed: Option<(usize, usize)>) -> Vec<u8> {
        let mut bytes = vec![0; 16 * 16 * 4];
        if let Some((x, y)) = changed {
            bytes[(y * 16 + x) * 4] = 1;
        }
        bytes
    }

    /// Every pixel counts, one off the sample's grid too.
    #[test]
    fn a_color_is_found_where_it_is_shown() {
        let format = VideoFormat {
            fourcc: crate::XRGB8888,
            width: 16,
            height: 16,
            max_fps: (60, 1),
            memory: Memory::Memfd,
        };
        let frame = frame(Some((3, 5)));
        let colors = [[1, 0, 0], [0; 3], [2, 0, 0]];
        let shown = shown(&frame, 64, &format, &colors).expect("a whole frame");
        let color = |pixels, within| ColorShown { pixels, within };
        assert_eq!(
            shown,
            [
                color(1, (3, 5, 1, 1)),
                color(16 * 16 - 1, (0, 0, 16, 16)),
                color(0, (0, 0, 0, 0)),
            ]
        );
    }

    /// The reader's oracle: a sampled pixel that changed is covered only by damage that
    /// holds it; pixels off the grid are not sampled.
    #[test]
    fn a_changed_sample_is_covered_by_damage_that_holds_it() {
        let format = VideoFormat {
            fourcc: crate::XRGB8888,
            width: 16,
            height: 16,
            max_fps: (60, 1),
            memory: Memory::Memfd,
        };
        let before = grid(&frame(None), 64, &format).expect("a grid");
        assert_eq!(
            before.pixels.len(),
            4,
            "every eighth pixel of every eighth row"
        );
        let after = grid(&frame(Some((8, 8))), 64, &format).expect("a grid");
        assert_eq!(compare(&before, &after, None), (1, None));
        assert_eq!(
            compare(&before, &after, Some(&[(8, 8, 1, 1)])),
            (1, Some(0))
        );
        assert_eq!(
            compare(&before, &after, Some(&[(0, 0, 8, 8)])),
            (1, Some(1))
        );
        assert_eq!(compare(&before, &after, Some(&[])), (1, Some(1)));
        let off_grid = grid(&frame(Some((9, 8))), 64, &format).expect("a grid");
        assert_eq!(compare(&before, &off_grid, Some(&[])), (0, Some(0)));
        assert_eq!(step(64, 48), 8);
        assert_eq!(step(1280, 720), 32, "about a thousand pixels at most");
        assert!(1280usize.div_ceil(32) * 720usize.div_ceil(32) <= SAMPLES);
        assert_ne!(hash(&before.pixels), hash(&after.pixels));
        assert!(
            grid(&frame(None)[..100], 64, &format).is_none(),
            "a short frame"
        );
    }
}
