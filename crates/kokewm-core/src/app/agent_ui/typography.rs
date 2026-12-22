// SPDX-License-Identifier: GPL-3.0-or-later
//! The consent controls' texts, set in real fonts by a text worker of their own, so that no
//! amount of a policy's text delays them. An output's texts come all in fonts or not at all:
//! until every line is there (or when one cannot be), the caller draws the built-in bitmap
//! font, which needs neither fonts nor the worker.
//!
//! The worker starts with the first use and then stays: ending it would wait for the fonts
//! it may be loading.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use koke_geom::Scale120;
use koke_text::{
    Bound, Families, FontFamily, FontLibrary, Overflow, RasterPaint, RasterSpec, SlotKey,
    TextRequest, TextResult, TextStyle, TextWorker, Wake, WorkerLimits,
};

use super::template::PANEL;
use crate::app::ui::text_cache::worker::{session_fonts_in, session_locale};
use crate::elements::scanout::ScanoutTexture;
use crate::input::OutputId;

#[cfg(test)]
mod tests;

/// One line's text, and what the bitmap font says in its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Phrase {
    pub(super) native: String,
    pub(super) ascii: String,
}

impl Phrase {
    /// A text of ours in the UI's language and in English.
    pub(super) fn fixed(native: impl Into<String>, ascii: impl Into<String>) -> Self {
        Self {
            native: native.into(),
            ascii: ascii.into(),
        }
    }

    /// A name someone else chose: nothing in it can hide or reorder what is shown.
    pub(super) fn outside(text: &str) -> Self {
        let end = text.char_indices().nth(NAME_MAX).map(|(end, _)| end);
        let mut native = visible(&text[..end.unwrap_or(text.len())]);
        let mut ascii: String = (native.chars())
            .map(|c| if c.is_ascii() { c } else { '?' })
            .collect();
        if end.is_some() {
            native.push('…');
            ascii.push_str("...");
        }
        Self { native, ascii }
    }
}

/// The most characters of a name someone else chose, past what a line shows: a longer one
/// would hold up the worker's other lines.
const NAME_MAX: usize = 256;

/// `text` without the characters that draw nothing or change their neighbors' order: each
/// shows as `?` (a line break as a space, a variation selector not at all).
fn visible(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}'))
        .map(|c| match c {
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => ' ',
            '\u{AD}'
            | '\u{34F}'
            | '\u{61C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}' => '?',
            c if c.is_control() => '?',
            c => c,
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    Title,
    /// An app's name.
    Name,
    Body,
    Caption,
    Button,
}

impl Role {
    fn look(self) -> (f32, u16) {
        let types = &PANEL.types;
        let look = match self {
            Role::Title => types.title,
            Role::Name => types.name,
            Role::Body => types.body,
            Role::Caption => types.caption,
            Role::Button => types.button,
        };
        (look.size, look.weight)
    }

    fn style(self) -> TextStyle {
        let (size, weight) = self.look();
        TextStyle::new(FontFamily::SansSerif, size, weight, Overflow::Ellipsis)
    }

    /// The font's size in logical px.
    pub(super) fn size(self) -> f64 {
        self.look().0.into()
    }

    /// A line's height in logical px.
    pub(super) fn line_height(self) -> f64 {
        self.style().line_height().into()
    }
}

/// What may happen to a line that its room or the fonts cannot show whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fit {
    /// It ends with `…`, and falls back to its ASCII form for characters no font has.
    Ellipsis,
    /// It must be read in full: else the whole set is refused.
    Whole,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct TextLine {
    pub(super) phrase: Phrase,
    pub(super) role: Role,
    /// The room in logical px.
    pub(super) room: f64,
    pub(super) fit: Fit,
}

/// Every text an output's controls may show until they change (all of a countdown's digits,
/// say: another set starts from the bitmap font again).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct TextSet {
    pub(super) scale: Scale120,
    pub(super) lines: Vec<TextLine>,
}

