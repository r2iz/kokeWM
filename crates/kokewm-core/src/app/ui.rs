// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's decorations as the compositor holds them (m6-plan 4.12, 3.27, 3.30, 3.54; ADR-031
//! decision 4): per window, the revision the draw path and the hit path read, and what makes
//! it.
//!
//! | Module | One sentence |
//! |---|---|
//! | [`revision`] | one window's decoration as published: tree, insets, boxes, scene and hits, never changed after |
//! | [`motion_decl`] | what a tree declares of its nodes' motion: their animations, tracks, bindings and parents |
//! | [`convert`] | the policy's UI declarations as `koke-ui`'s types |
//! | [`places`] | the declared slots in order, the windows' diffs, and the slot a window takes |
//! | [`atoms`] | a window's state atoms now and as its configure asks, its title and app id, its matchers' values |
//! | [`pointer`] | the pointer on a decoration: hover, press, and what a press and a release do |
//! | [`entity`] | one window's current revision and the one a configure waits on |
//! | [`layouts`] | where a layout runs, the loop's budget, and how a result finds its request; the job a lane's decoration is built by, and the layout worker as the app runs it |
//! | [`paint`] | the one color and alpha path, and the hand-off that paints a revision into elements |
//! | [`playback`] | the windows' decorations as they move: springs, FLIP boxes, fades, tracks and bindings, over `koke_ui::animate` |
//! | [`rebuild`] | the notices that ask the host for windows' rebuilds |
//! | [`tally`] | what the decorations' changes cost (a declaration's configures, a configure's, the state sets switched), as S11's report reads it |
//! | [`budget`] | the whole budget of nodes and hit regions of the live revisions |
//! | [`text_cache`] | the text rasters on their way to the GPU: shapes, CPU rasters and GPU bands |
//! | [`ui_clock`] | a loop's UI clock: the main thread's CPU time its layouts, installs and publication share |
//! | [`windows`] | every window's decoration, composed of the above: what the app tells and reads |
//! | [`drive`] | the decorations as `State` drives them: its windows' events, the loop's run, the configures, notices, hits and clicks that go back |
//! | [`last_good`] | the last good declarations kept on disk, and the stage kokeWM draws from when no host declares |
//! | [`emergency`] | the minimal frame for when no stage is kept, and each window's laid out |

pub(crate) mod revision;

pub(crate) mod atoms;
pub(crate) mod budget;
pub(crate) mod convert;
pub(crate) mod drive;
pub(crate) mod emergency;
pub(crate) mod entity;
pub(crate) mod last_good;
pub(crate) mod layouts;
#[cfg(all(test, feature = "testkit"))]
mod ledger_tests;
pub(crate) mod motion_decl;
pub(crate) mod paint;
pub(crate) mod places;
pub(crate) mod playback;
pub(crate) mod pointer;
pub(crate) mod rebuild;
pub(crate) mod tally;
#[cfg(test)]
pub(crate) mod test_support;
pub(crate) mod text_cache;
pub(crate) mod ui_clock;
pub(crate) mod window_tree;
pub(crate) mod windows;
