// SPDX-License-Identifier: GPL-3.0-or-later
//! The presses an activation token may name (m7-plan 4.4's launch origin, 12 の 8, CX1-5):
//! where each recent press of a seat was and how fast its input moved then, by its serial.
//!
//! A client asks for a token with the serial of the press that launches (a click on a
//! launcher's icon); the token's window then opens from that point. A client cannot forge the
//! point: the serial names a press only if it is one of the latest [`MAX_PRESSES`] presses,
//! made less than [`PRESS_LIFETIME`] before, of the seat the token names, that went to the
//! client asking for the token. Only presses are noted (a pointer button going down, a touch
//! point coming down): the serial of a release, a key or a focus names none. A press holds
//! no private content: a point, a velocity and who it went to.

use std::collections::VecDeque;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point};
use koke_time::MonoTime;

/// How many presses of a seat are kept: older ones go first (m7-stage4-freeze 1.7).
pub(crate) const MAX_PRESSES: usize = 32;

/// How long a press may be named after it was made: a token's lifetime
/// ([`super::TOKEN_LIFETIME`], m7-stage4-freeze 1.7).
pub(crate) const PRESS_LIFETIME: Duration = super::TOKEN_LIFETIME;

/// The input that pressed.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PressKind {
    /// A pointer button went down.
    Pointer,
    /// A touch point came down.
    #[expect(dead_code, reason = "kokeWM takes no touch input yet (J-6124)")]
    Touch,
}

/// Where a press was, and how fast its input moved then.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct PressPoint {
    /// Where it was on the desktop.
    pub(crate) at: Point<f64, GlobalLogical>,
    /// Logical px a second, across and down.
    pub(crate) velocity: [f64; 2],
}

#[derive(Clone, Debug)]
struct Press<W> {
    serial: u32,
    who: W,
    kind: PressKind,
    point: PressPoint,
    made: MonoTime,
}

/// The recent presses of the seats, each with whom it went to (`W`: a seat and a client).
#[derive(Debug)]
pub(crate) struct Presses<W> {
    presses: VecDeque<Press<W>>,
}

impl<W> Default for Presses<W> {
    fn default() -> Self {
        Self {
            presses: VecDeque::new(),
        }
    }
}

impl<W: PartialEq> Presses<W> {
    /// Notes the press of `serial` at `now`, which went to `who`; the presses past their
    /// lifetime go, and the oldest one of `who`'s seat once it has more than [`MAX_PRESSES`]
    /// (`same_seat` tells whether two `W`s are of one seat).
    pub(crate) fn note(
        &mut self,
        serial: u32,
        who: W,
        kind: PressKind,
        point: PressPoint,
        now: MonoTime,
        same_seat: impl Fn(&W, &W) -> bool,
    ) {
        self.forget_expired(now);
        let of_seat = self
            .presses
            .iter()
            .filter(|p| same_seat(&p.who, &who))
            .count();
        if of_seat >= MAX_PRESSES
            && let Some(oldest) = self.presses.iter().position(|p| same_seat(&p.who, &who))
        {
            self.presses.remove(oldest);
        }
        self.presses.push_back(Press {
            serial,
            who,
            kind,
            point,
            made: now,
        });
    }

    /// The press `serial` names for `who` at `now`: one noted for `who` (its seat and
    /// client), less than [`PRESS_LIFETIME`] before.
    pub(crate) fn named(
        &self,
        serial: u32,
        who: &W,
        now: MonoTime,
    ) -> Option<(PressKind, PressPoint)> {
        self.presses
            .iter()
            .rev()
            .find(|p| p.serial == serial && p.who == *who && alive(p.made, now))
            .map(|p| (p.kind, p.point))
    }

    /// Lets go of the presses past their lifetime at `now`.
    pub(crate) fn forget_expired(&mut self, now: MonoTime) {
        self.presses.retain(|p| alive(p.made, now));
    }
}

fn alive(made: MonoTime, now: MonoTime) -> bool {
    now.saturating_duration_since(made) < PRESS_LIFETIME
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_geom::Point;
    use koke_time::MonoTime;

    use super::{MAX_PRESSES, PRESS_LIFETIME, PressKind, PressPoint, Presses};

    /// A seat and a client.
    type Who = (u8, u8);

    fn same_seat(a: &Who, b: &Who) -> bool {
        a.0 == b.0
    }

    fn at(secs: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_secs(100 + secs))
    }

    fn point(x: f64) -> PressPoint {
        PressPoint {
            at: Point::new(x, 20.0),
            velocity: [x, -x],
        }
    }

    fn noted(presses: &[(u32, Who, f64)]) -> Presses<Who> {
        let mut noted = Presses::default();
        for &(serial, who, x) in presses {
            noted.note(serial, who, PressKind::Pointer, point(x), at(0), same_seat);
        }
        noted
    }

    /// The press a token names is the one of its serial, its seat and its client.
    #[test]
    fn a_serial_names_the_press_of_its_seat_and_client() {
        let presses = noted(&[(5, (0, 1), 10.0), (7, (0, 2), 30.0)]);
        assert_eq!(
            presses.named(5, &(0, 1), at(1)),
            Some((PressKind::Pointer, point(10.0)))
        );
        assert_eq!(
            presses.named(7, &(0, 2), at(1)),
            Some((PressKind::Pointer, point(30.0)))
        );
    }

    /// A client cannot forge a press origin: a serial no press has (a release's, a key's), a
    /// press of another seat, a press another client got, a press past its lifetime, and one
    /// pushed out by the count bound name none.
    #[test]
    fn a_client_cannot_forge_a_press_origin() {
        let presses = noted(&[(5, (0, 1), 10.0)]);
        assert_eq!(presses.named(6, &(0, 1), at(1)), None, "a wrong serial");
        assert_eq!(presses.named(5, &(1, 1), at(1)), None, "another seat");
        assert_eq!(presses.named(5, &(0, 2), at(1)), None, "another client");
        let expired = at(0).checked_add(PRESS_LIFETIME).expect("a time");
        assert_eq!(presses.named(5, &(0, 1), expired), None, "expired");

        let mut many = noted(&[(1, (0, 1), 1.0), (2, (1, 1), 2.0)]);
        for serial in 3..3 + MAX_PRESSES as u32 {
            many.note(
                serial,
                (0, 1),
                PressKind::Pointer,
                point(3.0),
                at(0),
                same_seat,
            );
        }
        assert_eq!(many.named(1, &(0, 1), at(1)), None, "over the count bound");
        assert!(
            many.named(2, &(1, 1), at(1)).is_some(),
            "the bound is a seat's: another seat's press stays"
        );
        assert!(many.named(3, &(0, 1), at(1)).is_some(), "the newest stay");
    }
}
