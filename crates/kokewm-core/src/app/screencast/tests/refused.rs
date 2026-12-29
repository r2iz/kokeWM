// SPDX-License-Identifier: GPL-3.0-or-later
//! A cast whose stream can neither take its frames back nor negotiate again ends: kept, it
//! could still hand over what is not to be seen any more.

use super::*;
use crate::testkit::locker::Locker;

/// The cast 7 of `source`, whose consumer took `FORMAT`, fails in what `asks` for: it ends, and
/// the face hears of it.
#[track_caller]
fn ends(source: CastSource, asks: impl FnOnce(&mut Fixture)) {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().allow_virtual_monitors(true);
    let (handle, notices) = MutterHandle::recording();
    fixture.state_mut().link_portal(handle);
    let (_streams, stream, _reply) = start_of(&mut fixture, source, CursorMode::Embedded);
    stream.ready(42);
    stream.negotiate(FORMAT, 4);
    fixture.state_mut().dispatch_casts();
    fixture.follow_virtual_outputs();
    stream.end_instead();
    assert_eq!(notices.casts_closed(), []);
    asks(&mut fixture);
    assert_eq!(notices.casts_closed(), [CastId::from_raw(7)]);
    assert!(stream.dropped());
}

#[test]
fn a_cast_that_can_keep_nothing_back_ends_at_the_lock() {
    ends(monitor("fixture-1"), |fixture| {
        Locker::connect(fixture).lock(fixture);
    });
}

#[test]
fn a_cast_that_can_keep_nothing_back_ends_as_its_virtual_output_comes() {
    ends(CastSource::Virtual, |fixture| {
        fixture.state_mut().refresh_published();
    });
}

#[test]
fn a_cast_that_cannot_negotiate_again_ends_with_the_device() {
    ends(monitor("fixture-1"), |fixture| {
        fixture.state_mut().capture_device_lost();
    });
}
