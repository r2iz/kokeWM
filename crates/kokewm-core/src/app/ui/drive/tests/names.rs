// SPDX-License-Identifier: GPL-3.0-or-later
//! The names a window's tree goes by (ADR-045), the policy writing the title it read into the
//! tree: what the tree says and the names it goes by change together, and come back to what the
//! window is called now once the policy answered.

use std::collections::BTreeSet;
use std::time::Duration;

use koke_policy::contract::ui::{UiOp, UiRebuildInputs, UiSetText, UiText};
use koke_time::{Clock, MonoTime};
use koke_ui::NodeId;

use super::*;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::ui::rebuild::ANSWER_WAIT;
use crate::config::ModContext;

const SLOT: u32 = 1;
/// What the slot's own tree says, of no window.
const NO_TITLE: &str = "-";

/// A bar whose text the policy writes, its windows' rebuilds asked for by the names `inputs`
/// says: the title, the app id (none: it asks for none).
fn written_bar(inputs: Option<(bool, bool)>) -> UiDecoration {
    let mut bar = bar(30);
    bar.root.children[0].children[0].content =
        UiContent::Text(UiText::Literal(NO_TITLE.to_owned()));
    bar.rebuild_on = inputs.map(|(title, app_id)| UiRebuildInputs {
        atoms: Vec::new(),
        title,
        app_id,
    });
    bar
}

const TITLE_ALONE: Option<(bool, bool)> = Some((true, false));
const APP_ID_ALONE: Option<(bool, bool)> = Some((false, true));

const HIDES_BANK: &str = "[[capture.hide]]\ntitle = \"Bank\"\n";

/// One window whose bar the host writes, in a session whose rules hide what is titled `Bank` from
/// the shares.
struct Written {
    hosted: Hosted,
    client: TestClient,
    toplevel: ClientToplevel,
    id: WindowId,
    revision: u32,
    now: MonoTime,
    clock: Pin,
    dir: tempfile::TempDir,
}

impl Written {
    /// A window of `app_id` titled `title`, its bar declared with `inputs` and not written yet.
    fn new(inputs: Option<(bool, bool)>, app_id: &str, title: &str) -> Self {
        Self::under(HIDES_BANK, inputs, (app_id, title))
    }

    /// The same with other `rules`.
    fn under(rules: &str, inputs: Option<(bool, bool)>, (app_id, title): (&str, &str)) -> Self {
        let now = MonotonicClock.now();
        let clock = Pin::at(now);
        let mut hosted = Hosted::new();
        let dir = tempfile::tempdir().expect("a directory");
        std::fs::write(dir.path().join("config.toml"), rules).expect("a file");
        let state = hosted.fixture.state_mut();
        state.start_config(Some(dir.path().to_owned()), ModContext::Tty);
        assert!(state.config_load().refused.is_none());
        hosted.send(vec![declare(SLOT, 1, written_bar(inputs))]);
        let mut client = hosted.fixture.connect().expect("a client");
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        (client.decorate(toplevel, Some(DecorationMode::Server))).expect("a decoration");
        client.set_app_id(toplevel, app_id).expect("an app id");
        client.set_title(toplevel, title).expect("a title");
        client.commit(toplevel).expect("the initial commit");
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        hosted.place_next(0.0, 0.0);
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        (client.ack_configure_and_attach_shm(toplevel, white(64, 48))).expect("mapped");
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
        let id = only_window(&hosted.fixture);
        Self {
            hosted,
            client,
            toplevel,
            id,
            revision: 1,
            now,
            clock,
            dir,
        }
    }

    /// The user saves these `rules`.
    fn reload(&mut self, rules: &str) {
        std::fs::write(self.dir.path().join("config.toml"), rules).expect("a file");
        let state = self.hosted.fixture.state_mut();
        state.reload_config().expect("the configuration");
        self.settle();
    }

    /// The client calls it so, with new contents, before the loop runs on.
    fn commits(&mut self, app_id: &str, title: &str) {
        self.client.set_app_id(self.toplevel, app_id).expect("said");
        self.client.set_title(self.toplevel, title).expect("said");
        (self.client.attach_shm(self.toplevel, white(64, 48))).expect("new contents");
    }

