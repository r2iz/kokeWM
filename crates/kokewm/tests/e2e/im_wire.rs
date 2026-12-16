// SPDX-License-Identifier: GPL-3.0-or-later
//! The input method's protocol traffic with kokewm, as libwayland prints it to fcitx5's
//! standard error (`WAYLAND_DEBUG=client`: `[time] {queue}  -> interface#id.request(args)`
//! for requests, `[time] {queue} interface#id.event(args)` for events), and what it says of
//! the assumptions of the fake input method of kokeWM's L2 tests (m2-plan 14.4,
//! `app/ime/virtual_keyboard/tests.rs`): at each activation fcitx5 makes one virtual
//! keyboard and one keyboard grab and lets both go at the deactivation, the virtual
//! keyboard's keymap is the grab's, and its modifiers are a copy of the grab's. The same
//! format is read of a text input's client (foot), to know when it caught up with a
//! preedit, and of the WSI test client (`ext_wsi`), to know what Mesa's WSI asked of kokewm.
//!
//! The log holds what was typed (commit strings): it stays an artifact of its test and is
//! never part of kokewm's log.

use std::collections::{BTreeMap, BTreeSet};

/// One message of a connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClientMessage {
    /// A request the client sent (else an event it received).
    pub(crate) sent: bool,
    pub(crate) interface: String,
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) args: Vec<String>,
}

/// The messages in `log` (other lines are skipped).
pub(crate) fn messages(log: &str) -> Vec<ClientMessage> {
    log.lines().filter_map(message).collect()
}

/// The message in `line`, if it is one.
pub(crate) fn message(line: &str) -> Option<ClientMessage> {
    let (_, rest) = line.strip_prefix('[')?.split_once("] ")?;
    let mut rest = rest.trim_start();
    if let Some(queued) = rest.strip_prefix('{') {
        rest = queued.split_once("} ")?.1.trim_start();
    }
    rest = rest.strip_prefix("discarded ").unwrap_or(rest).trim_start();
    let (sent, rest) = match rest.strip_prefix("-> ") {
        Some(request) => (true, request),
        None => (false, rest),
    };
    let open = rest.find('(')?;
    let (target, name) = rest[..open].split_once('.')?;
    let (interface, id) = target.split_once(['#', '@'])?;
    let is_name = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    if !is_name(interface) || !is_name(name) {
        return None;
    }
    Some(ClientMessage {
        sent,
        interface: interface.into(),
        id: id.parse().ok()?,
        name: name.into(),
        args: arguments(rest[open + 1..].strip_suffix(')')?),
    })
}

/// The arguments of a message, split at the commas outside strings.
fn arguments(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut args = vec![String::new()];
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted && chars.peek() == Some(&' ') => {
                chars.next();
                args.push(String::new());
                continue;
            }
            _ => {}
        }
        args.last_mut().expect("an argument").push(c);
    }
    args
}

/// What the input method did over the log: its activations, and where it departed from
/// the fake input method's assumptions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ImReport {
    /// Activations (`activate` events), over every connection of the log.
    pub(crate) activations: usize,
    /// Virtual keyboards made (`create_virtual_keyboard`).
    pub(crate) virtual_keyboards: usize,
    /// Keyboard grabs made (`grab_keyboard`).
    pub(crate) grabs: usize,
    /// `modifiers` requests of the virtual keyboards.
    pub(crate) virtual_modifiers: usize,
    /// Each departure from the assumptions, as a sentence.
    pub(crate) departures: Vec<String>,
}

/// Checks the fake input method's assumptions against `messages`, the traffic of one or
/// more connections of the input method in turn (a restart starts a new one).
pub(crate) fn report(messages: &[ClientMessage]) -> ImReport {
    let mut report = ImReport::default();
    let mut connection = Connection::default();
    for m in messages {
        if m.sent && m.interface == "wl_display" && m.name == "get_registry" {
            std::mem::take(&mut connection).end(&mut report);
        } else {
            connection.take(m, &mut report);
        }
    }
    connection.end(&mut report);
    report
}

/// One activation of the input method: its number in the log, and the virtual keyboards
/// and grabs made during it.
#[derive(Debug, Default)]
struct Activation {
    number: usize,
    virtual_keyboards: Vec<u32>,
    grabs: Vec<u32>,
}

