// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: `debug ui` (m6-plan 3 の 49, I3): every mapped toplevel by its identifier with what its
//! decoration shows, the counts by name, the text form for one window alone, and never a
//! title.

use std::collections::BTreeMap;
use std::sync::Arc;

use koke_ipc::reply::{self, UiInsets};
use koke_ui::{
    Color, Combination, Content, Decoration, Direction, Fill, FixedAdvance, Insets, LayoutInput,
    Length, Node, PointerState, Role, Selection, Style, Text, Tree, WindowFacts, WindowSize,
    layout,
};

use super::{
    Mapped, PageRefused, ShowsDecorations, TEXT_PAGE, answer, cursor_counts, named_counts,
    text_page, ui,
};
use crate::app::ui::budget::Holding;
use crate::app::ui::drive::DecorationCounts;
use crate::app::ui::entity::Shown;
use crate::app::ui::last_good::LastGoodCounts;
use crate::app::ui::playback::PlayCounts;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::windows::UiCounts;
use crate::wm::WindowId;

/// A title no answer may name (m3-plan 3.51).
const TITLE: &str = "a secret title";

fn window(n: u32) -> WindowId {
    WindowId::from_parts(n, 1)
}

/// A bar of 28 px holding the window's title over the client area.
fn revision() -> UiSceneRevision {
    revision_of(Vec::new(), "foot")
}

/// The bar, `more` nodes below it, and the client area, of a window of `app_id`.
fn revision_of(more: Vec<Node>, app_id: &str) -> UiSceneRevision {
    let title = Node::new(3, Content::Text(Text::WindowTitle));
    let bar = Node::boxed(2, vec![title])
        .with_role(Role::Title)
        .with_style(Style {
            height: Some(Length::Px(28.0)),
            fill: Some(Fill::Solid(Color(0x3333_33FF))),
            ..Style::default()
        });
    let mut children = vec![bar];
    children.extend(more);
    children.push(Node::new(4, Content::ClientArea));
    let root = Node::boxed(1, children).with_style(Style {
        direction: Some(Direction::Column),
        ..Style::default()
    });
    let tree = Arc::new(
        Tree::new(Decoration {
            insets: Insets {
                top: 28,
                right: 0,
                bottom: 0,
                left: 0,
            },
            root,
            ..Decoration::default()
        })
        .expect("a valid tree"),
    );
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let facts = WindowFacts {
        title: TITLE,
        app_id,
        ..WindowFacts::default()
    };
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize {
            width: 200,
            height: 100,
        },
        &FixedAdvance::default(),
    );
    let laid = layout(&input);
    UiSceneRevision::new(tree, selection, laid, &facts)
}

/// Decorations held as a map, with fixed counts.
#[derive(Default)]
struct Held {
    shown: BTreeMap<WindowId, Shown>,
}

impl ShowsDecorations for Held {
    fn shown(&self, window: WindowId) -> Option<&Shown> {
        self.shown.get(&window)
    }

    fn counts(&self) -> Vec<(&'static str, u64)> {
        vec![("nodes", 4), ("refused", 1)]
    }
}

fn mapped(id: &str, app_id: &str, n: u32) -> Mapped {
    Mapped {
        id: id.into(),
        app_id: app_id.into(),
        window: Some(window(n)),
    }
}

fn three() -> (Held, UiSceneRevision, Vec<Mapped>) {
    let revision = revision();
    let mut held = Held::default();
    held.shown.insert(
        window(1),
        Shown::Decorated {
            revision: revision.clone(),
            declared: None,
        },
    );
    held.shown.insert(window(2), Shown::Emergency);
    held.shown.insert(window(3), Shown::Bare);
    let toplevels = vec![
        mapped("a.1", "foot", 1),
        mapped("a.2", "mpv", 2),
        mapped("a.3", "game", 3),
        mapped("a.4", "new", 4),
    ];
    (held, revision, toplevels)
}

#[test]
fn every_window_tells_what_it_shows_and_the_counts_come_by_name() {
    let (held, revision, toplevels) = three();

    let answer = ui(Some(&held), &toplevels, None).unwrap();

    let count = |name: &str, value| reply::UiCount {
        name: name.into(),
        value,
    };
    assert_eq!(answer.counts, [count("nodes", 4), count("refused", 1)]);
    let shows: Vec<(&str, &str, Option<u64>, UiInsets, u64)> = answer
        .windows
        .iter()
        .map(|w| {
            (
                w.id.as_str(),
                w.shows.as_str(),
                w.revision,
                w.insets,
                w.nodes,
            )
        })
        .collect();
    let insets = |top, side| UiInsets {
        top,
        right: side,
        bottom: side,
        left: side,
    };
    assert_eq!(
        shows,
        [
            (
                "a.1",
                "decorated",
                Some(revision.id().get()),
                insets(28, 0),
                4
            ),
            ("a.2", "emergency", None, insets(28, 3), 0),
            ("a.3", "bare", None, insets(0, 0), 0),
            ("a.4", "unknown", None, insets(0, 0), 0),
        ]
    );
    assert!(answer.windows.iter().all(|w| w.text.is_none()));
    assert_eq!(answer.windows[1].app_id, "mpv");
}

