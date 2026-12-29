// SPDX-License-Identifier: GPL-3.0-or-later
//! The decorations' numbers of S11's s11-decor, s11-glass and s11-policy (m6-plan 7.1;
//! `docs/design/m6-s11.md` 2.1), as kokewm's log writes them: `app::ui`'s lines of the
//! declarations taken and settled, the windows' configures and state sets, the rebuild notices
//! and answers, each window's glass, and `app::ui::last_good`'s stage at the start and after a
//! GiveUp.
//!
//! | Row | Number | From |
//! |---|---|---|
//! | s11-decor | the insets' declaration configures the windows whose insets change, and settles their revisions | [`DECLARATION_SETTLED`] after the mark `policy decoration` (every one of a single declaration: `configures` = `insets_changed`, `settled` = `configures`) |
//! | s11-glass | no round trip in an atomic change | [`SWITCHED`] at least once, no [`NOTICE`] whose cause names the atoms |
//! | s11-glass | the maximizes' and snaps' configures are the state changes | [`CONFIGURE_SETTLED`] of states: `configures` = `states`, and at least one after a window's first (its map's configure) |
//! | s11-glass | the rebuild notices are the title changes, each answered, none stale | the marks `title`, the [`NOTICE`]s of the title from the first of them to `hang start`, the [`ANSWER`]s and [`DROPPED`]s meanwhile; none expected when no window's slot reads its title ([`TAKEN`]'s `title_windows`); no answer or stale patch held back in the run ([`ANSWERS_HELD`], [`DROPS_HELD`]: the counts are then not whole) |
//! | s11-glass | an opaque window's glass is the frame alone | [`GLASS`] of a window its content covers whole (`covered` = `client`): `under` 0 |
//! | s11-glass | the GiveUp's default stage | [`OWN_APPLIES`] of `give_up` after `giveup start`: `stage=default` |
//! | s11-policy | the UI tree's revision unchanged while the host is away | no [`TAKEN`] from `hang start` to the first welcome after `hang end`, and one elsewhere in the run (its writer ran: the copy's stage at the start, the GiveUp) |
//! | s11-policy | the copy's stage before the host at kokeWM's start | the first [`STARTS`], before the first welcome: `stage=now` |

use super::super::clock::RunClock;
use super::super::kokewm_log::LogEvent;
use super::super::run_dir::RunFiles;
use super::super::{KOKEWM_CORE, Report};
use super::{mark_ms, marks_utc};

/// `app::ui`: the decorations took a declaration that changed the policy's UI (`slots`,
/// `revisions`, `title_windows`).
pub(crate) const TAKEN: &str = "the decorations take the policy's UI";
/// `app::ui`: a declaration's tally closed (`declarations`, `windows`, `insets_changed`,
/// `configures`, `settled`, `timed_out`).
pub(crate) const DECLARATION_SETTLED: &str =
    "the decorations settled a declaration of the policy's UI";
/// `app::ui`: a window's configures' revision is shown (`window`, `states`, `configures`,
/// `timed_out`).
pub(crate) const CONFIGURE_SETTLED: &str = "a window's decoration settled with its configures";
/// `app::ui`: a window's shown tree switched its combination (`window`, `from`, `to`).
pub(crate) const SWITCHED: &str = "a window's decoration switched its state set";
/// `app::ui`: a rebuild notice went to the host (`slot`, `window`, `rebuild_id`, `cause`).
pub(crate) const NOTICE: &str = "kokeWM asks the policy to rebuild a window's decoration";
/// `app::ui`: the host answered a notice (`slot`, `window`, `rebuild_id`, `taken`).
pub(crate) const ANSWER: &str = "the policy answered a rebuild of a window's decoration";
/// `app::policy`: a window's patch kokeWM dropped (`why`: `Stale` for an answer of an old
/// declaration; an answer dropped for a newer one's is an [`ANSWER`] not `taken` too).
pub(crate) const DROPPED: &str = "dropping a window's UI patch";
/// `app::ui`: the answers of a window [`ANSWER`] held back (its per-window budget, a host's
/// flood: J-5088 (1)), told at the window's next answer after the period or as the window or
/// the host goes (`window`, `taken`, `not_taken`).
pub(crate) const ANSWERS_HELD: &str =
    "kokeWM held back lines of the policy's answers of a window's rebuilds";