impl Activation {
    /// Checks that it made one virtual keyboard and one grab.
    fn check_made(&self, report: &mut ImReport) {
        if self.virtual_keyboards.len() != 1 || self.grabs.len() != 1 {
            report.departures.push(format!(
                "activation {} made {} virtual keyboards and {} grabs, not one of each",
                self.number,
                self.virtual_keyboards.len(),
                self.grabs.len()
            ));
        }
    }
}

/// What one connection of the input method holds while its messages are read.
#[derive(Debug, Default)]
struct Connection {
    /// The activation going on.
    current: Option<Activation>,
    /// The last activation that ended, until the next starts.
    ended: Option<Activation>,
    live_virtual_keyboards: BTreeSet<u32>,
    live_grabs: BTreeSet<u32>,
    /// The latest `modifiers` of a grab, without the serial.
    grab_modifiers: Option<Vec<String>>,
    /// The latest `keymap` of a grab: its format and size.
    grab_keymap: Option<(String, String)>,
}

impl Connection {
    fn take(&mut self, m: &ClientMessage, report: &mut ImReport) {
        match (m.sent, m.interface.as_str(), m.name.as_str()) {
            (false, "zwp_input_method_v2", "activate") => {
                report.activations += 1;
                if let Some(ended) = self.ended.take() {
                    self.check_let_go(&ended, report);
                }
                if let Some(current) = self.current.take() {
                    current.check_made(report);
                }
                self.current = Some(Activation {
                    number: report.activations,
                    ..Activation::default()
                });
            }
            (false, "zwp_input_method_v2", "deactivate") => {
                if let Some(current) = self.current.take() {
                    current.check_made(report);
                    self.ended = Some(current);
                }
            }
            (true, "zwp_virtual_keyboard_manager_v1", "create_virtual_keyboard") => {
                report.virtual_keyboards += 1;
                let id = new_id(m);
                self.live_virtual_keyboards.insert(id);
                self.made(id, "virtual keyboard", report, |a| &mut a.virtual_keyboards);
            }
            (true, "zwp_input_method_v2", "grab_keyboard") => {
                report.grabs += 1;
                let id = new_id(m);
                self.live_grabs.insert(id);
                self.made(id, "grab", report, |a| &mut a.grabs);
            }
            (true, "zwp_virtual_keyboard_v1", "destroy") => {
                self.live_virtual_keyboards.remove(&m.id);
            }
            (true, "zwp_input_method_keyboard_grab_v2", "release") => {
                self.live_grabs.remove(&m.id);
            }
            (false, "zwp_input_method_keyboard_grab_v2", "modifiers") => {
                self.grab_modifiers = Some(m.args.iter().skip(1).cloned().collect());
            }
            (false, "zwp_input_method_keyboard_grab_v2", "keymap") => {
                self.grab_keymap = Some(keymap_of(m));
            }
            (true, "zwp_virtual_keyboard_v1", "modifiers") => {
                report.virtual_modifiers += 1;
                if self.grab_modifiers.as_ref() != Some(&m.args) {
                    report.departures.push(format!(
                        "virtual keyboard #{} sent the modifiers {:?} where the grab had {:?}",
                        m.id, m.args, self.grab_modifiers
                    ));
                }
            }
            (true, "zwp_virtual_keyboard_v1", "keymap")
                if self.grab_keymap.as_ref() != Some(&keymap_of(m)) =>
            {
                report.departures.push(format!(
                    "virtual keyboard #{} sent the keymap (format, size) {:?} where the grab \
                     had {:?}",
                    m.id,
                    keymap_of(m),
                    self.grab_keymap
                ));
            }
            _ => {}
        }
    }

    /// Notes `id`, a `what` made, in the activation going on (`list` picks its kind).
    fn made(
        &mut self,
        id: u32,
        what: &str,
        report: &mut ImReport,
        list: impl FnOnce(&mut Activation) -> &mut Vec<u32>,
    ) {
        match &mut self.current {
            Some(current) => list(current).push(id),
            None => report
                .departures
                .push(format!("{what} #{id} was made outside an activation")),
        }
    }

    /// Checks that what `ended` made was let go before the next activation.
    fn check_let_go(&self, ended: &Activation, report: &mut ImReport) {
        let kept = ended
            .virtual_keyboards
            .iter()
            .filter(|id| self.live_virtual_keyboards.contains(id))
            .map(|id| format!("virtual keyboard #{id}"))
            .chain(
                ended
                    .grabs
                    .iter()
                    .filter(|id| self.live_grabs.contains(id))
                    .map(|id| format!("grab #{id}")),
            );
        for object in kept {
            report.departures.push(format!(
                "the {object} of activation {n} outlived deactivation {n}",
                n = ended.number
            ));
        }
    }