#[derive(Debug, Clone)]
pub(super) enum Typeset {
    /// The set's lines in their order.
    Fonts(Vec<Rc<SetLine>>),
    /// Draw the built-in font.
    Bitmap(BitmapReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BitmapReason {
    Loading,
    NoFonts,
    MissingGlyph,
    Overflow,
    WorkerGone,
}

/// A line in fonts: white, to be tinted, one texel a physical px. Its sizes are logical.
#[derive(Debug)]
pub(super) struct SetLine {
    /// Clones share one upload.
    pub(super) texture: ScanoutTexture,
    pub(super) width: f64,
    pub(super) height: f64,
}

/// What one shape and raster are of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LineKey {
    text: String,
    style: TextStyle,
    room: u32,
    scale: Scale120,
}

impl LineKey {
    fn new(text: &str, line: &TextLine, scale: Scale120) -> Self {
        Self {
            text: visible(text),
            style: line.role.style(),
            room: (line.room.max(0.) as f32).to_bits(),
            scale,
        }
    }

    fn request(&self) -> TextRequest {
        TextRequest {
            text: self.text.clone(),
            style: self.style.clone(),
            max_width: f32::from_bits(self.room),
            raster: Some(RasterSpec {
                scale: self.scale,
                paint: RasterPaint::Color([255; 4]),
                subpixel_x: 0,
            }),
        }
    }
}

#[derive(Debug)]
enum Line {
    /// Asked for in this run of the worker's.
    Asked(u32),
    Set {
        line: Rc<SetLine>,
        ellipsized: bool,
    },
    /// It cannot be set. Not asked for again until the fonts change or no set names it: a
    /// line that fails each time would keep the loop busy.
    Missing,
}

#[derive(Debug)]
struct Shown {
    set: TextSet,
    /// What the caller was last told.
    typeset: Typeset,
}

#[derive(Default)]
pub(crate) struct Typography {
    /// What the worker starts with (none: the session's).
    fonts: Option<FontLibrary>,
    wake: Option<Wake>,
    worker: Option<TextWorker>,
    /// Why no line can be set, whatever it says.
    refused: Option<BitmapReason>,
    /// The worker's end changed what an output shows, and no poll told of it yet.
    ended: bool,
    loaded: bool,
    next_run: u32,
    lines: HashMap<LineKey, Line>,
    outputs: BTreeMap<OutputId, Shown>,
}

impl std::fmt::Debug for Typography {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Typography")
            .field("started", &self.worker.is_some())
            .field("refused", &self.refused)
            .field("lines", &self.lines.len())
            .finish_non_exhaustive()
    }
}

/// Room for every line at once: a poll takes all there is, and nothing is dropped.
fn limits() -> WorkerLimits {
    let room = Bound {
        count: 1024,
        bytes: 32 << 20,
    };
    WorkerLimits {
        requests: room,
        results: room,
        take: room,
        ..WorkerLimits::default()
    }
}

impl Typography {
    /// The worker calls `wake` when [`Self::poll`] has something to take. Set before its start.
    pub(crate) fn set_wake(&mut self, wake: Wake) {
        self.wake = Some(wake);
    }

    /// The texts are set in `fonts` from now on. What is on screen may stay until
    /// [`Self::poll`] tells of the new ones.
    pub(crate) fn set_fonts(&mut self, fonts: FontLibrary) {
        let Some(worker) = &mut self.worker else {
            self.fonts = Some(fonts);
            return;
        };
        worker.load_fonts(fonts);
        for line in self.lines.values() {
            if let Line::Asked(run) = line {
                worker.cancel(slot(*run));
            }
        }
        self.lines.clear();
        self.loaded = false;
        if self.refused == Some(BitmapReason::NoFonts) {
            self.refused = None;
        }
        for id in self.outputs.keys().copied().collect::<Vec<_>>() {
            let typeset = self.resolve(id);
            self.tell(id, typeset);
        }
    }

    /// Starts loading the fonts, so that the first texts need not wait for them.
    pub(crate) fn prewarm(&mut self) {
        if self.worker.is_some() || self.refused.is_some() {
            return;
        }
        let fonts = (self.fonts.take()).unwrap_or_else(|| consent_fonts(Families::default(), None));
        let wake = self.wake.clone().unwrap_or_else(|| Arc::new(|| {}));
        match TextWorker::spawn_waking(fonts, limits(), wake) {
            Ok(worker) => self.worker = Some(worker),
            Err(e) => {
                tracing::warn!(%e, "the agent controls stay in the built-in font");
                self.refused = Some(BitmapReason::WorkerGone);
            }
        }
    }