/// `app::policy`: the patches of a window [`DROPPED`] held back, as [`ANSWERS_HELD`]
/// (`window`, `none` for those not in the world; `stale`, `unknown_window`, `superseded`,
/// `no_longer_applies`).
pub(crate) const DROPS_HELD: &str = "kokeWM held back lines of dropping a window's UI patch";
/// `app::effects`: a window's glass on an output as it starts and changes (`window`,
/// `output`, `glass`, `client`, `covered`, `under`, px).
pub(crate) const GLASS: &str = "a window's glass blurs on an output";
/// `app::ui::last_good`: the stage kokeWM's windows draw before a host declares (`stage`,
/// `default`).
pub(crate) const STARTS: &str = "kokeWM starts on a stage of its copy of the policy's UI";
/// `app::ui::last_good`: kokeWM's own UI applies without a host's (`stage`, `cause`).
pub(crate) const OWN_APPLIES: &str =
    "kokeWM's own UI applies: its windows draw a stage of its copy";
/// kokewm's welcome of a policy host.
const WELCOMED: &str = "a policy host was welcomed";

/// kokewm's lines that say `message`, with their CLOCK_MONOTONIC times (ms), in order.
fn said<'e, 'a>(
    events: &'e [LogEvent<'a>],
    clock: RunClock,
    message: &str,
) -> Vec<(i128, &'e LogEvent<'a>)> {
    events
        .iter()
        .filter(|e| e.logged_in(KOKEWM_CORE) && e.says(message))
        .filter_map(|e| Some((clock.monotonic_ns(e)? / 1_000_000, e)))
        .collect()
}

/// The number of field `key` of `event` (0 if it has none).
fn number(event: &LogEvent<'_>, key: &str) -> u64 {
    event.field(key).and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// A number a check reads that kokeWM's line did not have (CP-M6-R R4-9: never taken as 0).
#[derive(Clone, Debug, PartialEq, Eq)]
struct MissingField {
    message: &'static str,
    field: &'static str,
}

impl std::fmt::Display for MissingField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a line \"{}\" without {}", self.message, self.field)
    }
}

/// The number of field `field` of `event`, kokeWM's line that says `message`.
fn asked(
    event: &LogEvent<'_>,
    message: &'static str,
    field: &'static str,
) -> Result<u64, MissingField> {
    event
        .field(field)
        .and_then(|v| v.parse().ok())
        .ok_or(MissingField { message, field })
}

/// A declaration's tally as its [`DECLARATION_SETTLED`] line tells it.
#[derive(Copy, Clone, Debug)]
struct Settled {
    declarations: u64,
    windows: u64,
    insets_changed: u64,
    configures: u64,
    settled: u64,
    timed_out: u64,
}

impl Settled {
    fn of(event: &LogEvent<'_>) -> Result<Self, MissingField> {
        let read = |field| asked(event, DECLARATION_SETTLED, field);
        Ok(Self {
            declarations: read("declarations")?,
            windows: read("windows")?,
            insets_changed: read("insets_changed")?,
            configures: read("configures")?,
            settled: read("settled")?,
            timed_out: read("timed_out")?,
        })
    }
}

/// The CLOCK_MONOTONIC times (ms) of the marks that are `words`, in order.
fn marks_named(files: &RunFiles, clock: RunClock, words: &str) -> Vec<i128> {
    marks_utc(files.s9.marks.as_deref().unwrap_or(""))
        .into_iter()
        .filter(|(_, mark)| *mark == words)
        .map(|(micros, _)| clock.monotonic_ns_of_micros(micros) / 1_000_000)
        .collect()
}

