// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: a window's screenshot conversation (judgment-log 149, D21): the ticket, the states
//! asked for until the picture is written, and the answers it does not understand.

use koke_ipc::reply::{ScreenshotStatus, ScreenshotTicket};
use koke_ipc::{ErrorCode, Request, Response};

use super::{ShotConversation, ShotEnd};
use crate::client::Conversation;

const TICKET: &str = "shot-0123456789abcdef";

fn status() -> Request {
    Request::ScreenshotStatus {
        ticket: TICKET.into(),
    }
}

#[test]
fn a_shot_asks_for_its_tickets_state_until_it_is_written() {
    let mut shot = ShotConversation::default();
    let ticket = Response::ok(&ScreenshotTicket {
        ticket: TICKET.into(),
    });
    assert_eq!(shot.answer(ticket), Ok(status()));
    assert_eq!(
        shot.answer(Response::ok(&ScreenshotStatus::Pending)),
        Ok(status())
    );
    let written = ScreenshotStatus::Written {
        path: "/run/user/1000/kokewm-wayland-1-shots/shot-0123456789abcdef.png".into(),
        width: 86,
        height: 95,
        scale: 1.5,
        dressed: true,
        undressed: None,
        ready: true,
    };
    let Err(ShotEnd::Written { ticket, picture }) = shot.answer(Response::ok(&written)) else {
        panic!("the shot did not end written");
    };
    assert_eq!(ticket, TICKET);
    assert!(picture.notes().is_empty(), "{:?}", picture.notes());
}

#[test]
fn a_refusal_or_a_failure_ends_the_shot() {
    let refused = Response::error(ErrorCode::Refused, "the session is locked");
    assert_eq!(
        ShotConversation::default().answer(refused),
        Err(ShotEnd::Refused {
            code: ErrorCode::Refused,
            message: "the session is locked".into(),
        })
    );
    let mut shot = ShotConversation::default();
    let ticket = Response::ok(&ScreenshotTicket {
        ticket: TICKET.into(),
    });
    assert_eq!(shot.answer(ticket), Ok(status()));
    let failed = Response::error(ErrorCode::Failed, "the window went away");
    assert_eq!(
        shot.answer(failed),
        Err(ShotEnd::Refused {
            code: ErrorCode::Failed,
            message: "the window went away".into(),
        })
    );
}

/// A ticket names the spool file kokectl takes, so only `shot-` and 16 lowercase hexadecimal
/// digits are one.
#[test]
fn a_ticket_that_is_not_one_is_not_understood() {
    for ticket in [
        "../../a/file",
        "shot-0123456789ABCDEF",
        "shot-0123456789abcde",
        "shot-0123456789abcdef0",
        "0000002a.7",
    ] {
        let answer = Response::ok(&ScreenshotTicket {
            ticket: ticket.into(),
        });
        assert!(
            matches!(
                ShotConversation::default().answer(answer),
                Err(ShotEnd::Malformed(_))
            ),
            "{ticket:?}"
        );
    }
    let mut shot = ShotConversation::default();
    let ticket = Response::ok(&ScreenshotTicket {
        ticket: TICKET.into(),
    });
    assert_eq!(shot.answer(ticket), Ok(status()));
    assert!(matches!(
        shot.answer(Response::ok(&serde_json::json!({"state": "lost"}))),
        Err(ShotEnd::Malformed(_))
    ));
}
