// SPDX-License-Identifier: GPL-3.0-or-later
//! The window shots' tickets: issued, looked at, fetched, expired (judgment-log 149.7, plan
//! D12: the ticket kokeWM answers `kokectl screenshot window` at once, by which it asks the
//! shot's state until the shot is written or failed).
//!
//! - A ticket is `shot-` and 16 lowercase hex digits of a 64-bit random value ([`Ticket`]):
//!   a caller that sees only the socket cannot guess another caller's ticket (and so fetch,
//!   and take away, its result), and a ticket is never a window's identifier (`{:08x}.{}`).
//!   It names the shot's file in the spool too.
//! - A ticket lives until its final state (written or failed) is fetched once, or 30 s after
//!   it was issued ([`TICKET_LIFE`]); at most 8 live at once ([`MAX_TICKETS`]: pending, or done
//!   and not fetched), past which a shot is refused.
//! - Pure: the time and the random value are the caller's (`rustix::rand::getrandom`), and a
//!   value whose name is taken (a live ticket's, or one the caller names: a file in the spool)
//!   is refused, for the caller to draw again.
//!
//! The window shots (`super::window`) issue the tickets of `screenshot_window` and answer
//! `screenshot_status` by them.

use std::fmt;
use std::time::Duration;

use koke_time::MonoTime;

/// The most tickets that live at once (pending, or done and not fetched; inferred).
pub(crate) const MAX_TICKETS: usize = 8;
/// How long a ticket lives after it was issued, fetched or not.
pub(crate) const TICKET_LIFE: Duration = Duration::from_secs(30);
/// What every ticket starts with.
const PREFIX: &str = "shot-";
/// How many lowercase hex digits follow [`PREFIX`].
const DIGITS: usize = 16;

/// A window shot's ticket: `shot-` and 16 lowercase hex digits. Made only by
/// [`Tickets::issue`] or read by [`Ticket::parse`], so that its text is always of this form
/// (the spool names a file by it).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Ticket(String);

impl Ticket {
    /// `name` as a ticket, if it is of a ticket's form; `None` otherwise (a window's
    /// identifier, another name).
    pub(crate) fn parse(name: &str) -> Option<Self> {
        let digits = name.strip_prefix(PREFIX)?;
        let form = digits.len() == DIGITS
            && digits
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        form.then(|| Self(name.to_owned()))
    }

    /// The ticket of the random value `random`.
    fn of(random: u64) -> Self {
        Self(format!("{PREFIX}{random:016x}"))
    }

    /// Its text.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Ticket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why no ticket was issued.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum IssueError {
    /// [`MAX_TICKETS`] tickets live.
    #[error("{MAX_TICKETS} window shots are waiting to be fetched")]
    Full,
    /// The random value's ticket is a live ticket's or one the caller named: the caller draws
    /// again.
    #[error("the ticket is taken")]
    Taken,
}

/// A live ticket's state, as [`Tickets::fetch`] tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fetched<T> {
    /// The shot is under way: the ticket stays.
    Pending,
    /// The shot's final state (`T`: written, or failed and why): the ticket is gone.
    Done(T),
}

/// The live tickets, each with when it was issued and its shot's final state once it has
/// one (`T`).
#[derive(Debug)]
pub(crate) struct Tickets<T> {
    live: Vec<Live<T>>,
}

#[derive(Debug)]
struct Live<T> {
    ticket: Ticket,
    issued: MonoTime,
    outcome: Option<T>,
}

impl<T> Default for Tickets<T> {
    fn default() -> Self {
        Self { live: Vec::new() }
    }
}

impl<T> Tickets<T> {
    /// Issues the ticket of the random value `random` at `now`, pending; refused while
    /// [`MAX_TICKETS`] live, or if its ticket is a live ticket's or one `taken` names
    /// ([`IssueError::Taken`]: the caller draws again).
    pub(crate) fn issue(
        &mut self,
        now: MonoTime,
        random: u64,
        taken: impl FnOnce(&Ticket) -> bool,
    ) -> Result<Ticket, IssueError> {
        if self.live.len() >= MAX_TICKETS {
            return Err(IssueError::Full);
        }
        let ticket = Ticket::of(random);
        if self.live.iter().any(|l| l.ticket == ticket) || taken(&ticket) {
            return Err(IssueError::Taken);
        }
        self.live.push(Live {
            ticket: ticket.clone(),
            issued: now,
            outcome: None,
        });
        Ok(ticket)
    }