    /// The connection ends: the activation going on made what it made (its objects go
    /// with the connection).
    fn end(self, report: &mut ImReport) {
        if let Some(current) = self.current {
            current.check_made(report);
        }
    }
}

/// The deactivations that found a grab of the input method holding keys, as it received
/// their keys (m2-plan I8): one sentence each. The input method lets go of its grab at the
/// deactivation (fcitx5 at once, at its `done`), and the releases still on their way are
/// discarded: such a key would repeat in the input method for as long as it does not hear
/// of the key again. A grab the input method released itself (fcitx5 does as it exits) is
/// none of kokewm's.
pub(crate) fn deactivations_holding_keys(messages: &[ClientMessage]) -> Vec<String> {
    let mut held: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
    let mut deactivations = 0;
    let mut departures = Vec::new();
    for m in messages {
        match (m.sent, m.interface.as_str(), m.name.as_str()) {
            (true, "wl_display", "get_registry") => held.clear(),
            (true, "zwp_input_method_v2", "grab_keyboard") => {
                held.insert(new_id(m), BTreeSet::new());
            }
            (true, "zwp_input_method_keyboard_grab_v2", "release") => {
                held.remove(&m.id);
            }
            (false, "zwp_input_method_keyboard_grab_v2", "key") => {
                let (Some(keys), Some(key), Some(state)) =
                    (held.get_mut(&m.id), m.args.get(2), m.args.get(3))
                else {
                    continue;
                };
                if state == "1" {
                    keys.insert(key.clone());
                } else {
                    keys.remove(key);
                }
            }
            (false, "zwp_input_method_v2", "deactivate") => {
                deactivations += 1;
                for (grab, keys) in held.iter().filter(|(_, keys)| !keys.is_empty()) {
                    departures.push(format!(
                        "deactivation {deactivations} found grab #{grab} holding the keys \
                         {keys:?}"
                    ));
                }
            }
            _ => {}
        }
    }
    departures
}

/// Whether a text input's client has caught up with the `n`th (from 1) preedit `text` its
/// text inputs were sent: that preedit's `done` came, and no commit of a text input is still
/// to come of it. Either the client committed after that `done` (it drew the preedit and
/// told where its cursor went), or the `done` was stale: its serial was not the count of the
/// client's commits so far, so a commit of the client's was already on its way (foot drops
/// such a `done`, though text-input-v3 says to apply it).
pub(crate) fn text_input_caught_up(messages: &[ClientMessage], text: &str, n: usize) -> bool {
    let quoted = format!("\"{text}\"");
    let mut commits: u32 = 0;
    let mut preedits = 0;
    // The `n`th preedit's `done` came with the serial of the client's commits so far.
    let mut applied = false;
    for m in messages
        .iter()
        .filter(|m| m.interface == "zwp_text_input_v3")
    {
        match (m.sent, m.name.as_str()) {
            (true, "commit") if applied => return true,
            (true, "commit") => commits += 1,
            (false, "preedit_string") if m.args.first() == Some(&quoted) => preedits += 1,
            (false, "done") if preedits == n && !applied => {
                if m.args.first() != Some(&commits.to_string()) {
                    return true;
                }
                applied = true;
            }
            _ => {}
        }
    }
    false
}

/// The object a request made: the number of its `new id` argument.
fn new_id(m: &ClientMessage) -> u32 {
    m.args
        .iter()
        .find_map(|a| a.strip_prefix("new id "))
        .and_then(|a| a.rsplit_once(['#', '@']))
        .and_then(|(_, id)| id.parse().ok())
        .unwrap_or(0)
}

/// A keymap's format and size (`keymap(format, fd N, size)`).
fn keymap_of(m: &ClientMessage) -> (String, String) {
    let arg = |i: usize| m.args.get(i).cloned().unwrap_or_default();
    (arg(0), arg(2))
}

#[cfg(test)]
mod tests {
    use super::{
        ClientMessage, deactivations_holding_keys, message, messages, report, text_input_caught_up,
    };

    fn request(interface: &str, id: u32, name: &str, args: &[&str]) -> ClientMessage {
        ClientMessage {
            sent: true,
            interface: interface.into(),
            id,
            name: name.into(),
            args: args.iter().map(|&a| a.into()).collect(),
        }
    }

