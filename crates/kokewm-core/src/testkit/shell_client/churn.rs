// SPDX-License-Identifier: GPL-3.0-or-later
//! `toplevel-churn --count N` (m6-plan 7.0, 7.1 s11-events; m6-s11 3): the client maps a
//! small window and unmaps it, N times, each titled with the test's mark and its number
//! ([`CHURN_TITLE`]`-<n>`), so that kokeWM tells its subscribers of each; it records how many
//! it mapped and unmapped, never a title. Each window waits for its first configure, which
//! comes once the policy (the C# host on the TTY) placed it.

use std::io::Write;
use std::time::Duration;

use koke_ipc::Value;

use super::records::record;
use super::{Ended, ShellClientError};
use crate::testkit::client::TestClient;

/// The start of each churned window's title: the test's mark, which no record or log may
/// hold (m6-plan 2.1 の 14).
pub const CHURN_TITLE: &str = "S11-TITLE";

/// How often the client records its progress, in windows.
const PROGRESS_EVERY: usize = 500;

/// How long a window may wait for its first configure before the churn gives up.
const CONFIGURE_WAIT: Duration = Duration::from_secs(10);

/// Maps and unmaps `count` windows on `client` (connected, its globals bound), recording its
/// progress to `out` (`now_ms` the time of each record). `Done` once every window was
/// unmapped; `TimedOut` if a window was not configured in time.
pub fn run_toplevel_churn(
    client: &mut TestClient,
    count: usize,
    mut now_ms: impl FnMut() -> u64,
    out: &mut impl Write,
) -> Result<Ended, ShellClientError> {
    let progress = |out: &mut dyn Write, t: u64, mapped: usize, unmapped: usize| {
        writeln!(
            out,
            "{}",
            record(
                t,
                &[
                    ("mapped", Value::from(mapped)),
                    ("unmapped", Value::from(unmapped)),
                ],
            )
        )
        .and_then(|()| out.flush())
    };
    progress(&mut *out, now_ms(), 0, 0)?;
    for n in 1..=count {
        let window = client.create_toplevel_without_commit()?;
        client.set_title(window, &format!("{CHURN_TITLE}-{n}"))?;
        client.commit(window)?;
        client.roundtrip_blocking()?;
        let asked = now_ms();
        while !client.is_configured(window) {
            if Duration::from_millis(now_ms().saturating_sub(asked)) >= CONFIGURE_WAIT {
                progress(&mut *out, now_ms(), n - 1, n - 1)?;
                return Ok(Ended::TimedOut);
            }
            std::thread::sleep(Duration::from_millis(1));
            client.roundtrip_blocking()?;
        }
        client.ack_configure_and_attach(window)?;
        client.roundtrip_blocking()?;
        client.destroy_toplevel(window)?;
        if n % PROGRESS_EVERY == 0 || n == count {
            client.roundtrip_blocking()?;
            progress(&mut *out, now_ms(), n, n)?;
        }
    }
    Ok(Ended::Done)
}
