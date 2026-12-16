// SPDX-License-Identifier: GPL-3.0-or-later
//! The signals that end a run early, restoring first: each handler only stores the signal's
//! number in the stop flag, which the probe checks before every commit and at least every
//! 50 ms (see `sequence`). The handlers use SA_RESTART, so an ioctl in flight completes.

use std::io;
use std::os::raw::c_int;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGTSTP};

/// The script's timeout (TERM), a closed terminal (HUP), and the keys that send a signal on
/// the VT once SysRq+R gives it the keyboard back: Ctrl+C (INT), Ctrl+\ (QUIT, which would
/// otherwise end the probe without a restore) and Ctrl+Z (TSTP, which would otherwise stop
/// it with HDR on until the script's KILL). TTIN and TTOU keep their default: the probe
/// never reads the terminal, and a VT's default termios has no TOSTOP (tty_std_termios).
pub(crate) const STOP_SIGNALS: [c_int; 5] = [SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGTSTP];

/// Makes each of `STOP_SIGNALS` store its number in `stop`.
pub(crate) fn watch(stop: &Arc<AtomicUsize>) -> io::Result<()> {
    for signal in STOP_SIGNALS {
        let number = usize::try_from(signal).unwrap_or(usize::MAX);
        signal_hook::flag::register_usize(signal, stop.clone(), number)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use signal_hook::low_level::raise;

    use super::*;

    #[test]
    fn the_keys_on_the_vt_stop_the_probe_instead_of_killing_or_suspending_it() {
        for key in [SIGQUIT, SIGTSTP] {
            assert!(
                STOP_SIGNALS.contains(&key),
                "signal {key} (Ctrl+\\ or Ctrl+Z) would end or stop the probe without a restore"
            );
        }
        let stop = Arc::new(AtomicUsize::new(0));
        watch(&stop).unwrap();
        for signal in STOP_SIGNALS {
            stop.store(0, Ordering::SeqCst);
            raise(signal).unwrap();
            assert_eq!(
                stop.load(Ordering::SeqCst),
                usize::try_from(signal).unwrap()
            );
        }
    }
}
