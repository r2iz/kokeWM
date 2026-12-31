// SPDX-License-Identifier: GPL-3.0-or-later
use super::session_locale;

fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        vars.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| (*v).to_owned())
    }
}

/// The fonts follow the character classification's locale, as fontconfig's do: English
/// messages over a Japanese `LC_CTYPE` keep Japanese Han forms (J-4331).
#[test]
fn the_fonts_follow_the_character_locale_not_the_messages() {
    let vars = [
        ("LC_MESSAGES", "en_US.UTF-8"),
        ("LC_CTYPE", "ja_JP.UTF-8"),
        ("LANG", "en_US.UTF-8"),
    ];
    assert_eq!(session_locale(env(&vars)), "ja_JP.UTF-8");
    let only_messages = [("LC_MESSAGES", "en_US.UTF-8"), ("LANG", "ja_JP.UTF-8")];
    assert_eq!(session_locale(env(&only_messages)), "ja_JP.UTF-8");
}

#[test]
fn lc_all_wins_and_empty_values_are_unset() {
    let vars = [
        ("LC_ALL", "zh_TW.UTF-8"),
        ("LC_CTYPE", "ja_JP.UTF-8"),
        ("LANG", "en_US.UTF-8"),
    ];
    assert_eq!(session_locale(env(&vars)), "zh_TW.UTF-8");
    let empty = [("LC_ALL", ""), ("LC_CTYPE", ""), ("LANG", "ko_KR.UTF-8")];
    assert_eq!(session_locale(env(&empty)), "ko_KR.UTF-8");
    assert_eq!(session_locale(env(&[])), "en_US.UTF-8");
}

/// The session's fonts map the generic names to the families given (`[ui]`), with or
/// without `--font-dir`.
#[test]
fn the_session_fonts_take_the_families_given() {
    let families = koke_text::Families {
        sans_serif: Some("Inter".into()),
        serif: Some("Source Serif 4".into()),
        monospace: Some("Iosevka".into()),
    };
    for dir in [None, Some(std::path::Path::new("/fonts/test"))] {
        let fonts = super::session_fonts(families.clone(), dir);
        assert_eq!(fonts.families(), &families, "{dir:?}");
    }
}

fn run(text: &str, max_width: f32) -> koke_text::TextRequest {
    koke_text::TextRequest {
        text: text.into(),
        style: crate::app::ui::text_cache::measure::run_style(
            &koke_ui::FontFamily::default(),
            12.0,
            400,
            koke_ui::Overflow::Ellipsis,
        ),
        max_width,
        raster: None,
    }
}

/// m7-plan C16-6: the runs the layouts estimated are asked for once each, in the order they
/// came; a large tree's results estimate thousands each, which the main loop takes in linear
/// time (it compared every run with every one kept: 3.5 ms a result of the largest tree).
#[test]
fn estimated_runs_are_kept_once_each_in_their_order_in_linear_time() {
    let mut kept = super::EstimatedRuns::default();
    for r in [
        run("a", 10.0),
        run("b", 10.0),
        run("a", 10.0),
        run("a", 20.0),
    ] {
        kept.push(r);
    }
    let texts: Vec<(String, f32)> = kept.drain().map(|r| (r.text, r.max_width)).collect();
    assert_eq!(
        texts,
        [("a".into(), 10.0), ("b".into(), 10.0), ("a".into(), 20.0)]
    );
    assert!(kept.is_empty(), "drained");
    kept.push(run("a", 10.0));
    assert_eq!(kept.len(), 1, "asked for again after the exchange");

    const MANY: usize = 20_000;
    let runs: Vec<_> = (0..MANY).map(|i| run(&format!("tab {i}"), 30.0)).collect();
    let cpu = || {
        let t = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
        std::time::Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    };
    let start = cpu();
    let mut kept = super::EstimatedRuns::default();
    for r in runs.iter().chain(&runs) {
        kept.push(r.clone());
    }
    assert_eq!(kept.len(), MANY);
    let took = cpu() - start;
    assert!(
        took < std::time::Duration::from_secs(1),
        "{MANY} runs twice took {took:?} of the thread's CPU"
    );
}
