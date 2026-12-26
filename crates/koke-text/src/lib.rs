// SPDX-License-Identifier: GPL-3.0-or-later
//! Text for kokeWM's UI tree: a run of text set with fonts on one line in logical px, then
//! rasterized per scale on the CPU as premultiplied RGBA8 (ADR-031 decisions 3, 18–21; m6-plan
//! 3 の 26, 3 の 36–38).
//!
//! - [`FontLibrary`]: which fonts load, the generic families' names, and the locale (CJK by
//!   the language subtag: `ja-JP` sets kanji in Noto Sans CJK JP). The fonts are those a
//!   [`FontMatcher`] orders for each style, or all of a directory's or the system's, which
//!   the built-in fallback chain chooses among.
//! - [`FontMatcher`]: what the caller gives to choose the fonts as the desktop's configuration
//!   does; this crate reads the files it names and asks nothing of the desktop itself.
//! - [`Typesetter`]: shapes runs (with the ellipsis and the fallback) into a bounded cache and
//!   rasterizes a shape at a scale (`raster(run, scale)`): its glyphs in a color, or a text
//!   shadow's mask of them ([`RasterPaint`], [`ShadowSpec`]; m8-plan 3.1). It is slow to make
//!   (it loads the fonts) and does the work on the calling thread.
//! - [`TextWorker`]: the main loop's handle on a [`Typesetter`] that lives on a thread of its
//!   own. Requests are bounded and the latest of a slot replaces the older ones; results come
//!   back with their request and font epoch and are taken within a budget ([`TextWorker::poll`]);
//!   [`TextWorker::measure`] answers a layout from what came back.
//! - [`LearnedMeasures`]: what came back, as a layout measures it: the main loop's in the
//!   [`TextWorker`], and copies elsewhere (the layout worker's) that apply each poll's
//!   [`MeasureDiff`] ([`TextWorker::last_learned`]) in order and measure alike.
//! - [`RasterCache`]: the CPU rasters the main loop holds, shared by reference count, the
//!   unreferenced ones in an LRU.
//!
//! cosmic-text is an implementation detail: no type of it is in this API. Colors are the
//! blend space's encoded values (BT.709, gamma 2.2; the UI's colors are SDR: m6-plan 3 の 35),
//! straight alpha in a [`RasterSpec`], premultiplied in a [`TextRaster`].

mod cache;
mod coverage;
mod emoji;
mod faces;
mod fonts;
mod glyphs;
mod matching;
mod measures;
mod raster;
mod shadow;
mod shape;
mod style;
mod worker;

pub use cache::{NoRoom, RasterCache, RasterCacheLimits, RasterUsage};
pub use fonts::{Families, FontEpoch, FontLibrary};
pub use matching::{FontFace, FontMatcher, FontQuery, MatchError};
pub use measures::{LearnedMeasures, MeasureDiff};
pub use raster::{
    MAX_RASTER_PIXELS, MAX_RASTER_SIDE, RasterError, RasterKey, RasterPaint, RasterSpec, RowBand,
    TextRaster,
};
pub use shadow::ShadowSpec;
pub use shape::{FaceSpan, ShapeId, ShapeKey, ShapeMetrics, Typesetter, TypesetterLimits};
pub use style::{FontFamily, Overflow, TextStyle};
pub use worker::{
    Accounts, Bound, FontsLoaded, Measure, Polled, RequestId, SlotKey, TextError, TextRequest,
    TextResult, TextWorker, Usage, Wake, WorkerLimits,
};