    fn settle(&mut self) {
        let clients = &mut [&mut self.client];
        self.hosted.fixture.settle(clients).expect("settled");
    }

    fn says(&mut self, app_id: &str, title: &str) {
        self.commits(app_id, title);
        self.settle();
    }

    /// Nothing comes for `wait`.
    fn wait(&mut self, wait: Duration) {
        self.now = self.now.checked_add(wait).expect("a time");
        self.clock.set(self.now);
        self.settle();
    }

    /// The host's tree for the window, saying `title`, which answers notice `answers`.
    fn tree(&self, title: &str, answers: Option<u32>) -> Command {
        Command::UiPatch(UiPatch {
            slot: UiSlotId(SLOT),
            ops: vec![UiOp::SetText(UiSetText {
                id: UiNodeId(3),
                text: UiText::Literal(title.to_owned()),
            })],
            window: Some(bridge::policy_window(self.id)),
            revision: self.revision,
            rebuild_id: answers,
        })
    }

    fn sends(&mut self, commands: Vec<Command>) {
        self.hosted.send(commands);
        self.settle();
    }

    fn sends_tree(&mut self, title: &str, answers: Option<u32>) {
        let tree = self.tree(title, answers);
        self.sends(vec![tree]);
    }

    /// The host asks for the whole world.
    fn resyncs(&mut self) {
        self.hosted.host.send(FromPolicy::Resync);
        let state = self.hosted.fixture.state_mut();
        assert!(state.policy_readable(self.hosted.conn));
        self.settle();
    }

    fn redeclares(&mut self, inputs: Option<(bool, bool)>) {
        self.revision += 1;
        self.sends(vec![declare(SLOT, self.revision, written_bar(inputs))]);
    }

    /// The host sends `commands` and exits: kokeWM reads its last words and its end at once.
    fn goes(&mut self, commands: Vec<Command>) {
        self.hosted.host.send(FromPolicy::Commands(commands));
        let (_, nobody) = FakePolicy::pair().expect("a socket pair");
        drop(std::mem::replace(&mut self.hosted.host, nobody));
        let state = self.hosted.fixture.state_mut();
        assert!(!state.policy_readable(self.hosted.conn), "it went");
        self.settle();
    }

    /// Another host comes, and declares the bar with `inputs`.
    fn next_host(&mut self, inputs: Option<(bool, bool)>) {
        let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
        let state = self.hosted.fixture.state_mut();
        self.hosted.conn = state.connect_policy(ours).expect("connected");
        host.hello_in(3);
        assert!(state.policy_readable(self.hosted.conn));
        self.hosted.host = host;
        self.revision = 0;
        self.redeclares(inputs);
    }

    /// The numbers of the notices the host was sent since it last looked.
    fn asked(&mut self) -> Vec<u32> {
        let notices = self.hosted.notices();
        notices.iter().map(|notice| notice.rebuild_id).collect()
    }

    /// The only one of [`Self::asked`].
    fn asked_once(&mut self) -> u32 {
        let asked = self.asked();
        let [id] = asked[..] else {
            panic!("one notice: {asked:?}");
        };
        id
    }

    /// What the bar says, and the names it goes by, as `APP_ID/TITLE`, each once, sorted.
    fn shows(&self) -> (String, Vec<String>) {
        let state = self.hosted.fixture.state();
        let drawn = state.decoration_drawn(self.id, MonoTime::ORIGIN);
        let revision = drawn.expect("decorated").revision;
        let text = revision.tree().node(NodeId(3)).expect("the bar's text");
        let koke_ui::Content::Text(koke_ui::Text::Literal(said)) = &text.content else {
            panic!("a written text");
        };
        let names = revision.names();
        let names = names.iter().map(|name| match name.are_lost() {
            true => "any".to_owned(),
            false => format!("{}/{}", name.app_id, name.title),
        });
        let names: BTreeSet<String> = names.collect();
        (said.clone(), names.into_iter().collect())
    }
}

