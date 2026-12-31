// SPDX-License-Identifier: GPL-3.0-or-later
//! A title the policy wrote into its windows' bars: the captures are kept from it while the bar
//! shows it, by all the window was called as it was written, whichever of the host's trees the
//! bar shows; and show the window again once the host wrote what it is called now.

use koke_gpu::testing::SecondDevice;
use koke_policy::contract::ui::{
    UiContent, UiDecoration, UiFill, UiNode, UiNodeId, UiOp, UiRebuildInputs, UiSetText,
    UiSlotKind, UiText,
};
use koke_policy::contract::{
    Answer, Command, DecorationMode as PolicyDecoration, Event, FromPolicy, ManageReply, Reply,
    TiledEdges, ToPolicy, UiDeclare, UiPatch, UiSlotId, WindowState,
};

use super::*;
use crate::app::policy::bridge::policy_window;
use crate::app::policy::remote::ConnectionId;
use crate::app::ui::test_support::bar;
use crate::testkit::fake_policy::FakePolicy;

const SLOT: UiSlotId = UiSlotId(1);
const TEXT: UiNodeId = UiNodeId(3);

/// A bar of 30 px that says `-` until the policy writes into it; it asks for that when the title
/// changes, if `asks`.
fn written_bar(asks: bool) -> UiDecoration {
    let mut decoration = bar(30);
    let bar = &mut decoration.root.children[0];
    let style = bar.style.get_or_insert_default();
    style.fill = Some(UiFill::Solid(0x2222_22FF));
    style.color = Some(0xFFFF_FFFF);
    style.font_size = Some(18.0);
    bar.children[0] = UiNode {
        content: UiContent::Text(UiText::Literal("-".to_owned())),
        ..UiNode::new(TEXT)
    };
    decoration.rebuild_on = asks.then(|| UiRebuildInputs {
        atoms: Vec::new(),
        title: true,
        app_id: false,
    });
    decoration
}

/// The policy host that writes the bars.
struct Writer {
    host: FakePolicy,
    conn: ConnectionId,
    revision: u32,
}

impl Writer {
    fn joins(s: &mut Session, client: &mut TestClient) -> Self {
        let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
        let state = s.app.runtime.state_mut();
        let conn = state.connect_policy(ours).expect("connected");
        host.hello_in(3);
        assert!(state.policy_readable(conn));
        let mut writer = Self {
            host,
            conn,
            revision: 0,
        };
        writer.declares(s, client, true);
        writer
    }

    fn sends(&mut self, s: &mut Session, client: &mut TestClient, commands: Vec<Command>) {
        self.host.send(FromPolicy::Commands(commands));
        assert!(s.app.runtime.state_mut().policy_readable(self.conn));
        settle(s, client);
    }

    /// Declares the bar anew: [`written_bar`].
    fn declares(&mut self, s: &mut Session, client: &mut TestClient, asks: bool) {
        self.revision += 1;
        let declare = UiDeclare {
            slot: SLOT,
            kind: Some(UiSlotKind::Decoration(written_bar(asks))),
            revision: self.revision,
        };
        self.sends(s, client, vec![Command::UiDeclare(Box::new(declare))]);
    }

    /// Writes `title` into `window`'s bar, answering notice `answers`.
    fn writes(
        &mut self,
        s: &mut Session,
        client: &mut TestClient,
        window: &Titled,
        (title, answers): (&str, Option<u32>),
    ) {
        let patch = UiPatch {
            slot: SLOT,
            ops: vec![UiOp::SetText(UiSetText {
                id: TEXT,
                text: UiText::Literal(title.to_owned()),
            })],
            window: Some(policy_window(window.id)),
            revision: self.revision,
            rebuild_id: answers,
        };
        self.sends(s, client, vec![Command::UiPatch(patch)]);
    }

    /// The number of the next notice, once it comes.
    fn asked(&mut self, s: &mut Session, client: &mut TestClient) -> u32 {
        let mut asked = None;
        s.until(client, "the host is asked for the bar", |_, _| {
            let said = self.host.pending().into_iter();
            asked = asked.or(said.rev().find_map(|said| match said {
                ToPolicy::Event(Event::UiState(notice)) => Some(notice.rebuild_id),
                _ => None,
            }));
            asked.is_some()
        });
        settle(s, client);
        asked.expect("asked")
    }

