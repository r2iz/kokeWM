// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy contract's conformance (m2-plan W5): kokeWM's two policies, the built-in
//! FloatingPolicy and the C# default policy through its host process, play the shared vectors
//! of `proto/kokewm/policy/v1/conformance/` (the C# test suite plays them too), and keep the
//! contract at every step:
//!
//! - kokeWM accepts every command they send and every placement (`koke_policy::check`); so none
//!   names a window that is not in the world, such as one that went (ids are never reused);
//! - each request gets one answer, of its kind, under its `seq`, within its budget;
//! - every decision is made on the latest whole world kokeWM sent, and a new session on the
//!   whole world sent with its `Welcome`;
//! - a new window's placement, where a vector expects one, is the same from both: the only
//!   answers the two must share (the C# policy's workspaces place no window differently: a
//!   window the policy hid holds no step of either cascade).
//!
//! Every vector is played in the contract's second stage (`stage2-*.json`, m4-plan V8, and since
//! m6-plan K5 the ones written for the first, k = 2):
//! kokeWM sends the world's changes, checks each batch as the second stage does, and asks
//! whether an output may show a group; the default host binds every key they press (its
//! workspace keys and grid), which FloatingPolicy skips.
//!
//! The vector format is in [`vectors`].

mod floating;
mod host;
mod runner;
mod vectors;

use std::ffi::OsString;

/// Where scripts/check-cs.sh puts the C# default policy's executable (a .NET dll).
const CSHARP_HOST: &str = "KOKE_TEST_POLICY_HOST";

#[test]
fn floating_policy_keeps_the_contract() {
    for vector in vectors::all() {
        runner::run(&vector, &mut floating::Floating::default());
    }
    let stages: Vec<u32> = vectors::all().iter().map(|v| v.stage).collect();
    assert!(
        stages.iter().all(|&stage| stage == 2),
        "vectors of the second stage (k = 2): {stages:?}"
    );
    assert_eq!(
        stages.len(),
        17,
        "the 14 of the first stage played in the second, and 3"
    );
}

/// The C# default policy (policy/Koke.Policy.Default), each session a new host process; prints
/// how long its answers took.
#[test]
#[ignore = "needs the C# host: scripts/check-cs.sh builds it and runs this test"]
fn the_csharp_default_policy_keeps_the_contract_through_its_host() {
    let dll = std::env::var_os(CSHARP_HOST).expect("KOKE_TEST_POLICY_HOST names the host's dll");
    let mut host = host::Host::new(vec![OsString::from("dotnet"), dll]);
    for vector in vectors::all() {
        let skipped = runner::run(&vector, &mut host);
        assert!(
            skipped.is_empty(),
            "the default host binds every key the vectors press: {skipped:#?}"
        );
    }
    println!("the C# default host: {}", host.timings());
}