#[test]
fn one_window_alone_comes_with_its_text_form_and_never_its_title() {
    let (held, revision, toplevels) = three();

    let answer = ui(Some(&held), &toplevels[..1], Some(None)).unwrap();

    assert_eq!(answer.windows.len(), 1);
    let text = answer.windows[0].text.as_deref().expect("a text form");
    assert_eq!(text, revision.describe());
    assert!(text.starts_with("# layout\n"), "{text}");
    assert!(
        text.contains(&format!("title({} bytes)", TITLE.len())),
        "{text}"
    );
    let told = format!("{answer:?}");
    assert!(!told.contains(TITLE), "{told}");
}

#[test]
fn without_decorations_every_window_is_unknown_and_nothing_is_counted() {
    let (_, _, toplevels) = three();

    let answer = ui(None, &toplevels, Some(None)).unwrap();

    assert!(answer.counts.is_empty());
    assert!(answer.windows.iter().all(|w| w.shows == "unknown"));
    assert!(answer.windows.iter().all(|w| w.text.is_none()));
}

/// J-4422 (CP-M6-3): `debug ui` names every count the decorations keep, in this order: the
/// windows' holdings, the motion's, the pieces the draw path cut for a frame's draw
/// operations, the text shadows' masks not made (m8-plan 3.1, J-8452), and the last good
/// copy's (none for a session that keeps no copy).
#[test]
fn every_count_of_the_decorations_is_named() {
    let counts = DecorationCounts {
        windows: UiCounts {
            held: Holding {
                nodes: 1,
                regions: 2,
            },
            refused: 3,
            diffs_over_cap: 4,
        },
        motion: PlayCounts {
            moving: 5,
            tracks: 6,
            bindings: 7,
            fading: 8,
            jumped: 9,
            tracks_jumped: 10,
            bindings_held: 11,
        },
        cut: 12,
        text_shadows_dropped: 19,
        last_good: Some(LastGoodCounts {
            disabled: true,
            bytes: 13,
            writes: 14,
            unusable: 15,
            too_large: 16,
            not_default: 17,
            failed: 18,
        }),
    };

    assert_eq!(
        named_counts(&counts),
        [
            ("nodes", 1),
            ("regions", 2),
            ("refused", 3),
            ("diffs_over_cap", 4),
            ("moving", 5),
            ("tracks", 6),
            ("bindings", 7),
            ("fading", 8),
            ("motions_jumped", 9),
            ("tracks_jumped", 10),
            ("bindings_held", 11),
            ("ops_cut", 12),
            ("text_shadows_dropped", 19),
            ("copy_disabled", 1),
            ("copy_bytes", 13),
            ("copy_writes", 14),
            ("copy_unusable", 15),
            ("copy_too_large", 16),
            ("copy_not_default", 17),
            ("copy_failed", 18),
        ]
    );
    let without = DecorationCounts {
        last_good: None,
        ..counts
    };
    assert_eq!(named_counts(&without).len(), 13, "no copy, no copy counts");
}

/// m8-plan 3.2: the live cursors' rasters' counts are named after the decorations': the rasters,
/// the skipped requests, the longest raster's µs and the last raster's px·item.
#[test]
fn the_cursor_raster_counts_are_named() {
    let counts = crate::app::cursor::pictures::RasterCounts {
        rasters: 1,
        skipped: 2,
        longest_us: 3,
        walked: 4,
    };
    assert_eq!(
        cursor_counts(&counts),
        [
            ("cursor_rasters", 1),
            ("cursor_rasters_skipped", 2),
            ("cursor_raster_longest_us", 3),
            ("cursor_raster_walked", 4),
        ]
    );
}

/// CP-M6-3 G5-2: a page is at most `TEXT_PAGE` bytes, cut back to a character's boundary,
/// and names where the next starts; a start past the end or inside a character is none.
#[test]
fn a_text_form_s_pages_are_cut_at_characters_and_name_the_next() {
    let ascii = "x".repeat(TEXT_PAGE * 2 + 5);
    assert_eq!(
        text_page(&ascii, 0).unwrap(),
        (&ascii[..TEXT_PAGE], Some(TEXT_PAGE as u64))
    );
    let last = (TEXT_PAGE * 2) as u64;
    assert_eq!(
        text_page(&ascii, last).unwrap(),
        (&ascii[TEXT_PAGE * 2..], None)
    );
    assert_eq!(text_page("", 0).unwrap(), ("", None));
    // A three-byte character across the page's end goes to the next page.
    let wide = format!("{}窓{}", "x".repeat(TEXT_PAGE - 1), "y".repeat(10));
    let (first, next) = text_page(&wide, 0).unwrap();
    assert_eq!(
        (first.len(), next),
        (TEXT_PAGE - 1, Some(TEXT_PAGE as u64 - 1))
    );
    let (second, end) = text_page(&wide, next.unwrap()).unwrap();
    assert_eq!((second, end), (&wide[TEXT_PAGE - 1..], None));
    assert!(second.starts_with('窓'));
    for from in [TEXT_PAGE as u64, wide.len() as u64 + 1, u64::MAX] {
        assert_eq!(
            text_page(&wide, from),
            Err(PageRefused::NoStart { from }),
            "{from}"
        );
    }
}

