// SPDX-License-Identifier: GPL-3.0-or-later
//! `debug ui` (m6-plan 3 の 49, I3; ADR-031 decision 29): what each mapped toplevel's
//! decoration shows, and the decorations' counts, read from what holds them
//! ([`ShowsDecorations`]: the `State`, whose `app::ui` holds the windows' decorations, their
//! motion, the draw path's cut and the last good copy), with the live cursors' rasters'
//! ([`cursor_counts`]; m8-plan 3.2). Titles never leave kokeWM: the text form names a title by
//! its length.
//!
//! A window's text form comes in pages of at most [`TEXT_PAGE`] bytes, cut at a character's
//! boundary (CP-M6-3 G5-2): the form of a tree within the limits may be longer than a line
//! (an app_id is not cut, nor counted against them), and cutting the form would break its
//! one shape (3 の 49). A page names its revision, and the next page's start
//! (`text_next`); a page asked of a revision the window no longer shows is refused, so that
//! the pages a client joins are of one form.

#[cfg(test)]
mod tests;

use koke_ipc::{ErrorCode, Response, TextPage, reply};

use crate::app::State;
use crate::app::cursor::pictures::RasterCounts;
use crate::app::ui::drive::DecorationCounts;
use crate::app::ui::entity::Shown;
use crate::app::ui::last_good::LastGoodCounts;
use crate::app::ui::playback::PlayCounts;
use crate::app::ui::windows::UiCounts;
use crate::wm::WindowId;

/// The bytes of a page of a text form: with JSON's escapes (6 bytes for a byte at worst) and
/// the rest of the answer, a page's answer stays within a line (`koke_ipc::MAX_LINE`, 1 MiB).
pub(super) const TEXT_PAGE: usize = 128 << 10;

/// What `debug ui` reads of the windows' decorations.
pub(crate) trait ShowsDecorations {
    /// What `window` shows; `None` for a window it holds no decoration of.
    fn shown(&self, window: WindowId) -> Option<&Shown>;

    /// The counts of every window's decoration, by name, in the order `debug ui` gives them.
    fn counts(&self) -> Vec<(&'static str, u64)>;
}

/// A mapped toplevel as `debug ui` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Mapped {
    /// Its identifier (`debug toplevels`').
    pub(super) id: String,
    /// Its app_id.
    pub(super) app_id: String,
    /// Its window, while mapped.
    pub(super) window: Option<WindowId>,
}

/// Why a page of a text form is not given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PageRefused {
    /// The window shows another revision now (`None`: none).
    Moved {
        window: String,
        asked: u64,
        shows: Option<u64>,
    },
    /// The page would start past the form's end, or inside a character.
    NoStart { from: u64 },
}

impl PageRefused {
    /// The error answer that says so.
    fn answer(&self) -> Response {
        match self {
            Self::Moved {
                window,
                asked,
                shows,
            } => Response::error(
                ErrorCode::Refused,
                format!(
                    "window {window:?} shows {} now, not revision {asked}: ask again from its \
                     first page",
                    shows.map_or_else(|| "no revision".to_owned(), |r| format!("revision {r}"))
                ),
            ),
            Self::NoStart { from } => Response::error(
                ErrorCode::BadRequest,
                format!("no page of the text form starts at byte {from}"),
            ),
        }
    }
}

/// The answer of `debug ui` for `toplevels` (all of them mapped, in order): with `window`,
/// that one alone (`not_found` when none has its identifier) and the page `page` of its text
/// form (the first without one); else each of them, without a text form.
pub(super) fn answer(
    decorations: Option<&dyn ShowsDecorations>,
    mut toplevels: Vec<Mapped>,
    window: Option<String>,
    page: Option<TextPage>,
) -> Response {
    if let Some(window) = &window {
        toplevels.retain(|toplevel| toplevel.id == *window);
        if toplevels.is_empty() {
            return Response::error(
                ErrorCode::NotFound,
                format!("no mapped window has the identifier {window:?}"),
            );
        }
    }
    let text = window.is_some().then_some(page);
    match ui(decorations, &toplevels, text) {
        Ok(ui) => Response::ok(&ui),
        Err(refused) => refused.answer(),
    }
}

/// The answer of `debug ui` for `toplevels`: each with what `decorations` holds of it (all
/// `unknown` without decorations), and the page of its text form if `text` (`Some(None)`: the
/// first page).
pub(super) fn ui(
    decorations: Option<&dyn ShowsDecorations>,
    toplevels: &[Mapped],
    text: Option<Option<TextPage>>,
) -> Result<reply::Ui, PageRefused> {
    let counts = decorations
        .map(ShowsDecorations::counts)
        .unwrap_or_default()
        .into_iter()
        .map(|(name, value)| reply::UiCount {
            name: name.into(),
            value,
        })
        .collect();
    let windows = toplevels
        .iter()
        .map(|toplevel| {
            let shown = decorations
                .zip(toplevel.window)
                .and_then(|(decorations, window)| decorations.shown(window));
            window(toplevel, shown, text)
        })
        .collect::<Result<_, _>>()?;
    Ok(reply::Ui { counts, windows })
}