    fn event(interface: &str, id: u32, name: &str, args: &[&str]) -> ClientMessage {
        ClientMessage {
            sent: false,
            ..request(interface, id, name, args)
        }
    }

    #[test]
    fn libwayland_lines_are_read_with_and_without_a_queue() {
        assert_eq!(
            message(
                "[1234567.890] {Default Queue}  -> zwp_input_method_v2#12.grab_keyboard(new id zwp_input_method_keyboard_grab_v2#20)"
            ),
            Some(request(
                "zwp_input_method_v2",
                12,
                "grab_keyboard",
                &["new id zwp_input_method_keyboard_grab_v2#20"]
            ))
        );
        assert_eq!(
            message(
                "[ 123.456] {Default Queue} zwp_input_method_keyboard_grab_v2#20.modifiers(41, 1, 0, 0, 0)"
            ),
            Some(event(
                "zwp_input_method_keyboard_grab_v2",
                20,
                "modifiers",
                &["41", "1", "0", "0", "0"]
            ))
        );
        assert_eq!(
            message("[ 123.456]  -> zwp_virtual_keyboard_v1@21.keymap(1, fd 30, 64121)"),
            Some(request(
                "zwp_virtual_keyboard_v1",
                21,
                "keymap",
                &["1", "fd 30", "64121"]
            )),
            "the older libwayland's '@' and no queue"
        );
        assert_eq!(
            message("[ 123.456] {Default Queue} zwp_input_method_v2#12.activate()"),
            Some(event("zwp_input_method_v2", 12, "activate", &[]))
        );
        assert_eq!(
            message(
                "[ 123.456] {Default Queue} discarded zwp_input_method_v2#12.text_change_cause(0)"
            ),
            Some(event(
                "zwp_input_method_v2",
                12,
                "text_change_cause",
                &["0"]
            ))
        );
    }

    #[test]
    fn strings_with_separators_stay_one_argument() {
        let m = message(
            "[ 123.456] {Default Queue}  -> zwp_input_method_v2#12.commit_string(\"a, b) c\")",
        )
        .expect("a message");
        assert_eq!(m.args, ["\"a, b) c\""]);
    }

    #[test]
    fn other_lines_are_skipped() {
        let log = "\
I2026-10-05 12:00:00.000000 instance.cpp:1234] Loaded addon skk
[ 123.456] {Default Queue}  -> wl_display#1.get_registry(new id wl_registry#2)
not [a] message
";
        assert_eq!(
            messages(log),
            [request(
                "wl_display",
                1,
                "get_registry",
                &["new id wl_registry#2"]
            )]
        );
    }

    /// One activation as fcitx5 5.1.22 handles it (m2-plan 14.4): a virtual keyboard and a
    /// grab, the keyboard's keymap and modifiers copied from the grab's, both let go at the
    /// deactivation.
    fn activation(im: u32, grab: u32, vk: u32) -> Vec<ClientMessage> {
        let grab_name = format!("new id zwp_input_method_keyboard_grab_v2#{grab}");
        let vk_name = format!("new id zwp_virtual_keyboard_v1#{vk}");
        vec![
            event("zwp_input_method_v2", im, "activate", &[]),
            event("zwp_input_method_v2", im, "done", &[]),
            request(
                "zwp_virtual_keyboard_manager_v1",
                5,
                "create_virtual_keyboard",
                &["wl_seat#4", &vk_name],
            ),
            request("zwp_input_method_v2", im, "grab_keyboard", &[&grab_name]),
            event(
                "zwp_input_method_keyboard_grab_v2",
                grab,
                "keymap",
                &["1", "fd 30", "64121"],
            ),
            event(
                "zwp_input_method_keyboard_grab_v2",
                grab,
                "repeat_info",
                &["25", "600"],
            ),
            event(
                "zwp_input_method_keyboard_grab_v2",
                grab,
                "modifiers",
                &["7", "0", "0", "0", "0"],
            ),
            request(
                "zwp_virtual_keyboard_v1",
                vk,
                "keymap",
                &["1", "fd 31", "64121"],
            ),
            request(
                "zwp_virtual_keyboard_v1",
                vk,
                "modifiers",
                &["0", "0", "0", "0"],
            ),
            event(
                "zwp_input_method_keyboard_grab_v2",
                grab,
                "key",
                &["8", "100", "42", "1"],
            ),
            event(
                "zwp_input_method_keyboard_grab_v2",
                grab,
                "modifiers",
                &["9", "1", "0", "0", "0"],
            ),
            request(
                "zwp_virtual_keyboard_v1",
                vk,
                "modifiers",
                &["1", "0", "0", "0"],
            ),
            event("zwp_input_method_v2", im, "deactivate", &[]),
            event("zwp_input_method_v2", im, "done", &[]),
            request("zwp_input_method_keyboard_grab_v2", grab, "release", &[]),
            request("zwp_virtual_keyboard_v1", vk, "destroy", &[]),
        ]
    }