/// G5-2: a page of a revision the window no longer shows (or of a window that shows none) is
/// refused, and one that starts nowhere is a bad request.
#[test]
fn a_page_of_another_revision_or_of_no_start_is_refused() {
    let (held, revision, toplevels) = three();
    let shows = revision.id().get();
    let ask = |window: &str, revision, from| {
        answer(
            Some(&held),
            toplevels.clone(),
            Some(window.into()),
            Some(koke_ipc::TextPage { revision, from }),
        )
    };
    let code = |response: koke_ipc::Response| match response {
        koke_ipc::Response::Error { code, .. } => Some(code),
        koke_ipc::Response::Ok(_) => None,
    };
    assert_eq!(code(ask("a.1", shows, 0)), None);
    assert_eq!(
        code(ask("a.1", shows + 1, 0)),
        Some(koke_ipc::ErrorCode::Refused)
    );
    assert_eq!(
        code(ask("a.2", shows, 0)),
        Some(koke_ipc::ErrorCode::Refused)
    );
    assert_eq!(
        code(ask("a.1", shows, u64::MAX)),
        Some(koke_ipc::ErrorCode::BadRequest)
    );
    assert_eq!(
        code(ask("a.9", shows, 0)),
        Some(koke_ipc::ErrorCode::NotFound)
    );
}

/// CP-M6-3 G5-2 (L1): the text form of a tree within the limits that is longer than a line
/// (300 nodes naming an app_id of 4,000 bytes) goes through a real connection page by page,
/// every answer a line, and the pages join to the form whole.
#[test]
fn a_text_form_longer_than_a_line_comes_through_a_connection_in_pages_that_join_to_it() {
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream;

    use koke_ipc::{LineCodec, MAX_LINE, Request, Response, TextPage};
    use koke_ui::Text as UiText;

    use crate::app::ipc::connection::{Budget, Connection};

    let app_id = "a".repeat(4000);
    let more = (0..300)
        .map(|n| Node::new(100 + n, Content::Text(UiText::WindowAppId)))
        .collect();
    let revision = revision_of(more, &app_id);
    let form = revision.describe();
    assert!(form.len() > MAX_LINE, "{} bytes", form.len());
    let mut held = Held::default();
    held.shown.insert(
        window(1),
        Shown::Decorated {
            revision: revision.clone(),
            declared: None,
        },
    );
    let toplevels = vec![mapped("a.1", &app_id, 1)];
    let mut handler = |request: Request| match request {
        Request::DebugUi { window, text_page } => {
            let window = window.map(String::from);
            answer(Some(&held), toplevels.clone(), window, text_page)
        }
        other => panic!("{other:?}"),
    };
    let (server, mut client) = UnixStream::pair().expect("a socket pair");
    server.set_nonblocking(true).expect("non-blocking");
    client.set_nonblocking(true).expect("non-blocking");
    let mut connection = Connection::new(
        MAX_LINE,
        1 << 20,
        Budget {
            requests: 32,
            bytes: 64 << 10,
        },
    );
    let codec = LineCodec::default();
    let mut ask = |request: Request| -> reply::Ui {
        client
            .write_all(&codec.encode(&request).expect("a line"))
            .expect("the request is sent");
        let mut answers = LineCodec::default();
        let mut buf = vec![0; 64 << 10];
        for _ in 0..10_000 {
            connection.serve(&server, &mut handler);
            match client.read(&mut buf) {
                Ok(n) => answers.push(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => panic!("{e}"),
            }
            if let Some(answer) = answers.next_value::<Response>().expect("an answer line") {
                let Response::Ok(payload) = answer else {
                    panic!("{answer:?}")
                };
                return reply::decode(payload).expect("a ui");
            }
        }
        panic!("no answer")
    };

    let first = ask(Request::DebugUi {
        window: Some("a.1".into()),
        text_page: None,
    });
    let shown = &first.windows[0];
    let revision_id = shown.revision.expect("decorated");
    let mut joined = shown.text.clone().expect("a page");
    let mut next = shown.text_next;
    let mut pages = 1;
    while let Some(from) = next {
        let page = ask(Request::DebugUi {
            window: Some("a.1".into()),
            text_page: Some(TextPage {
                revision: revision_id,
                from,
            }),
        });
        joined += page.windows[0].text.as_deref().expect("a page");
        next = page.windows[0].text_next;
        pages += 1;
    }
    assert_eq!(joined, form);
    assert!(pages >= form.len().div_ceil(TEXT_PAGE), "{pages} pages");
}