/// What `toplevel` shows (`shown`; `None`: unknown), with the page of its text form if `text`
/// (see [`ui`]).
fn window(
    toplevel: &Mapped,
    shown: Option<&Shown>,
    text: Option<Option<TextPage>>,
) -> Result<reply::UiWindow, PageRefused> {
    let revision = shown.and_then(Shown::revision);
    let insets = shown.map(Shown::insets).unwrap_or_default();
    let shows = revision.map(|r| r.id().get());
    if let Some(Some(page)) = text
        && shows != Some(page.revision)
    {
        return Err(PageRefused::Moved {
            window: toplevel.id.clone(),
            asked: page.revision,
            shows,
        });
    }
    let (text, text_next) = match (revision, text) {
        (Some(revision), Some(page)) => {
            let form = revision.describe();
            let from = page.map_or(0, |page| page.from);
            let (piece, next) = text_page(&form, from)?;
            (Some(piece.to_owned()), next)
        }
        _ => (None, None),
    };
    Ok(reply::UiWindow {
        id: toplevel.id.clone(),
        app_id: toplevel.app_id.clone(),
        shows: match shown {
            None => "unknown",
            Some(Shown::Bare) => "bare",
            Some(Shown::Emergency) => "emergency",
            Some(Shown::Decorated { .. }) => "decorated",
        }
        .into(),
        revision: revision.map(|r| r.id().get()),
        insets: reply::UiInsets {
            top: insets.top,
            right: insets.right,
            bottom: insets.bottom,
            left: insets.left,
        },
        nodes: revision.map_or(0, |r| r.tree().len() as u64),
        text,
        text_next,
    })
}

/// The page of `form` that starts at byte `from`: at most [`TEXT_PAGE`] bytes, cut back to a
/// character's boundary, and where the next page starts (`None`: this one ends the form).
fn text_page(form: &str, from: u64) -> Result<(&str, Option<u64>), PageRefused> {
    let start = usize::try_from(from)
        .ok()
        .filter(|&start| start <= form.len() && form.is_char_boundary(start))
        .ok_or(PageRefused::NoStart { from })?;
    let mut end = start.saturating_add(TEXT_PAGE).min(form.len());
    while !form.is_char_boundary(end) {
        end -= 1;
    }
    let next = (end < form.len()).then_some(end as u64);
    Ok((&form[start..end], next))
}

impl ShowsDecorations for State {
    fn shown(&self, window: WindowId) -> Option<&Shown> {
        self.decoration_windows().shown(window)
    }

    fn counts(&self) -> Vec<(&'static str, u64)> {
        let mut counts = named_counts(&self.decoration_counts());
        counts.extend(cursor_counts(&self.cursor_raster_counts()));
        counts
    }
}

/// The live cursors' rasters' counts by the names `debug ui` gives them (m8-plan 3.2): the
/// rasters made, the requests skipped (a later one took their place), the longest raster in µs,
/// and the last raster's work in px·item.
pub(super) fn cursor_counts(counts: &RasterCounts) -> [(&'static str, u64); 4] {
    let RasterCounts {
        rasters,
        skipped,
        longest_us,
        walked,
    } = *counts;
    [
        ("cursor_rasters", rasters),
        ("cursor_rasters_skipped", skipped),
        ("cursor_raster_longest_us", longest_us),
        ("cursor_raster_walked", walked),
    ]
}

/// `counts` by the names `debug ui` gives them, in its order: the windows' holdings and
/// refusals, the motion's, the pieces the draw path cut for a frame's draw operations, the
/// text shadows' masks not made, and the last good copy's (none for a session that keeps no copy). Every count is told: a
/// count added there must be named here.
pub(super) fn named_counts(counts: &DecorationCounts) -> Vec<(&'static str, u64)> {
    let DecorationCounts {
        windows,
        motion,
        cut,
        text_shadows_dropped,
        last_good,
    } = *counts;
    let UiCounts {
        held,
        refused,
        diffs_over_cap,
    } = windows;
    let PlayCounts {
        moving,
        tracks,
        bindings,
        fading,
        jumped,
        tracks_jumped,
        bindings_held,
    } = motion;
    let mut named = vec![
        ("nodes", held.nodes as u64),
        ("regions", held.regions as u64),
        ("refused", refused),
        ("diffs_over_cap", diffs_over_cap),
        ("moving", moving as u64),
        ("tracks", tracks as u64),
        ("bindings", bindings as u64),
        ("fading", fading as u64),
        ("motions_jumped", jumped),
        ("tracks_jumped", tracks_jumped),
        ("bindings_held", bindings_held),
        ("ops_cut", cut),
        ("text_shadows_dropped", text_shadows_dropped),
    ];
    if let Some(LastGoodCounts {
        disabled,
        bytes,
        writes,
        unusable,
        too_large,
        not_default,
        failed,
    }) = last_good
    {
        named.extend([
            ("copy_disabled", u64::from(disabled)),
            ("copy_bytes", bytes),
            ("copy_writes", writes),
            ("copy_unusable", unusable),
            ("copy_too_large", too_large),
            ("copy_not_default", not_default),
            ("copy_failed", failed),
        ]);
    }
    named
}
