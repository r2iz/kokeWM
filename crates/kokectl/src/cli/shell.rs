// SPDX-License-Identifier: GPL-3.0-or-later
//! The arguments of the commands on the windows, the workspaces, the lists of the outputs and
//! of the input devices, what a switchable share shows and the session (`toplevel`,
//! `workspace`, `outputs`, `input-devices`, `share`, `session`).

use koke_ipc::{Request, StateChange, WindowSelector, WindowState};

use super::{Command, UsageError, one_output, positive};
use crate::table::FOCUSED;

/// The command of `words`, whose first is one of these commands'.
pub(super) fn parse(words: &[&str]) -> Result<Command, UsageError> {
    match words {
        ["outputs", flags @ ..] => Flags::parse(flags, &[])?.asks(Request::Outputs),
        ["input-devices", flags @ ..] => Flags::parse(flags, &[])?.asks(Request::InputDevices),
        ["toplevel", "list", flags @ ..] => Flags::parse(flags, &[])?.asks(Request::ToplevelList),
        ["toplevel", "activate", id, flags @ ..] => {
            Flags::parse(flags, &[])?.asks(Request::ToplevelActivate { id: window(id)? })
        }
        ["toplevel", "close", id, flags @ ..] => {
            Flags::parse(flags, &[])?.asks(Request::ToplevelClose { id: window(id)? })
        }
        [
            "toplevel",
            action @ ("maximize" | "minimize" | "fullscreen"),
            id,
            to,
            flags @ ..,
        ] => Flags::parse(flags, &[])?.asks(Request::ToplevelState {
            id: window(id)?,
            state: match *action {
                "maximize" => WindowState::Maximized,
                "minimize" => WindowState::Minimized,
                _ => WindowState::Fullscreen,
            },
            to: state_change(action, to)?,
        }),
        ["toplevel", "move", id, x, y, flags @ ..] => {
            let flags = Flags::parse(flags, &["--output"])?;
            flags.asks(Request::ToplevelMove {
                id: window(id)?,
                x: coordinate(x)?,
                y: coordinate(y)?,
                output: flags.output()?,
            })
        }
        ["toplevel", "resize", id, width, height, flags @ ..] => {
            Flags::parse(flags, &[])?.asks(Request::ToplevelResize {
                id: window(id)?,
                width: positive("toplevel resize", width)?,
                height: positive("toplevel resize", height)?,
            })
        }
        ["toplevel", "send", id, flags @ ..] => {
            let flags = Flags::parse(flags, &["--workspace", "--output"])?;
            if flags.workspace.is_none() && flags.output.is_none() {
                return Err(UsageError(
                    "toplevel send needs --workspace WORKSPACE, --output NAME, or both".into(),
                ));
            }
            flags.asks(Request::ToplevelSend {
                id: window(id)?,
                workspace: flags.workspace.map(workspace).transpose()?,
                output: flags.output()?,
            })
        }
        ["workspace", "list", flags @ ..] => Flags::parse(flags, &[])?.asks(Request::WorkspaceList),
        ["workspace", "activate", id, flags @ ..] => {
            Flags::parse(flags, &[])?.asks(Request::WorkspaceActivate { id: workspace(id)? })
        }
        ["share", "window", id, flags @ ..] => {
            Flags::parse(flags, &[])?.asks(Request::ShareWindow { id: window(id)? })
        }
        ["share", "output", name, flags @ ..] => {
            Flags::parse(flags, &[])?.asks(Request::ShareOutput {
                output: match *name {
                    FOCUSED => None,
                    flag if flag.starts_with("--") => {
                        return Err(UsageError(format!("share output: unknown flag {flag}")));
                    }
                    name => Some(one_output(name, "share output")?),
                },
            })
        }
        ["share", "none", flags @ ..] => Flags::parse(flags, &[])?.asks(Request::ShareNothing),
        ["share", "status", flags @ ..] => Flags::parse(flags, &[])?.asks(Request::ShareStatus),
        ["session", "exit", flags @ ..] => Flags::parse(flags, &[])?.asks(Request::SessionExit),
        _ => Err(UsageError(format!("unknown command {:?}", words.join(" ")))),
    }
}

/// The flags after a command's words, each at most once, in any order.
#[derive(Default)]
struct Flags<'a> {
    json: bool,
    output: Option<&'a str>,
    workspace: Option<&'a str>,
}

