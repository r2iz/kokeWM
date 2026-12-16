// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounded waits on the D-Bus thread: a future raced against a deadline, or against another
//! future (the thread's stop). The thread never blocks: a wait that cannot finish ends at
//! its deadline, and the other calls and signals go on meanwhile (m3-plan 3 の 17).

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

/// `future`'s output, or `None` if `deadline` passes first.
pub(crate) async fn within<T>(deadline: Duration, future: impl Future<Output = T>) -> Option<T> {
    let timer = async {
        async_io::Timer::after(deadline).await;
        None
    };
    first(async { Some(future.await) }, timer).await
}

/// The output of whichever of `a` and `b` finishes first (`a` when both are ready); the
/// other is dropped unfinished.
pub(crate) async fn first<T>(a: impl Future<Output = T>, b: impl Future<Output = T>) -> T {
    let mut a = pin!(a);
    let mut b = pin!(b);
    poll_fn(|cx| {
        if let Poll::Ready(out) = a.as_mut().poll(cx) {
            return Poll::Ready(out);
        }
        b.as_mut().poll(cx)
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::future::pending;
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_future_that_finishes_in_time_gives_its_output() {
        let out = async_io::block_on(within(Duration::from_secs(5), async { 7 }));
        assert_eq!(out, Some(7));
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test measures how long the wait took; there is no Clock to inject"
    )]
    fn a_future_that_never_finishes_ends_at_the_deadline() {
        let start = Instant::now();
        let out = async_io::block_on(within(Duration::from_millis(30), pending::<()>()));
        let took = start.elapsed();
        assert_eq!(out, None);
        assert!(took >= Duration::from_millis(30), "{took:?}");
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    #[test]
    fn the_first_future_to_finish_wins() {
        assert_eq!(async_io::block_on(first(pending(), async { 2 })), 2);
        assert_eq!(async_io::block_on(first(async { 1 }, pending())), 1);
        assert_eq!(async_io::block_on(first(async { 1 }, async { 2 })), 1);
    }
}