    #[test]
    fn activations_that_keep_the_assumptions_report_no_departure() {
        let mut log = activation(12, 20, 21);
        log.extend(activation(12, 22, 23));

        let r = report(&log);

        assert_eq!(r.departures, Vec::<String>::new());
        assert_eq!(
            (
                r.activations,
                r.virtual_keyboards,
                r.grabs,
                r.virtual_modifiers
            ),
            (2, 2, 2, 4)
        );
    }

    #[test]
    fn a_virtual_keyboard_kept_across_activations_is_a_departure() {
        let mut log = activation(12, 20, 21);
        log.retain(|m| !(m.interface == "zwp_virtual_keyboard_v1" && m.name == "destroy"));
        let mut second = activation(12, 22, 21);
        second.retain(|m| m.name != "create_virtual_keyboard");
        log.extend(second);

        let r = report(&log);

        assert_eq!(r.departures.len(), 2, "{:?}", r.departures);
        assert!(
            r.departures[0].contains("deactivation 1") && r.departures[0].contains("keyboard"),
            "{:?}",
            r.departures
        );
        assert!(
            r.departures[1].contains("activation 2") && r.departures[1].contains("0 virtual"),
            "{:?}",
            r.departures
        );
    }

    #[test]
    fn virtual_modifiers_that_are_not_the_grabs_are_a_departure() {
        let mut log = activation(12, 20, 21);
        let last_modifiers = log
            .iter()
            .rposition(|m| m.sent && m.name == "modifiers")
            .expect("modifiers");
        log[last_modifiers].args = vec!["0".into(), "0".into(), "0".into(), "0".into()];

        let r = report(&log);

        assert_eq!(r.departures.len(), 1, "{:?}", r.departures);
        assert!(
            r.departures[0].contains("modifiers") && r.departures[0].contains("[\"1\""),
            "{:?}",
            r.departures
        );
    }

    #[test]
    fn a_virtual_keymap_of_another_size_is_a_departure() {
        let mut log = activation(12, 20, 21);
        let keymap = log
            .iter()
            .position(|m| m.sent && m.name == "keymap")
            .expect("a keymap");
        log[keymap].args[2] = "512".into();

        let r = report(&log);

        assert_eq!(r.departures.len(), 1, "{:?}", r.departures);
        assert!(r.departures[0].contains("keymap"), "{:?}", r.departures);
    }

    #[test]
    fn two_grabs_in_one_activation_are_a_departure() {
        let mut log = activation(12, 20, 21);
        let grab = log
            .iter()
            .position(|m| m.name == "grab_keyboard")
            .expect("a grab");
        log.insert(
            grab + 1,
            request(
                "zwp_input_method_v2",
                12,
                "grab_keyboard",
                &["new id zwp_input_method_keyboard_grab_v2#24"],
            ),
        );

        let r = report(&log);

        assert_eq!(r.grabs, 2);
        assert_eq!(r.departures.len(), 1, "{:?}", r.departures);
        assert!(r.departures[0].contains("2 grabs"), "{:?}", r.departures);
    }

    /// `activation`, its grab's Shift released before the deactivation.
    fn released_activation(im: u32, grab: u32, vk: u32) -> Vec<ClientMessage> {
        let mut log = activation(im, grab, vk);
        let deactivate = log
            .iter()
            .position(|m| m.name == "deactivate")
            .expect("a deactivation");
        log.insert(
            deactivate,
            event(
                "zwp_input_method_keyboard_grab_v2",
                grab,
                "key",
                &["10", "120", "42", "0"],
            ),
        );
        log
    }

    #[test]
    fn deactivations_after_the_releases_find_no_key_held() {
        let mut log = released_activation(12, 20, 21);
        log.extend(released_activation(12, 20, 21));

        assert_eq!(deactivations_holding_keys(&log), Vec::<String>::new());
    }