impl<'a> Flags<'a> {
    /// The flags of `args`: `--json`, and those with a value the command `takes`.
    fn parse(args: &[&'a str], takes: &[&str]) -> Result<Self, UsageError> {
        let mut parsed = Self::default();
        let mut args = args.iter();
        while let Some(&arg) = args.next() {
            if arg == "--json" && !parsed.json {
                parsed.json = true;
                continue;
            }
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (arg, None),
            };
            let slot = match name {
                "--output" => &mut parsed.output,
                "--workspace" => &mut parsed.workspace,
                _ => return Err(unexpected(arg)),
            };
            if slot.is_some() || !takes.contains(&name) {
                return Err(unexpected(arg));
            }
            let value = inline
                .or_else(|| args.next().copied().filter(|next| !next.starts_with('-')))
                .filter(|value| !value.is_empty())
                .ok_or_else(|| UsageError(format!("{name} needs a value")))?;
            *slot = Some(value);
        }
        Ok(parsed)
    }

    /// `request`, its answer printed as `--json` says.
    fn asks(&self, request: Request) -> Result<Command, UsageError> {
        Ok(if self.json {
            Command::Json(request)
        } else {
            Command::Request(request)
        })
    }

    /// The output of `--output`, if given.
    fn output(&self) -> Result<Option<String>, UsageError> {
        self.output
            .map(|name| one_output(name, "--output"))
            .transpose()
    }
}

fn unexpected(arg: &str) -> UsageError {
    UsageError(format!("unexpected or repeated {arg:?}"))
}

/// The window `word` names: `--focused`, or an identifier.
pub(super) fn window(word: &str) -> Result<WindowSelector, UsageError> {
    if word == FOCUSED {
        return Ok(WindowSelector::Focused);
    }
    if word.is_empty() || word.starts_with('-') {
        return Err(UsageError(format!(
            "{word:?} is no window (an identifier of toplevel list, or {FOCUSED})"
        )));
    }
    Ok(word.into())
}

/// The workspace `word` names.
fn workspace(word: &str) -> Result<u32, UsageError> {
    word.parse().map_err(|_| {
        UsageError(format!(
            "{word:?} is no workspace's identifier (a number of workspace list)"
        ))
    })
}

/// `on`, `off` or `toggle`.
fn state_change(what: &str, word: &str) -> Result<StateChange, UsageError> {
    match word {
        "on" => Ok(StateChange::On),
        "off" => Ok(StateChange::Off),
        "toggle" => Ok(StateChange::Toggle),
        _ => Err(UsageError(format!(
            "{what}: {word:?} is not on, off or toggle"
        ))),
    }
}

/// `word` as a finite number.
fn coordinate(word: &str) -> Result<f64, UsageError> {
    word.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| UsageError(format!("toplevel move: {word:?} is not a number")))
}

#[cfg(test)]
mod tests {
    use koke_ipc::{Request, StateChange, WindowSelector, WindowState};

    use super::super::Command;
    use crate::table;

    fn parse(line: &str) -> Result<Command, String> {
        let args: Vec<_> = line.split_whitespace().map(Into::into).collect();
        super::super::parse(&args).map_err(|e| e.to_string())
    }

    fn state(id: WindowSelector, state: WindowState, to: StateChange) -> Request {
        Request::ToplevelState { id, state, to }
    }