    /// `set` as `output` can show it now; what is missing is asked for. Never waits.
    pub(super) fn typeset(&mut self, output: OutputId, set: &TextSet) -> Typeset {
        self.prewarm();
        self.look_at_worker();
        if let Some(shown) = self.outputs.get(&output)
            && shown.set == *set
        {
            return shown.typeset.clone();
        }
        let shown = Shown {
            set: set.clone(),
            typeset: Typeset::Bitmap(BitmapReason::Loading),
        };
        self.outputs.insert(output, shown);
        let typeset = self.resolve(output);
        self.tell(output, typeset.clone());
        self.forget_unused();
        typeset
    }

    /// Whether the fonts are there and only a set's lines are being made: a matter of ms.
    pub(super) fn settling(&self) -> bool {
        self.loaded
            && self.refused.is_none()
            && (self.outputs.values())
                .any(|s| matches!(s.typeset, Typeset::Bitmap(BitmapReason::Loading)))
    }

    /// Takes what the worker made, once a loop. Whether an output's texts changed how they
    /// are to be drawn.
    pub(crate) fn poll(&mut self) -> bool {
        let Some(worker) = &mut self.worker else {
            return false;
        };
        let polled = worker.poll();
        let mut news = !polled.results.is_empty() || !polled.dropped.is_empty();
        if let Some(fonts) = polled.fonts {
            // An older load's news may come while a newer one is asked for: its results
            // are dropped, and only settling() is early.
            self.loaded = true;
            if fonts.faces == 0 {
                self.refused.get_or_insert(BitmapReason::NoFonts);
            } else if self.refused == Some(BitmapReason::NoFonts) {
                self.refused = None;
            }
            news = true;
        }
        for result in polled.results {
            self.take(result);
        }
        let dropped: HashSet<u32> = polled.dropped.iter().map(|slot| slot.run).collect();
        for line in self.lines.values_mut() {
            if matches!(line, Line::Asked(run) if dropped.contains(run)) {
                *line = Line::Missing;
            }
        }
        let changed = news && self.settle();
        self.look_at_worker();
        std::mem::take(&mut self.ended) || changed
    }

    /// Lets go of the texts of the outputs that are not `live`.
    pub(crate) fn retain(&mut self, live: impl Fn(OutputId) -> bool) {
        let before = self.outputs.len();
        self.outputs.retain(|&id, _| live(id));
        if self.outputs.len() != before {
            self.forget_unused();
        }
    }

    /// Gives up on a worker that ended. The next [`Self::poll`] tells, and the loop is woken
    /// for it: this may be a frame's look, the last before the loop waits.
    fn look_at_worker(&mut self) {
        if self.refused == Some(BitmapReason::WorkerGone)
            || self.worker.as_ref().is_none_or(TextWorker::is_alive)
        {
            return;
        }
        tracing::warn!("the agent controls' text worker stopped: using the built-in font");
        self.refused = Some(BitmapReason::WorkerGone);
        if self.settle() {
            self.ended = true;
            if let Some(wake) = &self.wake {
                wake();
            }
        }
    }

    /// Looks at every output's set again; whether one is to be drawn otherwise.
    fn settle(&mut self) -> bool {
        let mut changed = false;
        for id in self.outputs.keys().copied().collect::<Vec<_>>() {
            let typeset = self.resolve(id);
            changed |= self.tell(id, typeset);
        }
        changed
    }

    fn tell(&mut self, id: OutputId, typeset: Typeset) -> bool {
        let Some(shown) = self.outputs.get_mut(&id) else {
            return false;
        };
        let same = match (&shown.typeset, &typeset) {
            (Typeset::Bitmap(a), Typeset::Bitmap(b)) => a == b,
            (Typeset::Fonts(a), Typeset::Fonts(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Rc::ptr_eq(a, b))
            }
            _ => false,
        };
        shown.typeset = typeset;
        !same
    }

    fn take(&mut self, result: TextResult) {
        let run = result.slot.run;
        let asked = (self.lines.iter_mut())
            .find(|(_, line)| matches!(line, Line::Asked(asked) if *asked == run));
        let Some((_, line)) = asked else {
            return;
        };
        let Some((_, raster)) = result.raster.filter(|_| !result.metrics.missing_glyphs) else {
            *line = Line::Missing;
            return;
        };
        *line = Line::Set {
            line: Rc::new(SetLine {
                texture: ScanoutTexture::new(Arc::new(raster)),
                width: result.metrics.width.into(),
                height: result.metrics.height.into(),
            }),
            ellipsized: result.metrics.ellipsized,
        };
    }