/// `said` by a tree that goes by `names`, in any order.
fn by(said: &str, names: &[&str]) -> (String, Vec<String>) {
    let mut names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
    names.sort();
    (said.to_owned(), names)
}

/// The app id counts with the title it went with, though the slot reads the title alone.
#[test]
fn a_tree_goes_by_the_pair_its_window_was_called_by() {
    let mut w = Written::new(TITLE_ALONE, "work", "Bank");
    let id = w.asked_once();
    w.sends_tree("Bank", Some(id));
    assert_eq!(w.shows(), by("Bank", &["work/Bank"]));

    w.says("personal", "News");
    assert_eq!(w.shows(), by("Bank", &["personal/News", "work/Bank"]));
    let id = w.asked_once();
    w.sends_tree("News", Some(id));
    assert_eq!(w.shows(), by("News", &["personal/News"]));
    assert_eq!(w.asked(), [0; 0], "and is asked for no more");
}

/// A name the slot does not read changes alone: the host is asked once more, or the tree went by
/// the former pair until something else changed, and the same tree is of the new pair.
#[test]
fn a_name_the_slot_does_not_read_is_asked_for_once_and_no_more() {
    let mut w = Written::new(TITLE_ALONE, "work", "Bank");
    let id = w.asked_once();
    w.sends_tree("Bank", Some(id));

    w.says("personal", "Bank");
    assert_eq!(w.shows(), by("Bank", &["personal/Bank", "work/Bank"]));
    let id = w.asked_once();
    w.sends_tree("Bank", Some(id));
    assert_eq!(w.shows(), by("Bank", &["personal/Bank"]), "the same tree");
    w.settle();
    assert_eq!(w.asked(), [0; 0]);

    // A host that refuses it, or answers nothing, is asked no more either.
    w.says("home", "Bank");
    w.asked_once();
    w.wait(ANSWER_WAIT);
    w.wait(ANSWER_WAIT);
    assert_eq!(w.asked(), [0; 0]);
    assert_eq!(w.shows(), by("Bank", &["home/Bank", "personal/Bank"]));
}

/// A window that tells its progress in its title, whose bar does not read it: while no rule hides
/// what the bar was made under, the host is asked for nothing, and no loop is waited for.
#[test]
fn a_title_the_slot_does_not_read_is_not_asked_for_while_no_rule_hides_the_former() {
    for rules in ["", HIDES_BANK] {
        let mut w = Written::under(rules, APP_ID_ALONE, ("work", "0 %"));
        let id = w.asked_once();
        w.sends_tree("work", Some(id));
        for n in 1..=120 {
            w.says("work", &format!("{n} %"));
            let next = w.hosted.fixture.state().decorations_deadline();
            assert_eq!(next, None, "{rules:?}, {n}");
        }
        assert_eq!(w.asked(), [0; 0], "{rules:?}");

        // Titles that change while the host is asked for another reason.
        w.says("home", "120 %");
        let id = w.asked_once();
        w.says("home", "121 %");
        w.sends_tree("home", Some(id));
        assert_eq!(w.asked(), [0; 0], "{rules:?}");
        assert_eq!(w.shows(), by("home", &["home/120 %", "home/121 %"]));
    }
}

/// What the slot reads of a window changes and comes back while the host is asked for its bar, and
/// the host reads it in between: whatever the rules hide, the bar comes back to what it is now.
#[test]
fn a_name_the_slot_reads_that_comes_back_before_the_answer_is_shown_again() {
    let title: [_; 2] = [("work", "News"), ("work", "Post")];
    let app_id: [_; 2] = [("work", "News"), ("home", "News")];
    for rules in ["", HIDES_BANK] {
        for (inputs, [now, between]) in [(TITLE_ALONE, title), (APP_ID_ALONE, app_id)] {
            let [says, said] = [now, between].map(|(app_id, title)| match inputs == TITLE_ALONE {
                true => title,
                false => app_id,
            });
            let mut w = Written::under(rules, inputs, now);
            let id = w.asked_once();
            w.says(between.0, between.1);
            w.says(now.0, now.1);
            w.sends_tree(said, Some(id));
            assert_eq!(w.shows().0, said, "the setup");

            let id = w.asked_once();
            w.sends_tree(says, Some(id));
            let name = format!("{}/{}", now.0, now.1);
            assert_eq!(w.shows(), by(says, &[name.as_str()]), "{rules:?}");
            w.settle();
            assert_eq!(w.asked(), [0; 0], "{rules:?}");
        }
    }
}