    #[test]
    fn the_windows_commands_make_their_requests() {
        use StateChange::{Off, On, Toggle};
        use WindowSelector::Focused;
        use WindowState::{Fullscreen, Maximized, Minimized};

        let id = || WindowSelector::Id("0000002a.7".into());
        let table = [
            (
                "toplevel activate --focused",
                Request::ToplevelActivate { id: Focused },
            ),
            (
                "toplevel close --focused",
                Request::ToplevelClose { id: Focused },
            ),
            (
                "toplevel maximize 0000002a.7 on",
                state(id(), Maximized, On),
            ),
            (
                "toplevel minimize 0000002a.7 off",
                state(id(), Minimized, Off),
            ),
            (
                "toplevel fullscreen --focused toggle",
                state(Focused, Fullscreen, Toggle),
            ),
            (
                "toplevel move 0000002a.7 -10 20.5",
                Request::ToplevelMove {
                    id: id(),
                    x: -10.0,
                    y: 20.5,
                    output: None,
                },
            ),
            (
                "toplevel move --focused 0 0 --output DP-2",
                Request::ToplevelMove {
                    id: Focused,
                    x: 0.0,
                    y: 0.0,
                    output: Some("DP-2".into()),
                },
            ),
            (
                "toplevel resize --focused 1280 800",
                Request::ToplevelResize {
                    id: Focused,
                    width: 1280.0,
                    height: 800.0,
                },
            ),
            (
                "toplevel send 0000002a.7 --workspace 2",
                Request::ToplevelSend {
                    id: id(),
                    workspace: Some(2),
                    output: None,
                },
            ),
            (
                "toplevel send --focused --output=DP-4 --workspace=2",
                Request::ToplevelSend {
                    id: Focused,
                    workspace: Some(2),
                    output: Some("DP-4".into()),
                },
            ),
            (
                "share window --focused",
                Request::ShareWindow { id: Focused },
            ),
            ("share window 0000002a.7", Request::ShareWindow { id: id() }),
            (
                "share output DP-2",
                Request::ShareOutput {
                    output: Some("DP-2".into()),
                },
            ),
            (
                "share output --focused",
                Request::ShareOutput { output: None },
            ),
            ("share none", Request::ShareNothing),
            ("share status", Request::ShareStatus),
            ("session exit", Request::SessionExit),
        ];
        for (line, request) in table {
            assert_eq!(parse(line), Ok(Command::Request(request)), "{line:?}");
            let words: Vec<&str> = line.split_whitespace().collect();
            assert!(table::find(&words).is_some(), "{line:?} is in the table");
        }
    }

    #[test]
    fn json_asks_the_same_and_prints_the_answer_as_it_is() {
        for line in [
            "outputs",
            "input-devices",
            "toplevel list",
            "toplevel activate --focused",
            "toplevel close 0000002a.7",
            "toplevel maximize --focused on",
            "toplevel move --focused 1 2",
            "toplevel resize --focused 1 2",
            "toplevel send --focused --workspace 2",
            "workspace list",
            "workspace activate 2",
            "share window --focused",
            "share output --focused",
            "share none",
            "share status",
            "session exit",
        ] {
            let Ok(Command::Request(request)) = parse(line) else {
                panic!("{line:?}");
            };
            let json = format!("{line} --json");
            assert_eq!(parse(&json), Ok(Command::Json(request)), "{json:?}");
        }
        assert_eq!(
            parse("toplevel move --focused 1 2 --json --output DP-2"),
            Ok(Command::Json(Request::ToplevelMove {
                id: WindowSelector::Focused,
                x: 1.0,
                y: 2.0,
                output: Some("DP-2".into()),
            }))
        );
    }

    #[test]
    fn what_is_no_command_on_a_window_is_a_usage_error() {
        for line in [
            "toplevel activate --all",
            "toplevel activate -7",
            "toplevel activate --focused 0000002a.7",
            "toplevel list --json --json",
            "toplevel list --output DP-2",
            "toplevel list --json=yes",
            "toplevel maximize --focused",
            "toplevel maximize --focused yes",
            "toplevel hide --focused on",
            "toplevel move --focused 10",
            "toplevel move --focused 10 inf",
            "toplevel move --focused NaN 10",
            "toplevel move --focused ten 10",
            "toplevel move --focused 1 2 --output",
            "toplevel move --focused 1 2 --output=",
            "toplevel move --focused 1 2 --output --json",
            "toplevel move --focused 1 2 --output *",
            "toplevel move --focused 1 2 --output DP-2 --output DP-4",
            "toplevel move --focused 1 2 --workspace 2",
            "toplevel resize --focused 0 10",
            "toplevel resize --focused 10 -1",
            "toplevel resize --focused 10 inf",
            "toplevel resize --focused 10 10 --output DP-2",
            "toplevel send --focused",
            "toplevel send --focused --json",
            "share window --all",
            "share output *",
            "share output --all",
            "share output --focused DP-2",
            "toplevel send --focused --workspace web",
            "toplevel send --focused --workspace 2 --workspace 3",
            "toplevel send --workspace 2",
            "session",
            "session exit now",
            "session restart",
        ] {
            assert!(parse(line).is_err(), "{line:?}");
        }
        let missing = parse("toplevel send --focused").unwrap_err();
        assert!(missing.contains("--workspace"), "{missing}");
    }
}