    /// The set of `id` from the lines there are, asking for the others.
    fn resolve(&mut self, id: OutputId) -> Typeset {
        if let Some(reason) = self.refused {
            return Typeset::Bitmap(reason);
        }
        let Some(shown) = self.outputs.get(&id) else {
            return Typeset::Bitmap(BitmapReason::Loading);
        };
        let Some(worker) = &mut self.worker else {
            return Typeset::Bitmap(BitmapReason::Loading);
        };
        let mut set = Vec::with_capacity(shown.set.lines.len());
        let mut refused = None;
        for wanted in &shown.set.lines {
            for key in forms(wanted, shown.set.scale) {
                let line = self.lines.entry(key.clone()).or_insert_with(|| {
                    let run = self.next_run;
                    self.next_run = run.wrapping_add(1);
                    worker.request(slot(run), key.request());
                    Line::Asked(run)
                });
                match line {
                    Line::Missing if wanted.fit == Fit::Ellipsis => continue,
                    Line::Missing => refused = refused.or(Some(BitmapReason::MissingGlyph)),
                    Line::Set {
                        ellipsized: true, ..
                    } if wanted.fit == Fit::Whole => {
                        refused = refused.or(Some(BitmapReason::Overflow));
                    }
                    Line::Set { line, .. } => set.push(line.clone()),
                    Line::Asked(_) => {}
                }
                break;
            }
        }
        if let Some(reason) = refused {
            Typeset::Bitmap(reason)
        } else if set.len() == shown.set.lines.len() {
            Typeset::Fonts(set)
        } else if self.all_answered(id) {
            Typeset::Bitmap(BitmapReason::MissingGlyph)
        } else {
            Typeset::Bitmap(BitmapReason::Loading)
        }
    }

    /// Whether no line of `id`'s set is still asked for.
    fn all_answered(&self, id: OutputId) -> bool {
        self.outputs.get(&id).is_some_and(|shown| {
            (shown.set.lines.iter())
                .flat_map(|line| forms(line, shown.set.scale))
                .all(|key| !matches!(self.lines.get(&key), Some(Line::Asked(_))))
        })
    }

    /// Drops the lines no output's set names, and what was asked for them.
    fn forget_unused(&mut self) {
        let used: HashSet<LineKey> = (self.outputs.values())
            .flat_map(|s| s.set.lines.iter().map(|line| (line, s.set.scale)))
            .flat_map(|(line, scale)| forms(line, scale))
            .collect();
        let worker = &mut self.worker;
        self.lines.retain(|key, line| {
            let keep = used.contains(key);
            if let (false, Line::Asked(run), Some(worker)) = (keep, line, worker.as_mut()) {
                worker.cancel(slot(*run));
            }
            keep
        });
    }
}

/// What `line` may be set as, the preferred first.
fn forms(line: &TextLine, scale: Scale120) -> impl Iterator<Item = LineKey> {
    let native = LineKey::new(&line.phrase.native, line, scale);
    let ascii = (line.fit == Fit::Ellipsis)
        .then(|| LineKey::new(&line.phrase.ascii, line, scale))
        .filter(|ascii| *ascii != native);
    std::iter::once(native).chain(ascii)
}

fn slot(run: u32) -> SlotKey {
    SlotKey { owner: 0, run }
}

/// The locale whose language the controls speak: the messages'.
pub(super) fn ui_locale() -> String {
    messages_locale(|name| std::env::var(name).ok())
}

fn messages_locale(var: impl Fn(&str) -> Option<String>) -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(var)
        .find(|v| !v.is_empty())
        .unwrap_or_else(|| "en_US.UTF-8".to_owned())
}

/// The controls' fonts: the session's, with Japanese Han forms while the controls speak
/// Japanese, whatever the character locale.
pub(crate) fn consent_fonts(families: Families, dir: Option<&Path>) -> FontLibrary {
    session_fonts_in(
        &fonts_locale(|name| std::env::var(name).ok()),
        families,
        dir,
    )
}

fn fonts_locale(var: impl Fn(&str) -> Option<String>) -> String {
    let messages = messages_locale(&var);
    if messages.starts_with("ja") {
        messages
    } else {
        session_locale(var)
    }
}