    /// Sets the final state of `ticket`'s shot (written, or failed and why); false if it has
    /// one already or the ticket is not live (fetched, expired, never issued).
    pub(crate) fn settle(&mut self, ticket: &Ticket, outcome: T) -> bool {
        match self.live.iter_mut().find(|l| l.ticket == *ticket) {
            Some(live) if live.outcome.is_none() => {
                live.outcome = Some(outcome);
                true
            }
            _ => false,
        }
    }

    /// The state of `ticket`'s shot: pending (the ticket stays), or its final state, which is
    /// fetched (the ticket is gone); `None` for a ticket that is not live.
    pub(crate) fn fetch(&mut self, ticket: &Ticket) -> Option<Fetched<T>> {
        let at = self.live.iter().position(|l| l.ticket == *ticket)?;
        if self.live[at].outcome.is_none() {
            return Some(Fetched::Pending);
        }
        self.live.remove(at).outcome.map(Fetched::Done)
    }

    /// Lets go of the tickets issued [`TICKET_LIFE`] or longer before `now`, fetched or not:
    /// the tickets gone, for the caller to drop their shots.
    pub(crate) fn expire(&mut self, now: MonoTime) -> Vec<Ticket> {
        let (gone, live): (Vec<Live<T>>, Vec<Live<T>>) = std::mem::take(&mut self.live)
            .into_iter()
            .partition(|l| now.saturating_duration_since(l.issued) >= TICKET_LIFE);
        self.live = live;
        gone.into_iter().map(|l| l.ticket).collect()
    }