impl Report {
    /// s11-decor: the insets' declaration of the sample configures the windows whose insets
    /// change, and their revisions settle (m6-plan 7.1).
    pub(super) fn check_s11_decor_settles(
        &mut self,
        events: &[LogEvent<'_>],
        files: &RunFiles,
        clock: RunClock,
    ) {
        let text = "the insets' declaration (after policy decoration) configures the windows \
                    whose insets change";
        let Some(sample) = mark_ms(files, clock, "policy decoration") else {
            return self.require(false, format!("{text}: no mark policy decoration"));
        };
        let lines = said(events, clock, DECLARATION_SETTLED);
        if lines.is_empty() {
            return self.require(
                false,
                format!("{text}: no line \"{DECLARATION_SETTLED}\" (app::ui's writer)"),
            );
        }
        let settled: Result<Vec<(i128, Settled)>, MissingField> = lines
            .iter()
            .map(|(t, e)| Ok((*t, Settled::of(e)?)))
            .collect();
        let settled = match settled {
            Ok(settled) => settled,
            Err(missing) => {
                self.require(false, format!("{text}: {missing}"));
                return self.require(false, format!("the revisions settled: {missing}"));
            }
        };
        let single: Vec<_> = settled
            .iter()
            .filter(|(_, e)| e.declarations == 1)
            .collect();
        let mismatched: Vec<String> = single
            .iter()
            .filter(|(_, e)| e.configures != e.insets_changed)
            .map(|(_, e)| {
                format!(
                    "configures {} for {} windows",
                    e.configures, e.insets_changed
                )
            })
            .collect();
        let changed = single
            .iter()
            .find(|(t, e)| *t >= sample && e.insets_changed > 0);
        let several = settled.len() - single.len();
        let said_of = |e: &Settled| {
            format!(
                "configures {} = windows {} of {}",
                e.configures, e.insets_changed, e.windows
            )
        };
        self.require(
            changed.is_some() && mismatched.is_empty(),
            format!(
                "{text}: {}; {} declarations settled alone, {several} of several{}",
                changed.map_or_else(
                    || "no settled declaration changed any window's insets".to_owned(),
                    |(_, e)| said_of(e)
                ),
                single.len(),
                if mismatched.is_empty() {
                    String::new()
                } else {
                    format!("; not the windows: {}", mismatched.join(", "))
                }
            ),
        );
        let configures: u64 = single.iter().map(|(_, e)| e.configures).sum();
        let revisions: u64 = single.iter().map(|(_, e)| e.settled).sum();
        let timed_out: u64 = single.iter().map(|(_, e)| e.timed_out).sum();
        self.require(
            revisions == configures,
            format!(
                "the revisions settled: {revisions} of {configures} configures ({timed_out} at \
                 their timeout)"
            ),
        );
    }

    /// s11-glass's numbers from the decorations' lines (m6-plan 7.1): no round trip, the
    /// configures of the state changes, the rebuild notices of the title changes, an opaque
    /// window's glass, the GiveUp's stage.
    pub(super) fn check_s11_glass_numbers(
        &mut self,
        events: &[LogEvent<'_>],
        files: &RunFiles,
        clock: RunClock,
    ) {
        let notices = said(events, clock, NOTICE);
        let switches = said(events, clock, SWITCHED).len();
        let of_atoms = notices
            .iter()
            .filter(|(_, e)| e.field("cause").is_some_and(|c| c.contains("atoms")))
            .count();
        self.require(
            switches > 0 && of_atoms == 0,
            format!(
                "no round trip in an atomic change: the state sets switched {switches} times, \
                 notices of the atoms {of_atoms}"
            ),
        );

        let tallies: Vec<_> = said(events, clock, CONFIGURE_SETTLED)
            .into_iter()
            .filter(|(_, e)| number(e, "states") > 0)
            .collect();
        // A window's first tally of its states is its map's configure, no state change.
        let mut mapped = std::collections::BTreeSet::new();
        let of_states: Vec<_> = tallies
            .iter()
            .filter(|(_, e)| !mapped.insert(e.field("window").unwrap_or("?")))
            .collect();
        let extra: Vec<String> = tallies
            .iter()
            .filter(|(_, e)| number(e, "configures") != number(e, "states"))
            .map(|(_, e)| {
                format!(
                    "{} configures for {} state changes",
                    number(e, "configures"),
                    number(e, "states")
                )
            })
            .collect();
        let changes: u64 = of_states.iter().map(|(_, e)| number(e, "states")).sum();
        self.require(
            !of_states.is_empty() && extra.is_empty(),
            format!(
                "the maximizes' and snaps' configures are the state changes: {} revisions of \
                 {changes} state changes after the windows' maps{}",
                of_states.len(),
                if extra.is_empty() {
                    String::new()
                } else {
                    format!("; {}", extra.join(", "))
                }
            ),
        );

        self.check_glass_notices(events, files, clock, &notices);

        let glass = said(events, clock, GLASS);
        let opaque: Vec<_> = glass
            .iter()
            .filter(|(_, e)| number(e, "client") > 0 && number(e, "covered") == number(e, "client"))
            .collect();
        let under: Vec<String> = opaque
            .iter()
            .filter(|(_, e)| number(e, "under") > 0)
            .map(|(_, e)| {
                format!(
                    "window {} {} px",
                    e.field("window").unwrap_or("?"),
                    number(e, "under")
                )
            })
            .collect();
        let translucent = glass
            .iter()
            .filter(|(_, e)| number(e, "covered") < number(e, "client") && number(e, "under") > 0)
            .count();
        self.require(
            !opaque.is_empty() && under.is_empty(),
            format!(
                "an opaque window's blurred area is its frame alone: {} lines of a window its \
                 content covers whole, under its client {}; {translucent} of a translucent \
                 window with glass under its client",
                opaque.len(),
                if under.is_empty() {
                    "none".to_owned()
                } else {
                    under.join(", ")
                }
            ),
        );

        let giveup = mark_ms(files, clock, "giveup start");
        let stage = said(events, clock, OWN_APPLIES)
            .into_iter()
            .filter(|(t, e)| giveup.is_some_and(|g| *t >= g) && e.field("cause") == Some("give_up"))
            .map(|(_, e)| e.field("stage").unwrap_or("?"))
            .next();
        self.require(
            stage == Some("default"),
            format!(
                "the default stage after the GiveUp: {}",
                match (giveup, stage) {
                    (None, _) => "no mark giveup start".to_owned(),
                    (Some(_), None) => format!("no line \"{OWN_APPLIES}\" of give_up"),
                    (Some(_), Some(stage)) => format!("stage={stage}"),
                }
            ),
        );
    }

    /// s11-glass: a notice for each title change of a window whose slot reads its title (none
    /// when none does), each answered, none stale, from the first `title` mark to `hang start`.
    fn check_glass_notices(
        &mut self,
        events: &[LogEvent<'_>],
        files: &RunFiles,
        clock: RunClock,
        notices: &[(i128, &LogEvent<'_>)],
    ) {
        let titles = marks_named(files, clock, "title");
        let Some(&first) = titles.first() else {
            return self.require(
                false,
                "the rebuild notices are the title changes: no mark title".to_owned(),
            );
        };
        let end = mark_ms(files, clock, "hang start").unwrap_or(i128::MAX);
        let within = |t: i128| t >= first && t < end;
        let readers = said(events, clock, TAKEN)
            .into_iter()
            .filter(|(t, _)| *t < first)
            .map(|(_, e)| number(e, "title_windows"))
            .next_back();
        let Some(readers) = readers else {
            return self.require(
                false,
                format!(
                    "the rebuild notices are the title changes: no line \"{TAKEN}\" before the \
                     first title"
                ),
            );
        };
        let told: Vec<_> = notices.iter().filter(|(t, _)| within(*t)).collect();
        let of_titles = told
            .iter()
            .filter(|(_, e)| e.field("cause").is_some_and(|c| c.contains("title")))
            .count();
        let expected = if readers > 0 { titles.len() } else { 0 };
        let answers = said(events, clock, ANSWER);
        let taken = answers
            .iter()
            .filter(|(t, e)| within(*t) && e.field("taken") == Some("true"))
            .count();
        let stale = answers
            .iter()
            .filter(|(t, e)| within(*t) && e.field("taken") != Some("true"))
            .count()
            + said(events, clock, DROPPED)
                .iter()
                .filter(|(t, e)| within(*t) && e.field("why") == Some("Stale"))
                .count();
        // Lines held back past a window's budget (a host's flood) anywhere in the run leave
        // the counts above not whole.
        let answers_held: u64 = said(events, clock, ANSWERS_HELD)
            .iter()
            .map(|(_, e)| number(e, "taken") + number(e, "not_taken"))
            .sum();
        let stale_held: u64 = said(events, clock, DROPS_HELD)
            .iter()
            .map(|(_, e)| number(e, "stale"))
            .sum();
        let held = answers_held + stale_held;
        self.require(
            of_titles == expected && taken == told.len() && stale == 0 && held == 0,
            format!(
                "the rebuild notices are the title changes: {of_titles} of the title for {} \
                 title changes ({readers} windows' slots read the title), {} notices answered \
                 {taken}, stale answers {stale}{}",
                titles.len(),
                told.len(),
                if held == 0 {
                    String::new()
                } else {
                    format!("; lines held back: {answers_held} answers, {stale_held} stale patches")
                }
            ),
        );
    }

    /// s11-policy's numbers from the decorations' lines (m6-plan 7.1): the UI tree unchanged
    /// while the host is away, and the copy's now stage before the host at kokeWM's start.
    pub(super) fn check_s11_policy_numbers(
        &mut self,
        events: &[LogEvent<'_>],
        files: &RunFiles,
        clock: RunClock,
    ) {
        let welcomes: Vec<i128> = said(events, clock, WELCOMED)
            .into_iter()
            .map(|(t, _)| t)
            .collect();
        let away = mark_ms(files, clock, "hang start").zip(mark_ms(files, clock, "hang end"));
        match away {
            None => self.require(
                false,
                "the UI tree's revision while the host is away: no marks hang start and hang end"
                    .to_owned(),
            ),
            Some(_) if said(events, clock, TAKEN).is_empty() => self.require(
                false,
                format!(
                    "the UI tree's revision unchanged while the host was away: no line \
                     \"{TAKEN}\" (app::ui's writer)"
                ),
            ),
            Some((start, end)) => {
                let back = welcomes.iter().copied().find(|&t| t >= end);
                let taken: Vec<String> = said(events, clock, TAKEN)
                    .into_iter()
                    .filter(|(t, _)| *t >= start && back.is_none_or(|b| *t < b))
                    .map(|(_, e)| e.field("revisions").unwrap_or("?").to_owned())
                    .collect();
                self.require(
                    taken.is_empty(),
                    format!(
                        "the UI tree's revision unchanged while the host was away (hang start \
                         to {}): {}",
                        if back.is_some() {
                            "the next welcome"
                        } else {
                            "the run's end"
                        },
                        if taken.is_empty() {
                            "no declaration taken".to_owned()
                        } else {
                            format!("taken {}", taken.join(", "))
                        }
                    ),
                );
            }
        }
        let start = said(events, clock, STARTS).into_iter().next();
        let host = welcomes.first().copied();
        let stage = start.map(|(t, e)| (t, e.field("stage").unwrap_or("?")));
        self.require(
            stage.is_some_and(|(t, stage)| stage == "now" && host.is_none_or(|h| t <= h)),
            format!(
                "the copy's now stage before the host at kokeWM's start: {}",
                match stage {
                    None => format!("no line \"{STARTS}\" (app::ui::last_good's writer)"),
                    Some((t, stage)) => format!(
                        "stage={stage}, {}",
                        match host {
                            Some(h) if t > h => "after the host's welcome",
                            Some(_) => "before the host's welcome",
                            None => "no host welcomed",
                        }
                    ),
                }
            ),
        );
    }
}

#[cfg(test)]
mod tests;