/// The bar was made under a title a rule hides: the host is asked for it once, however many
/// titles follow that none does.
#[test]
fn a_title_a_rule_hides_is_asked_for_once_though_the_slot_does_not_read_it() {
    let mut w = Written::new(APP_ID_ALONE, "work", "Bank");
    let id = w.asked_once();
    w.sends_tree("work", Some(id));
    w.says("work", "0 %");
    let id = w.asked_once();
    for n in 1..=5 {
        w.says("work", &format!("{n} %"));
    }
    assert!(w.shows().1.contains(&"work/Bank".to_owned()));
    w.sends_tree("work", Some(id));
    assert!(!w.shows().1.contains(&"work/Bank".to_owned()));
    for n in 6..=9 {
        w.says("work", &format!("{n} %"));
    }
    assert_eq!(w.asked(), [0; 0]);
}

/// The rule is saved once the window is called otherwise: the bar goes by the title it was made
/// under, and is asked for then.
#[test]
fn a_rule_saved_later_has_the_bar_made_under_what_it_hides_asked_for() {
    let mut w = Written::under("", APP_ID_ALONE, ("work", "Bank"));
    let id = w.asked_once();
    w.sends_tree("work", Some(id));
    w.says("work", "News");
    let made = by("work", &["work/Bank", "work/News"]);
    assert_eq!(w.shows(), made);
    w.reload("[[capture.hide]]\ntitle = \"Post\"\n");
    assert_eq!(w.asked(), [0; 0], "it hides neither");

    w.reload(HIDES_BANK);
    assert_eq!(w.shows(), made);
    let id = w.asked_once();
    w.sends_tree("work", Some(id));
    assert_eq!(w.shows(), by("work", &["work/News"]));
    w.settle();
    assert_eq!(w.asked(), [0; 0]);
}

/// The answer to an earlier notice, past its wait, comes after the next one's: whether the two
/// come apart or together, the later one's tree stays.
#[test]
fn an_answer_a_later_one_took_the_place_of_changes_nothing() {
    for together in [false, true] {
        let mut w = Written::new(TITLE_ALONE, "work", "Bank");
        let first = w.asked_once();
        w.wait(ANSWER_WAIT);
        w.says("work", "News");
        let second = w.asked_once();
        let (news, bank) = (w.tree("News", Some(second)), w.tree("Bank", Some(first)));
        if together {
            w.sends(vec![news, bank]);
        } else {
            w.sends(vec![news]);
            w.sends(vec![bank]);
        }
        assert_eq!(w.shows(), by("News", &["work/News"]), "{together}");
        assert_eq!(w.asked(), [0; 0], "{together}");
    }
}

/// The answer to a notice that is past its wait is taken while no later one was.
#[test]
fn a_late_answer_is_taken_while_no_later_one_was() {
    let mut w = Written::new(TITLE_ALONE, "work", "Bank");
    let first = w.asked_once();
    w.wait(ANSWER_WAIT);
    w.sends_tree("Bank", Some(first));
    assert_eq!(w.shows(), by("Bank", &["work/Bank"]));

    w.says("work", "News");
    let second = w.asked_once();
    w.wait(ANSWER_WAIT);
    w.says("work", "Weather");
    let third = w.asked_once();
    w.sends_tree("News", Some(second));
    let names = &["work/Weather", "work/News"];
    assert_eq!(w.shows(), by("News", names));
    w.sends_tree("Weather", Some(third));
    assert_eq!(w.shows(), by("Weather", &["work/Weather"]));
}

