// SPDX-License-Identifier: GPL-3.0-or-later
//! What a session wants of its outputs' mirroring (ADR-041).
use std::fs;
use std::path::Path;

use koke_geom::{Framebuffer, Point, Size};

use super::OutputWishes;
use crate::app::power::PowerAsk;
use crate::app::profiles::file::load;
use crate::app::profiles::{MirrorProblem, OutputSettings, Overrides, Profiles};
use crate::output::configure::{Head, HeadId, HeadIdentity, Mode, Power, Shows};

const DP2: HeadId = HeadId(1);
const DP4: HeadId = HeadId(2);
const DP5: HeadId = HeadId(3);

fn scratch() -> tempfile::TempDir {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-profiles");
    fs::create_dir_all(&base).expect("the scratch base");
    tempfile::Builder::new()
        .prefix("mirror-")
        .tempdir_in(base)
        .expect("a scratch directory")
}

fn head(id: HeadId, serial: &str, connector: &str) -> Head {
    Head {
        id,
        identity: HeadIdentity {
            make: "IOC".into(),
            model: "27M2V".into(),
            serial: serial.into(),
            connector: connector.into(),
        },
        modes: vec![Mode {
            size: Size::<i32, Framebuffer>::new(1920, 1080).expect("a size"),
            refresh_mhz: 60_000,
        }],
    }
}

fn heads() -> Vec<Head> {
    vec![head(DP2, "S2", "DP-2"), head(DP4, "S4", "DP-4")]
}

fn shows(wishes: &OutputWishes, heads: &[Head], id: HeadId) -> Shows {
    wishes.desired(heads).get(id).expect("the head").shows
}

fn of_file(text: &str) -> (tempfile::TempDir, OutputWishes) {
    let dir = scratch();
    fs::write(dir.path().join("outputs.toml"), text).expect("written");
    let saved = load(dir.path()).expect("readable").expect("a file");
    let wishes = OutputWishes::new(Some(dir.path().to_owned()), saved, Overrides::default());
    (dir, wishes)
}

fn unset() -> OutputWishes {
    OutputWishes::new(None, Profiles::default(), Overrides::default())
}

const DP4_MIRRORS_DP2: &str = r#"
[[output]]
match = { connector = "DP-4" }
mirror = "DP-2"
mirror_fallback = "black"
"#;

#[test]
fn a_change_wins_over_the_file_and_other_changes_keep_it() {
    let (_dir, wishes) = of_file(DP4_MIRRORS_DP2);
    let heads = heads();
    let (dp2, dp4) = (&heads[0].identity, &heads[1].identity);
    assert_eq!(shows(&wishes, &heads, DP4), Shows::Mirror(DP2));

    let off = wishes.mirrored(dp4, None, &heads);
    assert_eq!(shows(&off, &heads, DP4), Shows::Desktop);
    assert_eq!(shows(&wishes, &heads, DP4), Shows::Mirror(DP2), "as it was");

    let again = off.mirrored(dp4, Some(dp2), &heads);
    assert_eq!(shows(&again, &heads, DP4), Shows::Mirror(DP2));
    let scaled = again.changed(
        dp4,
        OutputSettings {
            position: Some(Point::new(5, 5)),
            ..OutputSettings::default()
        },
    );
    assert_eq!(shows(&scaled, &heads, DP4), Shows::Mirror(DP2));
    let reloaded = off.reloaded().expect("readable").expect("a file");
    assert_eq!(
        shows(&reloaded, &heads, DP4),
        Shows::Desktop,
        "a reload keeps the change"
    );
}

/// The source unplugged: the desktop, or black; and the mirror again once it is back.
#[test]
fn a_mirror_follows_its_source_going_and_coming_back() {
    let heads = heads();
    let (dp2, dp4) = (&heads[0].identity, &heads[1].identity);
    let alone = &heads[1..];
    let changed = unset().mirrored(dp4, Some(dp2), &heads);
    assert_eq!(shows(&changed, alone, DP4), Shows::Desktop);
    assert_eq!(
        shows(&changed.followed(alone), &heads, DP4),
        Shows::Mirror(DP2)
    );

    let (_dir, black) = of_file(DP4_MIRRORS_DP2);
    assert_eq!(shows(&black, alone, DP4), Shows::Black);
    assert_eq!(shows(&black, &heads, DP4), Shows::Mirror(DP2));
}

