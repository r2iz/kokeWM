// SPDX-License-Identifier: GPL-3.0-or-later
//! Presenting on the host window: the buffer chain, commits to the host and damage tracking.

pub(crate) mod chain;
pub(crate) mod presenter;

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;

pub(crate) use presenter::NestedPresenter;