/// The host makes a tree on its own from a world that called the window by a title no notice was
/// sent for.
#[test]
fn a_tree_of_no_notice_goes_by_all_the_window_was_called_since_the_last_answer() {
    let mut w = Written::new(TITLE_ALONE, "work", "News");
    let id = w.asked_once();
    w.sends_tree("News", Some(id));
    w.commits("work", "Bank");
    w.commits("work", "News");
    w.settle();
    assert_eq!(w.asked(), [0; 0], "called what it was told as");

    w.sends_tree("Bank", None);
    assert_eq!(w.shows(), by("Bank", &["work/News", "work/Bank"]));
    // The next answer is of what the window is called now, and nothing more is asked.
    let id = w.asked_once();
    w.sends_tree("News", Some(id));
    assert_eq!(w.asked(), [0; 0]);
    assert_eq!(w.shows(), by("News", &["work/News"]));
}

/// A window no rule ever named is not hidden by the trees the host makes on its own.
#[test]
fn a_tree_of_no_notice_goes_by_no_other_name_of_a_window_that_kept_its_own() {
    let mut w = Written::new(TITLE_ALONE, "work", "News");
    let id = w.asked_once();
    w.sends_tree("News", Some(id));
    w.sends_tree("News!", None);
    assert_eq!(w.shows(), by("News!", &["work/News"]));
    assert_eq!(w.asked(), [0; 0]);
}

/// The slot is declared twice within the wait, the second time with nothing to ask for: the tree
/// kept for the first one's answer goes with the names it goes by.
#[test]
fn a_tree_held_for_an_answer_goes_once_none_is_to_come() {
    let mut w = Written::new(TITLE_ALONE, "work", "Bank");
    let id = w.asked_once();
    w.sends_tree("Bank", Some(id));
    w.says("work", "News");
    w.redeclares(TITLE_ALONE);
    let held = by("Bank", &["work/News", "work/Bank"]);
    assert_eq!(w.shows(), held);

    w.wait(ANSWER_WAIT - Duration::from_millis(1));
    assert_eq!(w.shows().0, "Bank", "held still");
    w.redeclares(None);
    assert_eq!(w.shows(), by(NO_TITLE, &["work/News"]));
}

/// A notice tells the first 512 bytes of a title; the names go by all of it, as the rules do.
#[test]
fn a_title_that_changes_past_what_a_notice_tells_is_asked_for() {
    let long = |end: &str| format!("{}{end}", "x".repeat(512));
    let rule = "[[capture.hide]]\ntitle = \"*-private\"\n";
    let mut w = Written::under(rule, TITLE_ALONE, ("work", &long("-private")));
    let id = w.asked_once();
    w.sends_tree("x", Some(id));
    w.says("work", &long("-public"));
    let id = w.asked_once();
    w.sends_tree("x", Some(id));
    let names = [format!("work/{}", long("-public"))];
    assert_eq!(w.shows(), ("x".to_owned(), names.to_vec()));
    assert_eq!(w.asked(), [0; 0]);
}

/// What the host is told of the title is the same: nothing is asked, whenever it changed.
#[test]
fn a_title_that_changes_past_what_a_notice_tells_is_not_asked_for_while_no_rule_hides_it() {
    let long = |end: &str| format!("{}{end}", "x".repeat(512));
    let mut w = Written::under("", TITLE_ALONE, ("work", &long("-private")));
    let id = w.asked_once();
    w.says("work", &long("-public"));
    w.sends_tree("x", Some(id));
    w.says("work", &long("-secret"));
    assert_eq!(w.asked(), [0; 0]);
    assert_eq!(w.shows().0, "x");
}

/// A host's last batch is read with its end, and applied after it: its trees go by what that host
/// may have read, until another host's take their place.
#[test]
fn the_last_tree_of_a_host_goes_by_what_the_window_was_called_while_it_lived() {
    let mut w = Written::new(TITLE_ALONE, "work", "Bank");
    let id = w.asked_once();
    w.says("work", "News");
    let last = w.tree("Bank", Some(id));
    w.goes(vec![last]);
    assert_eq!(w.shows(), by("Bank", &["work/News", "work/Bank"]));

    w.next_host(TITLE_ALONE);
    let id = w.asked_once();
    w.sends_tree("News", Some(id));
    assert_eq!(w.shows(), by("News", &["work/News"]));
    w.sends_tree("News!", None);
    assert_eq!(w.shows(), by("News!", &["work/News"]));
}

