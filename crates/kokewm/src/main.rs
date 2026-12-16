// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM entry point. Everything but argument handling lives in `kokewm-core`.

#[cfg(test)]
mod child_process;
mod log_writer;

use std::ffi::OsStr;
use std::path::PathBuf;
use std::{io, process};

use kokewm_core::app::{Command, InstallLayout, LaunchConfig, run};
use log_writer::{Delivery, LogWriter};
use tracing::Subscriber;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::format::{DefaultFields, Format};
use tracing_subscriber::fmt::{self, MakeWriter};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt as _;

/// The log filter: a `tracing` level name (default `info`), or `EnvFilter` directives such
/// as `kokewm_core::output::nested=trace` (over `info` unless they name a level).
const LOG_ENV: &str = "KOKEWM_LOG";
/// The wire log's variable: set to `1`, `client` or `server`, wayland-backend writes each
/// protocol message of that side to stderr on the thread that sends or dispatches it (the
/// event loop's).
const WIRE_LOG_ENV: &str = "WAYLAND_DEBUG";
/// Which build this is, logged at the start, and the build the heavy effects' trial
/// markers are kept for: `KOKEWM_BUILD_ID` when it was built (`scripts/tty-run.sh
/// --build-id` makes one from the source tree).
const BUILD_ID: &str = match option_env!("KOKEWM_BUILD_ID") {
    Some(id) => id,
    None => "unknown",
};
/// Where an installed kokewm finds its data (`/usr/share/kokewm`) and its libraries
/// (`/usr/lib/kokewm`): `KOKEWM_DATADIR` and `KOKEWM_LIBDIR` when it was built, neither in a
/// cargo build (m3-plan 3 の 38). `--data-dir` and `--lib-dir` override them.
const DATA_DIR: Option<&str> = install_dir(option_env!("KOKEWM_DATADIR"));
const LIB_DIR: Option<&str> = install_dir(option_env!("KOKEWM_LIBDIR"));

