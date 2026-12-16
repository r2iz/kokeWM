// SPDX-License-Identifier: GPL-3.0-or-later
//! The host buffer chain over memfd buffers and a fake host.

use koke_geom::Size;
use koke_resource::census::Census;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Buffer as _, Format, Fourcc, Modifier};

use super::{HOST_BUFFERS, HostBufferChain, IN_FLIGHT};
use crate::testkit::fake_host::{FakeHostSurface, HostRequest};
use crate::testkit::memfd::MemfdAllocator;

fn host() -> FakeHostSurface {
    FakeHostSurface::new(FormatSet::from_iter([Format {
        code: Fourcc::Xrgb8888,
        modifier: Modifier::Linear,
    }]))
}

fn chain(census: &Census) -> HostBufferChain<MemfdAllocator> {
    HostBufferChain::new(
        MemfdAllocator::new(),
        Size::new(16, 8).expect("a valid size"),
        Fourcc::Xrgb8888,
        vec![Modifier::Linear],
        census.clone(),
    )
}

fn registrations(host: &FakeHostSurface) -> usize {
    host.requests()
        .iter()
        .filter(|r| matches!(r, HostRequest::Register { .. }))
        .count()
}

#[test]
fn dropped_lease_without_submit_returns_slot() {
    let census = Census::default();
    let mut host = host();
    let mut chain = chain(&census);

    let lease = chain
        .acquire(&mut host)
        .expect("no error")
        .expect("a free slot");
    let id = lease.id();
    assert_eq!(lease.dmabuf().size(), (16, 8).into());
    drop(lease);
    let again = chain
        .acquire(&mut host)
        .expect("no error")
        .expect("a free slot");

    assert_eq!(again.id(), id, "the dropped lease's slot is free again");
    assert_eq!(registrations(&host), 1, "a slot is registered once");
    assert_eq!(census.snapshot().count(IN_FLIGHT), 0);
}

#[test]
fn ages_follow_submissions_and_reset_to_unknown() {
    let census = Census::default();
    let mut host = host();
    let mut chain = chain(&census);
    let submit = |chain: &mut HostBufferChain<MemfdAllocator>, host: &mut FakeHostSurface| {
        let lease = chain.acquire(host).expect("no error").expect("a free slot");
        let (id, age) = (lease.id(), lease.age());
        chain.submitted(lease);
        chain.released(id, host);
        age
    };

    assert_eq!(submit(&mut chain, &mut host), 0, "a new buffer");
    assert_eq!(submit(&mut chain, &mut host), 1, "the previous frame");
    chain.reset_buffer_ages();
    assert_eq!(
        submit(&mut chain, &mut host),
        0,
        "contents from before the reset"
    );
    assert_eq!(
        submit(&mut chain, &mut host),
        1,
        "submitted after the reset"
    );
}

#[test]
fn held_slot_counts_until_released_and_unknown_release_is_ignored() {
    let census = Census::default();
    let mut host = host();
    let mut chain = chain(&census);

    let lease = chain
        .acquire(&mut host)
        .expect("no error")
        .expect("a free slot");
    let id = lease.id();
    chain.submitted(lease);
    let other = chain
        .acquire(&mut host)
        .expect("no error")
        .expect("a free slot");
    assert_ne!(other.id(), id, "a held slot is never leased");
    drop(other);
    chain.released(crate::backend::nested::HostBufferId(999), &mut host);

    let snapshot = census.snapshot();
    assert_eq!(snapshot.count(IN_FLIGHT), 1);
    assert_eq!(snapshot.count(HOST_BUFFERS), 2);
    chain.released(id, &mut host);
    assert_eq!(census.snapshot().count(IN_FLIGHT), 0);
}

#[test]
fn allocation_failure_is_an_error_and_frees_the_slot() {
    let census = Census::default();
    let mut host = host();
    let mut chain = chain(&census);
    chain.resize(Size::new(0, 8).expect("a valid size"));

    let err = chain.acquire(&mut host).expect_err("an empty buffer");
    assert!(matches!(err, super::ChainError::Allocate(_)), "{err}");

    chain.resize(Size::new(16, 8).expect("a valid size"));
    assert!(chain.acquire(&mut host).expect("no error").is_some());
}

#[test]
fn destroy_buffers_unregisters_held_and_free_buffers_once() {
    let census = Census::default();
    let mut host = host();
    let mut chain = chain(&census);
    let held = chain
        .acquire(&mut host)
        .expect("no error")
        .expect("a free slot");
    let held_id = held.id();
    chain.submitted(held);
    let free = chain
        .acquire(&mut host)
        .expect("no error")
        .expect("a free slot");
    let free_id = free.id();
    drop(free);

    chain.destroy_buffers(&mut host);

    let mut unregistered: Vec<_> = host
        .requests()
        .iter()
        .filter_map(|r| match r {
            HostRequest::Unregister(id) => Some(*id),
            _ => None,
        })
        .collect();
    unregistered.sort_by_key(|id| id.0);
    assert_eq!(unregistered, [held_id, free_id]);
    assert!(host.live_buffers().is_empty());
    let snapshot = census.snapshot();
    assert_eq!(snapshot.count(HOST_BUFFERS), 0);
    assert_eq!(snapshot.count(IN_FLIGHT), 0);
    chain.released(held_id, &mut host);
    assert!(
        !host
            .requests()
            .iter()
            .any(|r| matches!(r, HostRequest::UnregisterUnknown(_))),
        "a late release destroys nothing twice: {:?}",
        host.requests()
    );
}