    /// The release of the key reaches the grab only after the deactivation, once the input
    /// method let go of the grab (libwayland prints it as discarded): too late.
    #[test]
    fn a_deactivation_before_the_release_is_reported() {
        let mut log = activation(12, 20, 21);
        log.push(event(
            "zwp_input_method_keyboard_grab_v2",
            20,
            "key",
            &["10", "120", "42", "0"],
        ));
        log.extend(released_activation(12, 20, 21));

        let held = deactivations_holding_keys(&log);

        assert_eq!(held.len(), 1, "{held:?}");
        assert!(
            held[0].contains("deactivation 1")
                && held[0].contains("#20")
                && held[0].contains("\"42\""),
            "{held:?}"
        );
    }

    /// The input method exits (a restart) while its grab holds a key: it releases the grab
    /// itself, without a deactivation, and a new connection starts afresh.
    #[test]
    fn a_grab_the_input_method_releases_itself_is_not_reported() {
        let mut log = activation(12, 20, 21);
        let deactivate = log
            .iter()
            .position(|m| m.name == "deactivate")
            .expect("a deactivation");
        log.truncate(deactivate);
        log.push(request(
            "zwp_input_method_keyboard_grab_v2",
            20,
            "release",
            &[],
        ));
        log.push(request(
            "wl_display",
            1,
            "get_registry",
            &["new id wl_registry#2"],
        ));
        log.extend(released_activation(12, 20, 21));

        assert_eq!(deactivations_holding_keys(&log), Vec::<String>::new());
    }

    /// A restart: the old connection ends while active (its objects go with it), and the
    /// new one starts from its registry.
    #[test]
    fn a_new_connection_starts_afresh() {
        let mut log = activation(12, 20, 21);
        log.truncate(log.len() - 4);
        log.push(request(
            "wl_display",
            1,
            "get_registry",
            &["new id wl_registry#2"],
        ));
        log.extend(activation(12, 20, 21));

        let r = report(&log);

        assert_eq!(r.departures, Vec::<String>::new());
        assert_eq!(r.activations, 2);
    }

    /// foot's text input over one typing: enabled (commit 1), the reading as preedits, the
    /// conversion, then foot's commit of its new cursor rectangle.
    const FOOT: &str = "\
[1.000] {Default Queue} zwp_text_input_v3#18.enter(wl_surface#3)
[1.001] {Default Queue}  -> zwp_text_input_v3#18.enable()
[1.002] {Default Queue}  -> zwp_text_input_v3#18.commit()
[1.100] {Default Queue} zwp_text_input_v3#18.preedit_string(\"▽にほんご\", 15, 15)
[1.101] {Default Queue} zwp_text_input_v3#18.done(1)
[1.102] {Default Queue} zwp_text_input_v3#18.preedit_string(\"▼日本語\", 12, 12)
[1.103] {Default Queue} zwp_text_input_v3#18.done(1)
[1.120] {Default Queue}  -> zwp_text_input_v3#18.set_cursor_rectangle(42, 16, 1, 16)
[1.121] {Default Queue}  -> zwp_text_input_v3#18.commit()
";

    #[test]
    fn foot_caught_up_once_it_committed_after_the_conversions_done() {
        let lines: Vec<&str> = FOOT.lines().collect();
        let before_its_commit = messages(&lines[..lines.len() - 1].join("\n"));
        assert!(!text_input_caught_up(&before_its_commit, "▼日本語", 1));
        assert!(text_input_caught_up(&messages(FOOT), "▼日本語", 1));
        assert!(
            !text_input_caught_up(&messages(FOOT), "▼日本語", 2),
            "the second conversion did not come"
        );
        assert!(!text_input_caught_up(&messages(FOOT), "日本語", 1));
    }

    /// The S5 wave 8 flake: foot's commit of its cursor rectangle crossed the conversion's
    /// `done`, whose serial was stale; foot drops it, and its commit is on its way already.
    #[test]
    fn foot_caught_up_at_a_stale_done_of_the_conversion() {
        let log = FOOT.replace(
            "[1.101] {Default Queue} zwp_text_input_v3#18.done(1)",
            "[1.101] {Default Queue} zwp_text_input_v3#18.done(1)\n\
             [1.101] {Default Queue}  -> zwp_text_input_v3#18.commit()",
        );
        let lines: Vec<&str> = log.lines().collect();
        let at_the_done = messages(&lines[..lines.len() - 2].join("\n"));
        assert!(text_input_caught_up(&at_the_done, "▼日本語", 1));
    }
}