fn main() {
    // The trampoline the processes kokeWM starts go through (judgment-log 135): first, with
    // nothing set up, as it execs the program at once.
    if std::env::args_os().nth(1).as_deref()
        == Some(OsStr::new(kokewm_core::app::EXEC_WITH_OPEN_FILES_FLAG))
    {
        process::exit(kokewm_core::app::exec_with_open_files(std::env::args_os()));
    }
    if std::env::args_os().nth(1).as_deref() == Some(OsStr::new("--version")) {
        println!("kokewm {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // The checking child of users' shaders (m7-plan 4.7): before anything else is set up.
    if std::env::args_os().nth(1).as_deref() == Some(OsStr::new(kokewm_core::app::CHECK_SPIRV_FLAG))
    {
        process::exit(kokewm_core::app::check_spirv());
    }
    // The pipeline helper of users' shaders (m7-plan 4.7).
    if std::env::args_os().nth(1).as_deref()
        == Some(OsStr::new(kokewm_core::app::MAKE_PIPELINE_FLAG))
    {
        process::exit(kokewm_core::app::make_pipeline());
    }
    // The process of the unit that holds the graphical session (fix 4): lives while kokeWM
    // does.
    if std::env::args_os().nth(1).as_deref()
        == Some(OsStr::new(kokewm_core::app::HOLD_SESSION_FLAG))
    {
        process::exit(kokewm_core::app::hold_session(std::env::args_os()));
    }
    // The Vulkan driver of the GPU the TTY backend opens, for the session's launcher
    // (judgment-log 143.4): read-only, before anything is set up.
    if std::env::args_os().nth(1).as_deref()
        == Some(OsStr::new(kokewm_core::app::VULKAN_DRIVER_FLAG))
    {
        process::exit(kokewm_core::app::print_vulkan_driver(std::env::args_os()));
    }
    // The scripts' reaper (R-03): runs a command and ends what it leaves behind.
    if std::env::args_os().nth(1).as_deref() == Some(OsStr::new(kokewm_core::reap::FLAG)) {
        process::exit(kokewm_core::reap::main(std::env::args_os()));
    }
    let layout = InstallLayout::new(DATA_DIR.map(PathBuf::from), LIB_DIR.map(PathBuf::from));
    let code = match Command::parse(std::env::args_os(), layout) {
        Ok(Command::Run(mut config)) => {
            config.set_build_id(BUILD_ID);
            let mut log_writer = init_logging();
            tracing::info!(build = %BUILD_ID, "kokewm starting");
            let code = match run(*config, || log_writer.start()) {
                Ok(status) => status.code(),
                Err(e) => {
                    let code = e.exit_code();
                    tracing::error!("{:#}", anyhow::Error::new(e).context("kokewm failed"));
                    code
                }
            };
            log_writer.finish();
            code
        }
        // Nothing starts: the configuration is read and reported.
        Ok(Command::CheckConfig(check)) => check.run(&mut io::stdout(), &mut io::stderr()),
        Err(e) => {
            eprintln!("kokewm: {e}\n\n{}", LaunchConfig::USAGE);
            1
        }
    };
    process::exit(code);
}

/// `dir`, an absolute path: a build with a relative or empty one does not compile.
const fn install_dir(dir: Option<&'static str>) -> Option<&'static str> {
    if let Some(dir) = dir {
        assert!(
            matches!(dir.as_bytes().first(), Some(b'/')),
            "KOKEWM_DATADIR and KOKEWM_LIBDIR must be absolute paths"
        );
    }
    dir
}

/// Logs to stderr (stdout carries the `KOKEWM_READY` line) through a bounded off-thread
/// writer (a direct one under the wire log, [`delivery`]) and the filter of `KOKEWM_LOG`
/// under the [`key_cap`]; a filter that cannot be used is reported and `info` is used. The
/// returned [`LogWriter`] starts no thread until [`LogWriter::start`] is called after signal
/// and `RLIMIT_NOFILE` setup in `run`. A panic's message follows the lines logged before it
/// ([`LogWriter::install_panic_flush`]).
fn init_logging() -> LogWriter {
    let value = std::env::var(LOG_ENV).ok();
    let (filter, refused) = match log_filter(value.as_deref()) {
        Ok(filter) => (filter, None),
        Err(e) => (EnvFilter::new(LevelFilter::INFO.to_string()), Some(e)),
    };
    let (writer, handle) = LogWriter::stderr(delivery(std::env::var_os(WIRE_LOG_ENV).as_deref()));
    handle.install_panic_flush();
    tracing_subscriber::registry()
        .with(filter)
        .with(key_cap())
        .with(log_format(writer))
        .init();
    if let Some(e) = refused {
        tracing::warn!("{LOG_ENV}={value:?} is not used ({e:#}); logging at info");
    }
    handle
}

/// How kokewm's log lines reach stderr, given the wire log's variable: while it turns the
/// wire log on (either side's: kokewm is the nested mode's client too), on the thread that
/// logs them, as the wire log's lines are, so that the two keep their order (the nested e2e
/// reads a commit's presenter line against its wire lines); otherwise, another value
/// included, through the `kokewm-log` thread.
fn delivery(wire_log: Option<&OsStr>) -> Delivery {
    match wire_log.and_then(OsStr::to_str) {
        Some("1" | "client" | "server") => Delivery::Direct,
        _ => Delivery::Queued,
    }
}

/// kokewm's log lines on `writer`: tracing-subscriber's default format (the time, the level,
/// the target, the message, then the fields), colored unless `NO_COLOR` is set, as the
/// scripts set it. The scripts and tty_report read these lines (kokewm-core's fixture
/// `recovery-log.txt`).
fn log_format<S, W>(writer: W) -> fmt::Layer<S, DefaultFields, Format, W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + 'static,
{
    fmt::layer().with_writer(writer)
}

/// The cap over every filter (m2-plan 3.40: no level logs a key's keysym or keycode):
/// Smithay's keyboard logs each key's keysym at trace, and its keycode in the key's span,
/// so it logs nothing below debug. zbus logs the messages it reads and writes at trace,
/// whose bodies may hold window titles and tokens (m3-plan 3 の 51): the same cap.
fn key_cap() -> Targets {
    Targets::new()
        .with_default(LevelFilter::TRACE)
        .with_target("smithay::input::keyboard", LevelFilter::DEBUG)
        .with_target("zbus", LevelFilter::DEBUG)
}

/// The filter of a `KOKEWM_LOG` value: `EnvFilter` directives, of which a plain level name
/// is one, over `info` unless one of them is a plain level. (Alone, a directive for a
/// target would silence every other target.) A single word must be a level name: as a
/// directive it would name a target, most likely by a typo.
fn log_filter(value: Option<&str>) -> anyhow::Result<EnvFilter> {
    let value = value.unwrap_or_default();
    let directives: Vec<&str> = value
        .split(',')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .collect();
    let is_level = |directive: &str| directive.parse::<LevelFilter>().is_ok();
    if let [word] = directives[..]
        && !word.contains(['=', '['])
        && !is_level(word)
    {
        anyhow::bail!("{word:?} is no level name");
    }
    let base = if directives.iter().any(|d| is_level(d)) {
        ""
    } else {
        "info,"
    };
    Ok(EnvFilter::builder().parse(format!("{base}{value}"))?)
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use tracing::Level;
    use tracing::level_filters::LevelFilter;
    use tracing_subscriber::layer::SubscriberExt;

    use super::{
        Delivery, LOG_ENV, WIRE_LOG_ENV, delivery, init_logging, install_dir, key_cap, log_filter,
        log_format,
    };
    use crate::child_process::{is_child, run_child};

    /// Appends what the log format writes to a shared text.
    struct Appender(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Appender {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// The format that main.rs installs writes the lines that the scripts and tty_report read
    /// as kokewm-core's fixture `recovery-log.txt` has them (kokewm-core's recovery test
    /// pins the recovery's own lines in it): here its first two lines, `Debug` fields,
    /// `Display` ones and a `bool`, the time only by its shape. Without colors, as the
    /// scripts run kokewm (`NO_COLOR=1`).
    #[test]
    fn the_log_format_writes_the_lines_the_scripts_read() {
        const PINNED: &str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../kokewm-core/tests/fixtures/recovery-log.txt"
        ));
        #[derive(Debug)]
        enum Cause {
            Injected,
        }
        let text = Arc::new(Mutex::new(Vec::new()));
        let format = log_format({
            let text = Arc::clone(&text);
            move || Appender(Arc::clone(&text))
        })
        .with_ansi(false);

        tracing::subscriber::with_default(tracing_subscriber::registry().with(format), || {
            tracing::warn!(target: "kokewm_core::app::recovery", cause = ?Cause::Injected, "gpu lost");
            tracing::info!(
                target: "kokewm_core::app::recovery",
                n = 1_u64,
                epoch = 5_u64,
                timeline_from = 100_u64,
                outcome = %"idle",
                devices = 1_u64,
                cause = ?Cause::Injected,
                submit_failed = false,
                "gpu recovered"
            );
        });

        let text = String::from_utf8(text.lock().unwrap().clone()).unwrap();
        let shape = |line: &str| {
            let (time, rest) = line.split_once(' ').unwrap_or((line, ""));
            (
                time.replace(|c: char| c.is_ascii_digit(), "0"),
                rest.to_owned(),
            )
        };
        assert_eq!(
            text.lines().map(shape).collect::<Vec<_>>(),
            PINNED.lines().take(2).map(shape).collect::<Vec<_>>(),
            "written:\n{text}"
        );
    }

    /// J-12082 m4: `init_logging` installs the hook that writes the queued lines before a
    /// panic's message (`LogWriter::install_panic_flush`): a child process that logs a line
    /// through it and panics writes the line first, and exits with 101 (libtest's code for a
    /// failed test). The child runs without libtest's capture, `KOKEWM_LOG` and the wire log,
    /// with `NO_COLOR` as the scripts run kokewm.
    #[test]
    fn a_panic_after_init_logging_writes_the_logged_line_first() {
        let test = "a_panic_after_init_logging_writes_the_logged_line_first";
        if is_child(module_path!(), test) {
            let _writer = init_logging();
            tracing::info!("first");
            panic!("the child panics after its line");
        }

        let ended = run_child(module_path!(), test, |child| {
            child
                .env_remove(LOG_ENV)
                .env_remove(WIRE_LOG_ENV)
                .env("NO_COLOR", "1");
        });

        assert_eq!(ended.code, Some(101), "{ended}");
        assert!(ended.stdout.contains(" 1 failed;"), "{ended}");
        let lines: Vec<&str> = ended.stderr.lines().collect();
        let line = lines
            .iter()
            .position(|line| line.ends_with(" INFO kokewm::tests: first"));
        let message = lines
            .iter()
            .position(|line| line.contains("the child panics after its line"));
        assert!(
            matches!((line, message), (Some(line), Some(message)) if line < message),
            "the line comes before the panic's message: {ended}"
        );
    }

    /// UB2C-1: under the wire log (`WAYLAND_DEBUG` set to a value wayland-backend writes it
    /// for) kokewm writes its log lines on the thread that logs them, so they keep their order
    /// with the wire lines that thread writes; otherwise, another value included, its
    /// `kokewm-log` thread writes them.
    #[test]
    fn the_wire_log_makes_log_lines_direct() {
        use std::ffi::OsStr;

        for value in ["client", "server", "1"] {
            assert_eq!(
                delivery(Some(OsStr::new(value))),
                Delivery::Direct,
                "{value}"
            );
        }
        for value in ["", "0", "yes"] {
            assert_eq!(
                delivery(Some(OsStr::new(value))),
                Delivery::Queued,
                "{value:?}"
            );
        }
        assert_eq!(delivery(None), Delivery::Queued);
    }

    #[test]
    fn plain_level_names_set_the_level() {
        for (value, level) in [
            ("trace", LevelFilter::TRACE),
            ("DEBUG", LevelFilter::DEBUG),
            ("info", LevelFilter::INFO),
            ("warn", LevelFilter::WARN),
            ("error", LevelFilter::ERROR),
            ("off", LevelFilter::OFF),
        ] {
            let filter = log_filter(Some(value)).expect("a level name");
            assert_eq!(filter.max_level_hint(), Some(level), "{value}");
        }
    }

    #[test]
    fn unset_or_empty_logs_at_info() {
        for value in [None, Some("")] {
            let filter = log_filter(value).expect("the default");
            assert_eq!(
                filter.max_level_hint(),
                Some(LevelFilter::INFO),
                "{value:?}"
            );
        }
    }

    #[test]
    fn directives_raise_one_target_above_the_rest() {
        let filter =
            log_filter(Some("info,kokewm_core::output::nested=trace")).expect("directives");
        let subscriber = tracing_subscriber::registry().with(filter);
        tracing::subscriber::with_default(subscriber, || {
            assert!(tracing::enabled!(
                target: "kokewm_core::output::nested::presenter",
                Level::TRACE
            ));
            assert!(tracing::enabled!(target: "kokewm_core::app::nested", Level::INFO));
            assert!(!tracing::enabled!(target: "kokewm_core::app::nested", Level::DEBUG));
        });
    }

    #[test]
    fn directives_without_a_level_of_their_own_keep_every_other_target_at_info() {
        let filter = log_filter(Some("kokewm_core::output::nested=trace")).expect("a directive");
        let subscriber = tracing_subscriber::registry().with(filter);
        tracing::subscriber::with_default(subscriber, || {
            assert!(tracing::enabled!(
                target: "kokewm_core::output::nested::presenter",
                Level::TRACE
            ));
            assert!(tracing::enabled!(target: "koke_gpu::validation", Level::ERROR));
            assert!(tracing::enabled!(target: "kokewm_core::app::nested", Level::INFO));
            assert!(!tracing::enabled!(target: "kokewm_core::app::nested", Level::DEBUG));
        });
    }

    /// m2-plan 3.40: no level logs a key's keysym or keycode. Smithay's keyboard logs both
    /// at trace (each key's keysym, and its keycode in the key's span), so it logs nothing
    /// below debug whatever the filter says; the rest logs as the filter says.
    #[test]
    fn smithays_keyboard_logs_no_key_at_any_level() {
        let keyboard = "smithay::input::keyboard";
        for value in [
            "trace",
            "smithay=trace",
            "trace,smithay::input::keyboard=trace",
        ] {
            let filter = log_filter(Some(value)).expect("a filter");
            let subscriber = tracing_subscriber::registry().with(filter).with(key_cap());
            tracing::subscriber::with_default(subscriber, || {
                assert!(
                    !tracing::event_enabled!(target: "smithay::input::keyboard", Level::TRACE),
                    "{value}: {keyboard}'s events"
                );
                assert!(
                    !tracing::span_enabled!(target: "smithay::input::keyboard", Level::TRACE),
                    "{value}: {keyboard}'s spans"
                );
                assert!(
                    tracing::event_enabled!(target: "smithay::input::keyboard", Level::DEBUG),
                    "{value}"
                );
                assert!(
                    tracing::event_enabled!(target: "smithay::input::pointer", Level::TRACE),
                    "{value}"
                );
            });
        }
        let filter = log_filter(Some("info")).expect("a filter");
        let subscriber = tracing_subscriber::registry().with(filter).with(key_cap());
        tracing::subscriber::with_default(subscriber, || {
            assert!(
                !tracing::event_enabled!(target: "smithay::input::keyboard", Level::DEBUG),
                "the cap never raises a level"
            );
        });
    }

    /// m3-plan 3 の 51: zbus logs messages (their bodies may hold window titles or
    /// tokens) at trace, so it logs nothing below debug whatever the filter says.
    #[test]
    fn zbus_logs_no_message_at_any_level() {
        for value in ["trace", "zbus=trace", "trace,zbus::connection=trace"] {
            let filter = log_filter(Some(value)).expect("a filter");
            let subscriber = tracing_subscriber::registry().with(filter).with(key_cap());
            tracing::subscriber::with_default(subscriber, || {
                assert!(
                    !tracing::event_enabled!(target: "zbus", Level::TRACE),
                    "{value}: zbus's events"
                );
                assert!(
                    !tracing::event_enabled!(target: "zbus::connection::socket_reader", Level::TRACE),
                    "{value}: zbus's events"
                );
                assert!(
                    !tracing::span_enabled!(target: "zbus::connection", Level::TRACE),
                    "{value}: zbus's spans"
                );
                assert!(
                    tracing::event_enabled!(target: "zbus::connection", Level::DEBUG),
                    "{value}"
                );
                assert!(
                    tracing::event_enabled!(target: "zbus_names", Level::DEBUG),
                    "{value}"
                );
            });
        }
        let filter = log_filter(Some("trace")).expect("a filter");
        let subscriber = tracing_subscriber::registry().with(filter).with(key_cap());
        tracing::subscriber::with_default(subscriber, || {
            assert!(
                tracing::event_enabled!(target: "koke_dbus::service", Level::TRACE),
                "kokeWM's own adapter logs as the filter says"
            );
        });
    }

    /// The built-in directories are absolute paths, or none.
    #[test]
    fn install_dirs_are_absolute_or_none() {
        assert_eq!(install_dir(None), None);
        assert_eq!(
            install_dir(Some("/usr/share/kokewm")),
            Some("/usr/share/kokewm")
        );
        for refused in ["", "usr/share/kokewm", "./share"] {
            let built = std::panic::catch_unwind(|| install_dir(Some(refused)));
            assert!(built.is_err(), "{refused:?}");
        }
    }

    #[test]
    fn typos_and_malformed_directives_are_refused() {
        for value in ["verbose", "debgu", "kokewm_core=verbose", "info,[unclosed"] {
            assert!(log_filter(Some(value)).is_err(), "{value:?}");
        }
    }
}