/// A source that is there and cannot be lit is no source either: its mirror would show nothing
/// while the desktop shows nowhere.
#[test]
fn a_source_that_cannot_be_lit_counts_as_away() {
    let heads = heads();
    let (dp2, dp4) = (&heads[0].identity, &heads[1].identity);
    let mut wishes = unset().mirrored(dp4, Some(dp2), &heads);

    assert!(wishes.cannot_light([DP2].into()));
    assert!(!wishes.cannot_light([DP2].into()), "as it was told before");
    assert_eq!(shows(&wishes, &heads, DP4), Shows::Desktop);
    let dp2_wanted = wishes.desired(&heads);
    assert!(dp2_wanted.get(DP2).expect("DP-2").enabled, "still wanted");

    assert!(wishes.cannot_light([].into()));
    assert_eq!(shows(&wishes, &heads, DP4), Shows::Mirror(DP2));

    let (_dir, mut black) = of_file(DP4_MIRRORS_DP2);
    black.cannot_light([DP2].into());
    assert_eq!(shows(&black, &heads, DP4), Shows::Black);
}

/// Nor is one that KMS did not power on: it stays black, and so would its mirror.
#[test]
fn a_source_that_refuses_its_power_counts_as_away() {
    let heads = heads();
    let (dp2, dp4) = (&heads[0].identity, &heads[1].identity);
    let mirrored = unset().mirrored(dp4, Some(dp2), &heads);
    let off = mirrored.powered(dp2, PowerAsk::ExternalOff);
    let shown = off.desired(&heads);
    assert!(off.unlit(&heads, &shown, &shown).is_empty(), "as asked");

    let asked = off.powered(dp2, PowerAsk::ExplicitOn);
    let mut refused = asked.kept_power(dp2, Power::Off, Some((PowerAsk::ExplicitOn, &off)));
    let unlit = refused.unlit(&heads, &shown, &shown);
    assert_eq!(unlit, [DP2].into());
    refused.cannot_light(unlit);
    assert_eq!(shows(&refused, &heads, DP4), Shows::Desktop);
}

/// A laptop's panel and a monitor that mirrors it, and what is wanted of them.
fn panel_and_its_mirror() -> (Vec<Head>, OutputWishes) {
    let heads = vec![head(DP2, "", "eDP-1"), head(DP4, "S4", "DP-4")];
    let wishes = unset().mirrored(&heads[1].identity, Some(&heads[0].identity), &heads);
    (heads, wishes)
}

/// Nobody asks a mirror anything: it goes with its source, though not if that one alone was put
/// off by its name.
#[test]
fn a_mirror_the_closed_lid_leaves_the_desktop_to_is_off_with_all_the_outputs() {
    let (heads, wishes) = panel_and_its_mirror();
    let shown = wishes.desired(&heads);
    let off = [(heads[0].identity.clone(), PowerAsk::ExternalOff)];
    for (at_once, power) in [(true, Power::Off), (false, Power::On)] {
        let mut closed = wishes.asked(&off, &heads, &shown, at_once);
        closed.cover_panels(true);
        let wanted = closed.desired(&heads);
        let mirror = wanted.enabled(DP4).expect("DP-4");
        assert_eq!(mirror.shows, Shows::Desktop);
        assert_eq!(mirror.power, power, "at once: {at_once}");
    }
}

/// An off of a monitor's own ends as it is on again, though that is as a mirror: it is not off
/// once it shows the desktop.
#[test]
fn a_mirror_that_is_on_with_its_source_is_put_off_no_more() {
    let (heads, wishes) = panel_and_its_mirror();
    let monitor = &heads[1].identity;
    let mut put_off = wishes.powered(monitor, PowerAsk::ExternalOff);
    let power = |wishes: &OutputWishes| {
        let alone = wishes.desired(&heads[1..]);
        alone.enabled(DP4).expect("DP-4").power
    };
    assert_eq!(power(&put_off), Power::Off);

    let mut covered = put_off.clone();
    covered.cover_panels(true);
    covered.follow_put_off(&heads, &wishes.desired(&heads));
    assert_eq!(power(&covered), Power::Off, "the panel may be on for that");

    put_off.follow_put_off(&heads, &wishes.desired(&heads));
    assert_eq!(power(&put_off), Power::On);
}

/// The monitors with serials are followed to other connectors, as the source and as the
/// mirror.
#[test]
fn the_monitors_of_a_mirror_are_followed_to_other_connectors() {
    let heads = heads();
    let (dp2, dp4) = (&heads[0].identity, &heads[1].identity);
    let wishes = unset().mirrored(dp4, Some(dp2), &heads);

    let source_moved = [head(DP5, "S2", "DP-5"), heads[1].clone()];
    assert_eq!(
        shows(&wishes.followed(&source_moved), &source_moved, DP4),
        Shows::Mirror(DP5)
    );
    let mirror_moved = [heads[0].clone(), head(DP5, "S4", "DP-5")];
    assert_eq!(
        shows(&wishes.followed(&mirror_moved), &mirror_moved, DP5),
        Shows::Mirror(DP2)
    );
}

