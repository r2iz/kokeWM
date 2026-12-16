//! Spike X2: the Rust side of the policy wire (prost + varint length-delimited frames).

pub mod frame;
pub mod stats;

/// prost code generated from `proto/kokewm/policy/v1/policy.proto`.
#[allow(missing_docs, clippy::all)]
pub mod pb {
    include!(concat!(env!("OUT_DIR"), "/kokewm.policy.v1.rs"));
}