    /// A white window of `app_id` titled `title`, at [`FRAME_AT`].
    fn maps(
        &mut self,
        s: &mut Session,
        client: &mut TestClient,
        (app_id, title): (&str, &str),
    ) -> Titled {
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        (client.decorate(toplevel, Some(DecorationMode::Server))).expect("a decoration");
        client.set_app_id(toplevel, app_id).expect("an app id");
        client.set_title(toplevel, title).expect("a title");
        client.commit(toplevel).expect("the initial commit");
        let mut asked = None;
        s.until(client, "the host is asked where", |_, _| {
            let mut said = self.host.pending().into_iter();
            asked = said.find_map(|said| match said {
                ToPolicy::Request(request) => Some(request.seq),
                _ => None,
            });
            asked.is_some()
        });
        self.host.send(FromPolicy::Answer(Answer {
            seq: asked.expect("asked"),
            reply: Reply::Manage(ManageReply {
                x: f64::from(FRAME_AT.0),
                y: f64::from(FRAME_AT.1),
                size: None,
                state: WindowState::Normal,
                focus: true,
                decoration: PolicyDecoration::Server,
                open: None,
                group: None,
                tiled: TiledEdges::NONE,
            }),
            along: Vec::new(),
        }));
        assert!(s.app.runtime.state_mut().policy_readable(self.conn));
        s.until(client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        let (width, height) = CLIENT;
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
            .expect("the buffer commit");
        client.request_frame(toplevel).expect("a frame request");
        s.until(client, "the window's frame callback is done", |_, c| {
            c.frames_done(toplevel) >= 1
        });
        settle(s, client);
        let id = only_window(s);
        Titled { toplevel, id }
    }
}

/// A session with `rules`, a host that writes the bars, and a window of `names` whose bar it
/// wrote the title into, which a rule hides from the captures.
struct Hidden {
    s: Session,
    client: TestClient,
    writer: Writer,
    window: Titled,
    second: SecondDevice,
    /// The title row of the screen as the bar shows that title.
    row: Vec<[u8; 3]>,
    dir: tempfile::TempDir,
}

impl Hidden {
    fn new(env: &GpuTestEnv, rules: &str, names: (&str, &str), written: &str) -> Self {
        let second = env.second_device();
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start(env, &[]);
        configure(&mut s, &dir, rules);
        let mut client = s.connect();
        let mut writer = Writer::joins(&mut s, &mut client);
        let window = writer.maps(&mut s, &mut client, names);
        let blank = title_row(&mut s, &second);
        let id = writer.asked(&mut s, &mut client);
        writer.writes(&mut s, &mut client, &window, (written, Some(id)));
        let row = title_row(&mut s, &second);
        assert!(row != blank, "the setup: the bar shows what is written");
        assert_black(&shared(&mut s, &mut client), "called what the rule names");
        Self {
            s,
            client,
            writer,
            window,
            second,
            row,
            dir,
        }
    }

    /// The client calls the window so, and draws its contents anew.
    fn becomes(&mut self, app_id: &str, title: &str) {
        self.client
            .set_app_id(self.window.toplevel, app_id)
            .expect("an app id");
        self.window.becomes(&mut self.s, &mut self.client, title);
    }

    fn asked(&mut self) -> u32 {
        self.writer.asked(&mut self.s, &mut self.client)
    }

    fn writes(&mut self, title: &str, answers: Option<u32>) {
        let (s, client) = (&mut self.s, &mut self.client);
        self.writer
            .writes(s, client, &self.window, (title, answers));
    }

    fn declares(&mut self, asks: bool) {
        self.writer.declares(&mut self.s, &mut self.client, asks);
    }

    /// The user saves these `rules`.
    fn saves(&mut self, rules: &str) {
        configure(&mut self.s, &self.dir, rules);
        settle(&mut self.s, &mut self.client);
    }

    /// The screen shows the title of the setup, and no capture does.
    fn assert_kept_back(&mut self, when: &str) {
        assert!(
            title_row(&mut self.s, &self.second) == self.row,
            "the bar shows the title the rule names: {when}"
        );
        assert_black(&shared(&mut self.s, &mut self.client), when);
    }

    /// The screen shows another title, and the captures what it shows.
    fn assert_shown(&mut self, when: &str) {
        assert!(
            title_row(&mut self.s, &self.second) != self.row,
            "the bar shows no title the rule names: {when}"
        );
        let pixels = shared(&mut self.s, &mut self.client);
        assert_as_on_screen(&pixels, &mut self.s, &self.second, when);
    }