/// A mirror is powered as its source: its own power waits until it mirrors none.
#[test]
fn a_mirror_is_powered_as_its_source() {
    let heads = heads();
    let (dp2, dp4) = (&heads[0].identity, &heads[1].identity);
    let power = |wishes: &OutputWishes| wishes.desired(&heads).get(DP4).expect("DP-4").power;
    let wishes = unset().mirrored(dp4, Some(dp2), &heads);

    let dark = wishes.powered(dp2, PowerAsk::explicit(Power::Off));
    assert_eq!(power(&dark), Power::Off);
    let lit = dark.powered(dp2, PowerAsk::explicit(Power::On));
    assert_eq!(power(&lit), Power::On);
    let own = lit.powered(dp4, PowerAsk::explicit(Power::Off));
    assert_eq!(power(&own), Power::On);
    assert_eq!(power(&own.mirrored(dp4, None, &heads)), Power::Off);
}

/// The session idled or slept, or all was turned off, before an output became a mirror. It is
/// lit with its source, and stays lit once it mirrors none.
#[test]
fn an_on_of_the_source_lets_its_mirror_on_for_good() {
    let heads = heads();
    let (dp2, dp4) = (&heads[0].identity, &heads[1].identity);
    let desktop = unset();
    for (off, on) in [
        (PowerAsk::IdleOff, PowerAsk::Wake),
        (PowerAsk::SleepOff, PowerAsk::Resume),
        (PowerAsk::ExternalOff, PowerAsk::ExplicitOn),
    ] {
        let asks = [(dp2.clone(), off), (dp4.clone(), off)];
        let dark = desktop.asked(&asks, &heads, &desktop.desired(&heads), false);
        let mirroring = dark.mirrored(dp4, Some(dp2), &heads);
        let shown = mirroring.desired(&heads);

        let lit = mirroring.asked(&[(dp2.clone(), on)], &heads, &shown, false);

        let ended = lit.mirrored(dp4, None, &heads).desired(&heads);
        assert_eq!(ended.get(DP4).expect("DP-4").power, Power::On, "{on:?}");
        let off_again = lit.asked(&[(dp2.clone(), off)], &heads, &shown, false);
        let ended = off_again.mirrored(dp4, None, &heads).desired(&heads);
        assert_eq!(ended.get(DP4).expect("DP-4").power, Power::On, "{off:?}");
    }
}

/// ADR-041 decision 9: what is black without its source is dark with the desktop, as when the
/// session idles, and by its own power too.
#[test]
fn a_black_output_is_dark_with_the_desktop() {
    let (_dir, wishes) = of_file(DP4_MIRRORS_DP2);
    let heads = [head(DP5, "S5", "DP-5"), head(DP4, "S4", "DP-4")];
    let (dp5, dp4) = (&heads[0].identity, &heads[1].identity);
    let power = |wishes: &OutputWishes| wishes.desired(&heads).get(DP4).expect("DP-4").power;
    assert_eq!(shows(&wishes, &heads, DP4), Shows::Black);
    assert_eq!(power(&wishes), Power::On);

    let dark = wishes.powered(dp5, PowerAsk::explicit(Power::Off));
    assert_eq!(power(&dark), Power::Off);
    assert_eq!(
        power(&dark.powered(dp5, PowerAsk::explicit(Power::On))),
        Power::On
    );
    let own = wishes.powered(dp4, PowerAsk::explicit(Power::Off));
    assert_eq!(power(&own), Power::Off);

    let alone = wishes.desired(&heads[1..]);
    let black = alone.get(DP4).expect("DP-4");
    assert_eq!((black.shows, black.power), (Shows::Black, Power::On));
}

#[test]
fn a_change_that_makes_a_chain_is_told() {
    let heads = [heads(), vec![head(DP5, "S5", "DP-5")]].concat();
    let [dp2, dp4, dp5] = [0, 1, 2].map(|n| &heads[n].identity);
    let wishes = unset().mirrored(dp4, Some(dp2), &heads);
    assert_eq!(wishes.mirror_problem(dp4, &heads), None);

    let problem = |of: &HeadIdentity, source: &HeadIdentity| {
        wishes
            .mirrored(of, Some(source), &heads)
            .mirror_problem(of, &heads)
    };
    assert_eq!(problem(dp4, dp4), Some(MirrorProblem::Itself));
    assert_eq!(problem(dp2, dp4), Some(MirrorProblem::Cycle("DP-4".into())));
    assert_eq!(problem(dp5, dp4), Some(MirrorProblem::Chain("DP-4".into())));
    assert_eq!(
        problem(dp2, dp5),
        Some(MirrorProblem::Mirrored("DP-4".into()))
    );
    assert_eq!(problem(dp5, dp2), None, "two mirrors of one");
}