#[test]
fn the_last_answer_of_a_host_changes_nothing_after_a_later_one() {
    let mut w = Written::new(TITLE_ALONE, "work", "Bank");
    let first = w.asked_once();
    w.wait(ANSWER_WAIT);
    w.says("work", "News");
    let second = w.asked_once();
    w.sends_tree("News", Some(second));
    let late = w.tree("Bank", Some(first));
    w.goes(vec![late]);
    assert_eq!(w.shows(), by("News", &["work/News"]));
}

/// What a client says is in the world before it commits, if the window manager looks: as the
/// window gets a parent.
#[test]
fn a_title_the_host_may_read_between_two_commits_counts() {
    let mut w = Written::new(TITLE_ALONE, "work", "News");
    let id = w.asked_once();
    w.sends_tree("News", Some(id));
    let parent = w.client.create_toplevel_without_commit().expect("another");
    w.client.set_title(w.toplevel, "Bank").expect("said");
    w.client.set_parent(w.toplevel, parent).expect("said");
    w.settle();
    let facts = w.hosted.fixture.state().windows.facts(w.id);
    assert_eq!(facts.expect("known").title, "Bank", "the setup");

    w.says("work", "News");
    w.sends_tree("Bank", None);
    let (said, names) = w.shows();
    assert_eq!(said, "Bank");
    assert!(names.contains(&"work/Bank".to_owned()), "{names:?}");
}

/// The slot is declared anew to read no name, and the window's tree made with it.
#[test]
fn a_tree_made_for_a_slot_that_reads_no_name_any_more_goes_by_no_former_one() {
    let mut w = Written::new(TITLE_ALONE, "work", "Bank");
    let id = w.asked_once();
    w.sends_tree("Bank", Some(id));
    w.says("work", "News");
    w.revision += 1;
    let declared = declare(SLOT, w.revision, written_bar(None));
    let tree = w.tree("News", None);
    w.sends(vec![declared, tree]);
    assert_eq!(w.shows(), by("News", &["work/News"]));
}

/// The host could not follow the change that told it a title, and answered the notice of it from the
/// world it held: once it was sent the whole world, it is told of the window again.
#[test]
fn a_tree_of_a_world_the_host_lost_is_made_again_from_the_whole_one() {
    for answers_first in [false, true] {
        let mut w = Written::new(TITLE_ALONE, "work", "Bank");
        let id = w.asked_once();
        w.sends_tree("Bank", Some(id));
        w.says("work", "News");
        let id = w.asked_once();
        if answers_first {
            w.sends_tree("Bank", Some(id));
            w.resyncs();
        } else {
            w.resyncs();
            assert_eq!(w.asked(), [0; 0], "one notice at a time");
            w.sends_tree("Bank", Some(id));
        }
        assert_eq!(w.shows().0, "Bank", "the setup");
        let id = w.asked_once();
        w.sends_tree("News", Some(id));
        assert_eq!(w.shows(), by("News", &["work/News"]), "{answers_first}");
        assert_eq!(w.asked(), [0; 0], "{answers_first}");
    }
}

/// Nothing is lost between two whole worlds with no change between them: a host that asks over and
/// over is not told over and over.
#[test]
fn a_host_that_asks_for_the_world_over_and_over_is_told_once_for_a_change() {
    let mut w = Written::new(TITLE_ALONE, "work", "Bank");
    let id = w.asked_once();
    w.sends_tree("Bank", Some(id));
    for title in ["News", "Weather"] {
        w.says("work", title);
        let id = w.asked_once();
        w.sends_tree(title, Some(id));
        w.resyncs();
        let id = w.asked_once();
        for _ in 0..3 {
            w.resyncs();
        }
        w.sends_tree(title, Some(id));
        for _ in 0..3 {
            w.resyncs();
        }
        assert_eq!(w.asked(), [0; 0], "{title}");
        let names = format!("work/{title}");
        assert_eq!(w.shows(), by(title, &[names.as_str()]));
    }
}