    fn end(self, env: GpuTestEnv) {
        let Self {
            s, client, second, ..
        } = self;
        drop(client);
        s.end();
        drop(second);
        env.finish();
    }
}

/// The rule is for a title of one app, and the bar's host reads the title alone.
#[test]
fn a_written_title_goes_with_the_app_it_was_written_for() {
    let env = GpuTestEnv::new("a_written_title_goes_with_the_app_it_was_written_for");
    let rule = "[[capture.hide]]\napp_id = \"work\"\ntitle = \"Bank\"\nfrom = \"captures\"\n";
    let mut h = Hidden::new(&env, rule, ("work", BANK), BANK);
    h.becomes("personal", NEWS);
    let id = h.asked();
    h.assert_kept_back("not written anew yet");
    h.writes(NEWS, Some(id));
    h.assert_shown("written anew");

    // The app id alone changes, which the bar's host is not told of: it is asked all the same,
    // and may write what it wrote.
    h.becomes("work", BANK);
    let id = h.asked();
    h.writes(BANK, Some(id));
    h.assert_kept_back("called so again");
    h.becomes("personal", BANK);
    let id = h.asked();
    h.assert_kept_back("written for the other app");
    h.writes(BANK, Some(id));
    let pixels = shared(&mut h.s, &mut h.client);
    assert_as_on_screen(&pixels, &mut h.s, &h.second, "written for this one");
    h.end(env);
}

/// No rule names what the window was called as the bar was written, until one is saved.
#[test]
fn a_rule_saved_after_a_title_was_written_hides_it_until_it_is_written_anew() {
    let env = GpuTestEnv::new("a_rule_saved_after_a_title_was_written_hides_it");
    let rule = "[[capture.hide]]\napp_id = \"work\"\ntitle = \"Bank\"\nfrom = \"captures\"\n";
    let mut h = Hidden::new(&env, rule, ("work", BANK), BANK);
    h.saves("");
    h.becomes("personal", BANK);
    let as_shown = |h: &mut Hidden, when: &str| {
        let pixels = shared(&mut h.s, &mut h.client);
        assert_as_on_screen(&pixels, &mut h.s, &h.second, when);
    };
    as_shown(&mut h, "no rule");
    let said = h.writer.host.pending().into_iter();
    let asked = said.filter(|said| matches!(said, ToPolicy::Event(Event::UiState(_))));
    assert_eq!(asked.count(), 0, "for a bar that no rule hides");

    h.saves(rule);
    h.assert_kept_back("written for the other app");
    let id = h.asked();
    h.writes(BANK, Some(id));
    as_shown(&mut h, "written for this one");
    h.end(env);
}

/// A host answers the notice before last, whose wait is over, after the last one.
#[test]
fn a_former_answer_after_the_next_brings_no_former_title_back() {
    let env = GpuTestEnv::new("a_former_answer_after_the_next_brings_no_former_title_back");
    let mut h = Hidden::new(&env, HIDE_BANK, ("app", BANK), BANK);
    h.becomes("app", WEATHER);
    let id = h.asked();
    h.writes(WEATHER, Some(id));
    h.assert_shown("of another title");
    h.becomes("app", BANK);
    let former = h.asked();
    h.becomes("app", NEWS);
    let last = h.asked();
    h.writes(NEWS, Some(last));
    h.assert_shown("written last");
    h.writes(BANK, Some(former));
    h.assert_shown("a former answer after it");
    h.end(env);
}

/// A host writes on its own, from what the window was called between two notices.
#[test]
fn a_title_written_unasked_is_in_no_capture_until_the_host_answers() {
    let env = GpuTestEnv::new("a_title_written_unasked_is_in_no_capture_until_the_host_answers");
    let mut h = Hidden::new(&env, HIDE_BANK, ("app", BANK), BANK);
    h.becomes("app", NEWS);
    let id = h.asked();
    h.writes(NEWS, Some(id));
    h.assert_shown("written anew");
    h.writes("News today", None);
    h.assert_shown("unasked, of what it is called");

    (h.client.set_title(h.window.toplevel, BANK)).expect("a title");
    h.client.commit(h.window.toplevel).expect("a commit");
    h.window.becomes(&mut h.s, &mut h.client, NEWS);
    h.writes(BANK, None);
    h.assert_kept_back("unasked, of what it was called");
    let id = h.asked();
    h.writes(NEWS, Some(id));
    h.assert_shown("the host answered");
    h.end(env);
}

/// The bar is declared anew twice at once: the first time its windows keep what was written for
/// the answers to come, the second time none is to come.
#[test]
fn a_written_title_goes_as_its_bar_is_declared_to_ask_for_none() {
    let env = GpuTestEnv::new("a_written_title_goes_as_its_bar_is_declared_to_ask_for_none");
    let mut h = Hidden::new(&env, HIDE_BANK, ("app", BANK), BANK);
    h.becomes("app", NEWS);
    h.declares(true);
    h.assert_kept_back("held for an answer");
    h.declares(false);
    h.assert_shown("the bar as it is declared");
    h.end(env);
}

/// A notice tells the first 512 bytes of a title; the rules read all of it.
#[test]
fn a_title_that_changes_at_its_end_is_written_anew() {
    let env = GpuTestEnv::new("a_title_that_changes_at_its_end_is_written_anew");
    let rule = "[[capture.hide]]\ntitle = \"*-private\"\nfrom = \"captures\"\n";
    let long = |end: &str| format!("{}{end}", "x".repeat(512));
    let mut h = Hidden::new(&env, rule, ("app", &long("-private")), "long");
    h.becomes("app", &long("-public"));
    let id = h.asked();
    h.writes("public", Some(id));
    h.assert_shown("written anew");
    h.end(env);
}
