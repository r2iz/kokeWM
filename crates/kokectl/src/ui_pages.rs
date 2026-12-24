// SPDX-License-Identifier: GPL-3.0-or-later
//! `debug ui WINDOW` (m6-plan 3 の 49; CP-M6-3 G5-2): kokeWM tells a window's text form in
//! pages of at most 128 KiB, so that every answer fits on a line, however long the form of a
//! tree within the limits; kokectl asks for each page of the revision the first one told, on
//! one connection, and joins them into one answer, as if it had come whole. A page of a
//! revision the window no longer shows is refused: kokectl starts again from the first page,
//! a few times. A page that is not the next of the same window's revision (its window, its
//! revision, or its next start not where it ends) is an answer kokectl does not understand,
//! not a refusal of kokeWM's (CP-M6-4 H5-2, H5-3), as is a first page of no window or of
//! several, or one that goes on without a revision (kokeWM answers a window named with that
//! one window, and tells a next start only with its revision; CP-M6-R R5-2).

#[cfg(test)]
mod tests;

use koke_ipc::reply::UiWindow;
use koke_ipc::reply::{self, Ui};
use koke_ipc::{ErrorCode, Request, Response, TextPage, Value, WindowSelector};

use crate::client::Conversation;

/// How many times kokectl starts again when the window's revision changes while it reads.
const ATTEMPTS: usize = 3;

/// How the pages of a text form end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum UiPagesEnd {
    /// kokeWM's answer, the pages joined into one (or its refusal) as if it had come whole.
    Answer(Response),
    /// A page that is not the next of the form kokectl joins: why.
    Malformed(&'static str),
}

/// The pages of one window's text form, joined as they come.
#[derive(Debug)]
pub(crate) struct UiPages {
    /// The window asked for: by its identifier once the first page told whose it is.
    window: WindowSelector,
    /// The answer of the first page, its text joined with the pages read since.
    joined: Option<Ui>,
    /// The starts left after this one.
    attempts_left: usize,
}

impl UiPages {
    /// The pages of `window`'s text form.
    pub(crate) fn of(window: WindowSelector) -> Self {
        Self {
            window,
            joined: None,
            attempts_left: ATTEMPTS - 1,
        }
    }

    /// The request of the first page.
    pub(crate) fn first(&self) -> Request {
        Request::DebugUi {
            window: Some(self.window.clone()),
            text_page: None,
        }
    }

    /// The request of the page of `revision` that starts at `from`.
    fn page(&self, revision: u64, from: u64) -> Request {
        Request::DebugUi {
            window: Some(self.window.clone()),
            text_page: Some(TextPage { revision, from }),
        }
    }

    /// The first page's answer whole, or the next page to ask.
    fn first_page(&mut self, payload: Value) -> Result<Request, UiPagesEnd> {
        let Ok(ui) = reply::decode::<Ui>(payload.clone()) else {
            return Err(UiPagesEnd::Answer(Response::Ok(payload)));
        };
        let [window] = ui.windows.as_slice() else {
            return Err(UiPagesEnd::Malformed(
                "its first page does not contain exactly one window",
            ));
        };
        if matches!(&self.window, WindowSelector::Id(id) if *id != window.id) {
            return Err(UiPagesEnd::Malformed("its first page is of another window"));
        }
        self.window = WindowSelector::Id(window.id.clone());
        match (window.revision, window.text_next) {
            (Some(revision), Some(from)) => {
                if next_start(window, 0) != Some(from) {
                    return Err(UiPagesEnd::Malformed(
                        "its next start is not where the page ends",
                    ));
                }
                let request = self.page(revision, from);
                self.joined = Some(ui);
                Ok(request)
            }
            (None, Some(_)) => Err(UiPagesEnd::Malformed(
                "its first page goes on without a revision",
            )),
            (_, None) => Err(UiPagesEnd::Answer(Response::Ok(payload))),
        }
    }

    /// A later page's answer: the joined answer once the last page is in, or the next page.
    fn later_page(&mut self, joined: Ui, payload: Value) -> Result<Request, UiPagesEnd> {
        let mut joined = joined;
        let page = reply::decode::<Ui>(payload)
            .ok()
            .and_then(|mut ui| ui.windows.pop().filter(|_| ui.windows.is_empty()));
        let window = &mut joined.windows[0];
        let (Some(page), Some(revision), Some(from)) = (page, window.revision, window.text_next)
        else {
            return Err(UiPagesEnd::Malformed("a later page is not one"));
        };
        if page.id != window.id || page.revision != Some(revision) {
            return Err(UiPagesEnd::Malformed(
                "a later page is of another window or revision",
            ));
        }
        let Some(text) = &page.text else {
            return Err(UiPagesEnd::Malformed("a later page has no text"));
        };
        if let Some(next) = page.text_next
            && next_start(&page, from) != Some(next)
        {
            return Err(UiPagesEnd::Malformed(
                "its next start is not where the page ends",
            ));
        }
        window.text.get_or_insert_default().push_str(text);
        window.text_next = page.text_next;
        match page.text_next {
            Some(next) => {
                let request = self.page(revision, next);
                self.joined = Some(joined);
                Ok(request)
            }
            None => Err(UiPagesEnd::Answer(Response::ok(&joined))),
        }
    }
}

/// Where the page `window` tells, which starts at byte `from`, ends: the next page's start;
/// `None` for a page of no text (it does not go on) or past the bytes a form has.
fn next_start(window: &UiWindow, from: u64) -> Option<u64> {
    let length = window.text.as_deref().map_or(0, str::len);
    if length == 0 {
        return None;
    }
    from.checked_add(u64::try_from(length).ok()?)
}

impl Conversation for UiPages {
    type Outcome = UiPagesEnd;

    fn answer(&mut self, answer: Response) -> Result<Request, UiPagesEnd> {
        let joined = self.joined.take();
        match (answer, joined) {
            (Response::Ok(payload), None) => self.first_page(payload),
            (Response::Ok(payload), Some(joined)) => self.later_page(joined, payload),
            // The window shows another revision now: from the first page again.
            (
                Response::Error {
                    code: ErrorCode::Refused,
                    ..
                },
                Some(_),
            ) if self.attempts_left > 0 => {
                self.attempts_left -= 1;
                Ok(self.first())
            }
            (error, _) => Err(UiPagesEnd::Answer(error)),
        }
    }
}