#[test]
fn a_save_writes_what_the_monitor_mirrors() {
    let (dir, wishes) = of_file("[[output]]\nmatch = { connector = \"DP-2\" }\nscale = 1.5\n");
    let heads = heads();
    let (dp2, dp4) = (&heads[0].identity, &heads[1].identity);
    let mirrored = wishes.mirrored(dp4, Some(dp2), &heads);

    mirrored.save(dp4, &heads).expect("saved");
    let read = load(dir.path()).expect("readable").expect("a file");
    let next = OutputWishes::new(None, read, Overrides::default());
    assert_eq!(shows(&next, &heads, DP4), Shows::Mirror(DP2));

    let off = mirrored.mirrored(dp4, None, &heads);
    off.save(dp4, &heads).expect("saved");
    let text = fs::read_to_string(dir.path().join("outputs.toml")).expect("the file");
    assert!(!text.contains("\nmirror"), "{text}");
}

/// One profile makes every monitor of a maker mirror one of them. A change of that one saved is
/// a profile of its own, which must not make it mirror itself: no session would read the file.
#[test]
fn a_save_of_the_source_of_a_shared_profile_leaves_the_wish_out() {
    let source = "{ make = \"IOC\", model = \"27M2V\", serial = \"S2\" }";
    let text = format!(
        "[[output]]\nmatch = {{ make = \"IOC\" }}\nmirror = {source}\nmirror_fallback = \"black\"\n"
    );
    let (dir, wishes) = of_file(&text);
    let heads = heads();
    let desk = |wishes: &OutputWishes| [DP2, DP4].map(|id| shows(wishes, &heads, id));
    assert_eq!(desk(&wishes), [Shows::Desktop, Shows::Mirror(DP2)]);
    let moved = OutputSettings {
        position: Some(Point::new(5, 5)),
        ..OutputSettings::default()
    };
    let changed = wishes
        .changed(&heads[0].identity, moved)
        .changed(&heads[1].identity, moved);

    for head in &heads {
        changed.save(&head.identity, &heads).expect("saved");
        let read = load(dir.path()).expect("readable").expect("a file");
        let next = OutputWishes::new(None, read, Overrides::default());
        assert_eq!(desk(&next), [Shows::Desktop, Shows::Mirror(DP2)]);
    }
}

/// One of the monitors of such a profile says itself what it mirrors: the same.
#[test]
fn a_save_beside_a_shared_profile_that_names_a_connector_is_kept() {
    let (dir, wishes) = of_file("[[output]]\nmatch = { make = \"IOC\" }\nmirror = \"DP-2\"\n");
    let heads = heads();
    let (dp2, dp4) = (&heads[0].identity, &heads[1].identity);

    let mirrored = wishes.mirrored(dp4, Some(dp2), &heads);
    mirrored.save(dp4, &heads).expect("saved");

    let read = load(dir.path()).expect("readable").expect("a file");
    let next = OutputWishes::new(None, read, Overrides::default());
    assert_eq!(shows(&next, &heads, DP2), Shows::Desktop);
    assert_eq!(shows(&next, &heads, DP4), Shows::Mirror(DP2));
}

/// The file's own wishes rule the change out: it applies while running, and is not saved.
#[test]
fn a_save_that_makes_a_chain_in_the_file_is_refused() {
    let text = "[[output]]\nmatch = { connector = \"DP-2\" }\nmirror = \"DP-5\"\n";
    let (dir, wishes) = of_file(text);
    let heads = heads();
    let (dp2, dp4) = (&heads[0].identity, &heads[1].identity);
    let named = Head {
        identity: HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: "DP-2".into(),
        },
        ..heads[0].clone()
    };
    let connected = [named.clone(), heads[1].clone()];
    let changed =
        wishes
            .mirrored(dp2, None, &heads)
            .mirrored(dp4, Some(&named.identity), &connected);

    let refused = changed.save(dp4, &connected).expect_err("a chain");

    assert_eq!(
        refused.to_string(),
        "outputs.toml, [[output]] 2: mirror: DP-2 mirrors another output itself, so it cannot \
         be mirrored"
    );
    let kept = fs::read_to_string(dir.path().join("outputs.toml")).expect("the file");
    assert_eq!(kept, text);
}