    /// When the oldest live ticket expires.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        (self.live.iter())
            .filter_map(|l| l.issued.checked_add(TICKET_LIFE))
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: f64) -> MonoTime {
        MonoTime::ORIGIN
            .checked_add(Duration::from_secs_f64(secs))
            .expect("a time")
    }

    fn free(_: &Ticket) -> bool {
        false
    }

    /// Plan D12 [R25]: a random value whose ticket is a live ticket's is refused (the caller
    /// draws again), as is one whose ticket the caller says is taken (a file in the spool);
    /// once a ticket is gone, its value may be drawn again.
    #[test]
    fn a_ticket_is_never_issued_twice() {
        let mut tickets = Tickets::<&str>::default();
        let first = tickets.issue(at(1.0), 0xdead_beef, free).expect("issued");
        assert_eq!(first.as_str(), "shot-00000000deadbeef");
        assert_eq!(
            tickets.issue(at(2.0), 0xdead_beef, free),
            Err(IssueError::Taken)
        );
        let named = Ticket::parse("shot-0000000000000007").expect("a ticket");
        assert_eq!(
            tickets.issue(at(2.0), 7, |t| *t == named),
            Err(IssueError::Taken),
            "a name the caller says is taken"
        );
        let second = tickets.issue(at(2.0), 8, free).expect("another value");
        assert_ne!(first, second);
        assert!(tickets.settle(&first, "written"));
        assert_eq!(tickets.fetch(&first), Some(Fetched::Done("written")));
        assert_eq!(
            tickets
                .issue(at(3.0), 0xdead_beef, free)
                .map(|t| t == first),
            Ok(true),
            "free again once gone"
        );
    }

    /// Plan D12: a ticket stays while its shot is pending, however often it is looked at; its
    /// final state is told once, then the ticket is gone; a shot's state is set once.
    #[test]
    fn a_ticket_lives_until_its_outcome_is_fetched() {
        let mut tickets = Tickets::<Result<&str, &str>>::default();
        let ticket = tickets.issue(at(1.0), 1, free).expect("issued");
        assert_eq!(tickets.fetch(&ticket), Some(Fetched::Pending));
        assert_eq!(tickets.fetch(&ticket), Some(Fetched::Pending), "it stays");
        assert!(tickets.settle(&ticket, Ok("written")));
        assert!(
            !tickets.settle(&ticket, Err("failed")),
            "its state is set once"
        );
        assert_eq!(tickets.fetch(&ticket), Some(Fetched::Done(Ok("written"))));
        assert_eq!(tickets.fetch(&ticket), None, "gone once told");
        assert!(!tickets.settle(&ticket, Err("failed")), "not live");

        let failed = tickets.issue(at(2.0), 2, free).expect("issued");
        assert!(tickets.settle(&failed, Err("the window went")));
        assert_eq!(
            tickets.fetch(&failed),
            Some(Fetched::Done(Err("the window went")))
        );
        assert_eq!(tickets.fetch(&failed), None);
        let never = Ticket::parse("shot-0123456789abcdef").expect("a ticket");
        assert_eq!(tickets.fetch(&never), None, "never issued");
    }

    /// Plan D12: a ticket goes 30 s after it was issued, not a nanosecond before, pending or
    /// done and not fetched; the next deadline is the oldest live ticket's.
    #[test]
    fn a_ticket_goes_30_s_after_it_was_issued() {
        let mut tickets = Tickets::<&str>::default();
        let pending = tickets.issue(at(1.0), 1, free).expect("issued");
        let done = tickets.issue(at(11.0), 2, free).expect("issued");
        assert!(tickets.settle(&done, "written"));
        assert_eq!(tickets.deadline(), Some(at(31.0)));

        let just_before = at(31.0)
            .since_origin()
            .checked_sub(Duration::from_nanos(1))
            .map(MonoTime::from_since_origin)
            .expect("a time");
        assert_eq!(tickets.expire(just_before), []);
        assert_eq!(tickets.fetch(&pending), Some(Fetched::Pending));
        assert_eq!(tickets.expire(at(31.0)), std::slice::from_ref(&pending));
        assert_eq!(tickets.fetch(&pending), None, "gone though pending");
        assert_eq!(tickets.deadline(), Some(at(41.0)));
        assert_eq!(tickets.expire(at(41.0)), std::slice::from_ref(&done));
        assert_eq!(tickets.fetch(&done), None, "gone though never fetched");
        assert_eq!(tickets.deadline(), None);
    }

    /// Plan D12: at most eight tickets live; past them a shot is refused until one goes (its
    /// state fetched, or expired); looking at a pending one does not free it.
    #[test]
    fn past_eight_live_tickets_a_shot_is_refused() {
        let mut tickets = Tickets::<&str>::default();
        let live: Vec<Ticket> = (0..8)
            .map(|n| tickets.issue(at(1.0), n, free).expect("within"))
            .collect();
        assert_eq!(tickets.issue(at(2.0), 100, free), Err(IssueError::Full));
        assert_eq!(tickets.fetch(&live[0]), Some(Fetched::Pending));
        assert_eq!(
            tickets.issue(at(2.0), 100, free),
            Err(IssueError::Full),
            "a pending ticket looked at stays"
        );
        assert!(tickets.settle(&live[1], "written"));
        assert_eq!(
            tickets.issue(at(2.0), 100, free),
            Err(IssueError::Full),
            "done and not fetched"
        );
        assert_eq!(tickets.fetch(&live[1]), Some(Fetched::Done("written")));
        assert!(tickets.issue(at(2.0), 100, free).is_ok(), "one fetched");
        assert_eq!(tickets.issue(at(2.0), 101, free), Err(IssueError::Full));
        assert_eq!(tickets.expire(at(31.0)).len(), 7);
        assert!(tickets.issue(at(31.0), 101, free).is_ok(), "expired");
    }

    /// Plan D12 [R25]: a ticket is `shot-` and the 16 lowercase hex digits of its random
    /// value; nothing else reads as one: a window's identifier, other lengths, upper case,
    /// other digits, a file's name.
    #[test]
    fn a_ticket_is_shot_and_sixteen_hex_digits() {
        let mut tickets = Tickets::<()>::default();
        for (random, text) in [
            (0, "shot-0000000000000000"),
            (0x0123_4567_89ab_cdef, "shot-0123456789abcdef"),
            (u64::MAX, "shot-ffffffffffffffff"),
        ] {
            let ticket = tickets.issue(at(1.0), random, free).expect("issued");
            assert_eq!(ticket.as_str(), text);
            assert_eq!(ticket.to_string(), text);
            assert_eq!(Ticket::parse(text), Some(ticket));
        }
        for name in [
            "0000002a.7",
            "shot-",
            "shot-0123456789abcde",
            "shot-0123456789abcdef0",
            "shot-0123456789ABCDEF",
            "shot-0123456789abcdeg",
            "shot-0123456789abcdef.png",
            "Shot-0123456789abcdef",
            "shot_0123456789abcdef",
            " shot-0123456789abcdef",
            "shot-0123456789abcdé",
            "",
        ] {
            assert_eq!(Ticket::parse(name), None, "{name:?}");
        }
    }
}
