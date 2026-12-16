// SPDX-License-Identifier: GPL-3.0-or-later
//! The kokectl commands of an M2 TTY run (S6): the run's `kokectl`, `tty-run.sh`'s wrapper of
//! the subject's, keeps each command typed (or run by the run's helper scripts) in
//! `kokectl.log`: a line with the time, the exit code and the arguments,
//! `<time> exit=<code> kokectl <args>`, then kokectl's answer, each line after `  | `.

/// One kokectl command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KokectlCommand {
    pub(crate) time: String,
    /// kokectl's exit code: 0 done, 1 refused, 2 a usage error, 3 kokeWM not reached.
    pub(crate) exit: Option<u8>,
    /// Its arguments, joined by spaces: `output DP-2 hdr on --save`.
    pub(crate) args: String,
    /// What it printed, out and error.
    pub(crate) answer: Vec<String>,
}

/// kokectl's exit code for a request kokeWM refused.
pub(crate) const REFUSED: u8 = 1;
/// kokectl's exit code for arguments it does not take (a typing error).
pub(crate) const USAGE: u8 = 2;

/// The commands of `log`, in order; the lines that start no command and follow none are
/// left out.
pub(crate) fn commands(log: &str) -> Vec<KokectlCommand> {
    let mut commands: Vec<KokectlCommand> = Vec::new();
    for line in log.lines() {
        if let Some(answer) = line.strip_prefix("  | ") {
            if let Some(command) = commands.last_mut() {
                command.answer.push(answer.to_owned());
            }
            continue;
        }
        let mut words = line.splitn(3, ' ');
        let (Some(time), Some(exit), Some(rest)) = (words.next(), words.next(), words.next())
        else {
            continue;
        };
        let (Some(exit), Some(args)) = (exit.strip_prefix("exit="), rest.strip_prefix("kokectl"))
        else {
            continue;
        };
        commands.push(KokectlCommand {
            time: time.to_owned(),
            exit: exit.parse().ok(),
            args: args.trim_start().to_owned(),
            answer: Vec::new(),
        });
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::{KokectlCommand, commands};

    #[test]
    fn each_command_is_read_with_its_exit_code_and_answer() {
        let log = "\
2026-10-05T01:16:00.000001Z exit=0 kokectl output * power off
2026-10-05T01:16:30.000001Z exit=1 kokectl output DP-2 hdr on
  | kokectl: kokeWM refused (refused): DP-2: HDR is driven up to 60 Hz, and the mode is
  | 143.998 Hz (hdr_max_refresh_hz in config.toml's [outputs])
2026-10-05T01:16:40.000001Z exit=0 kokectl debug census
  | clients                 3             0
";
        assert_eq!(
            commands(log),
            [
                KokectlCommand {
                    time: "2026-10-05T01:16:00.000001Z".to_owned(),
                    exit: Some(0),
                    args: "output * power off".to_owned(),
                    answer: vec![],
                },
                KokectlCommand {
                    time: "2026-10-05T01:16:30.000001Z".to_owned(),
                    exit: Some(1),
                    args: "output DP-2 hdr on".to_owned(),
                    answer: vec![
                        "kokectl: kokeWM refused (refused): DP-2: HDR is driven up to 60 Hz, \
                         and the mode is"
                            .to_owned(),
                        "143.998 Hz (hdr_max_refresh_hz in config.toml's [outputs])".to_owned(),
                    ],
                },
                KokectlCommand {
                    time: "2026-10-05T01:16:40.000001Z".to_owned(),
                    exit: Some(0),
                    args: "debug census".to_owned(),
                    answer: vec!["clients                 3             0".to_owned()],
                },
            ]
        );
    }

    #[test]
    fn a_line_that_is_no_command_is_left_out() {
        let log = "  | an answer of no command\n\
                   2026-10-05T01:16:00.000001Z exit=x kokectl version\n\
                   something else\n";
        assert_eq!(
            commands(log),
            [KokectlCommand {
                time: "2026-10-05T01:16:00.000001Z".to_owned(),
                exit: None,
                args: "version".to_owned(),
                answer: vec![],
            }]
        );
    }
}
