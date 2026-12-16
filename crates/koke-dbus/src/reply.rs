// SPDX-License-Identifier: GPL-3.0-or-later
//! One answer to one question the D-Bus thread asked the compositor (m3-plan 3 の 17): the
//! compositor gets an [`Answer`] and sends the value from its own thread whenever it gets
//! to it, without waiting; the D-Bus thread awaits the [`Reply`] with a deadline, so that a
//! compositor that does not answer fails that one call instead of holding the others.

use std::time::Duration;

use crate::deadline;

/// The pending answer to a question (a one-shot, bounded(1) channel), or one known at once.
#[derive(Debug)]
pub struct Reply<T>(Pending<T>);

#[derive(Debug)]
enum Pending<T> {
    Ready(T),
    Waiting(async_channel::Receiver<T>),
}

/// Where the compositor sends the answer to a question. Sending never blocks.
#[derive(Debug)]
pub struct Answer<T>(async_channel::Sender<T>);

/// Why a [`Reply`] has no value.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReplyError {
    /// No answer came within the deadline.
    #[error("no answer within {0:?}")]
    TimedOut(Duration),
    /// The [`Answer`] was dropped unanswered (the compositor is going away).
    #[error("the question was dropped unanswered")]
    Dropped,
}

impl<T> Reply<T> {
    /// A question's two ends: the [`Answer`] goes to the compositor, the `Reply` stays.
    pub fn channel() -> (Answer<T>, Self) {
        let (tx, rx) = async_channel::bounded(1);
        (Answer(tx), Self(Pending::Waiting(rx)))
    }

    /// A reply that holds `value` already.
    pub fn ready(value: T) -> Self {
        Self(Pending::Ready(value))
    }

    /// The answer, awaited for at most `deadline`.
    pub(crate) async fn wait(self, deadline: Duration) -> Result<T, ReplyError> {
        match self.0 {
            Pending::Ready(value) => Ok(value),
            Pending::Waiting(rx) => deadline::within(deadline, rx.recv())
                .await
                .ok_or(ReplyError::TimedOut(deadline))?
                .map_err(|_| ReplyError::Dropped),
        }
    }

    /// The answer, awaited for as long as it takes (a pick the user takes their time over:
    /// its caller's going ends the wait instead).
    pub(crate) async fn wait_unbounded(self) -> Result<T, ReplyError> {
        match self.0 {
            Pending::Ready(value) => Ok(value),
            Pending::Waiting(rx) => rx.recv().await.map_err(|_| ReplyError::Dropped),
        }
    }

    /// The answer, awaited for at most `deadline` on the calling thread (tests only: the
    /// D-Bus thread awaits, and the compositor never waits for itself).
    #[cfg(any(test, feature = "testing"))]
    pub fn wait_blocking(self, deadline: Duration) -> Result<T, ReplyError> {
        async_io::block_on(self.wait(deadline))
    }
}

impl<T> Answer<T> {
    /// Sends the answer; false if the asker gave up waiting (its deadline passed).
    pub fn send(self, value: T) -> bool {
        self.0.try_send(value).is_ok()
    }

    /// Whether the asker gave up waiting (its deadline passed): the answer would be lost.
    pub fn is_abandoned(&self) -> bool {
        self.0.is_closed()
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Instant;

    use super::*;

    const LONG: Duration = Duration::from_secs(5);

    #[test]
    fn an_answer_sent_from_another_thread_is_the_reply() {
        let (answer, reply) = Reply::channel();
        let sender = thread::spawn(move || answer.send(42));
        assert_eq!(reply.wait_blocking(LONG), Ok(42));
        assert!(sender.join().unwrap());
    }

    #[test]
    fn a_ready_reply_needs_no_answer() {
        assert_eq!(Reply::ready("now").wait_blocking(Duration::ZERO), Ok("now"));
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test measures how long the wait took; there is no Clock to inject"
    )]
    fn a_question_nobody_answers_times_out_at_its_deadline() {
        let (_answer, reply) = Reply::<u32>::channel();
        let start = Instant::now();
        let deadline = Duration::from_millis(40);
        assert_eq!(
            reply.wait_blocking(deadline),
            Err(ReplyError::TimedOut(deadline))
        );
        let took = start.elapsed();
        assert!(took >= deadline && took < LONG, "{took:?}");
    }

    /// A compositor that drops the question (it is going away) fails the call at once,
    /// without waiting for the deadline.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test measures how long the wait took; there is no Clock to inject"
    )]
    fn a_dropped_question_fails_at_once() {
        let (answer, reply) = Reply::<u32>::channel();
        drop(answer);
        let start = Instant::now();
        assert_eq!(reply.wait_blocking(LONG), Err(ReplyError::Dropped));
        assert!(start.elapsed() < LONG);
    }

    /// The compositor's send never blocks, and tells it when nobody waits any more.
    #[test]
    fn an_answer_after_the_deadline_is_refused_without_blocking() {
        let (answer, reply) = Reply::<u32>::channel();
        assert!(!answer.is_abandoned());
        assert_eq!(
            reply.wait_blocking(Duration::from_millis(1)),
            Err(ReplyError::TimedOut(Duration::from_millis(1)))
        );
        assert!(
            answer.is_abandoned(),
            "the compositor may stop working on it"
        );
        assert!(!answer.send(1));
    }
}
