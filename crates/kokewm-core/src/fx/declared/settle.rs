// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether a declared effect comes to rest (m7-plan 4.8's condition of the copy's default
//! tier: "every driven value lands within the cap"): each case of the facts, started on a
//! still window as its first kind runs, draws a window at each look on the way and lands
//! within [`SETTLE_WITHIN`], no binding holding it.

use std::rc::Rc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_ir::Solver;
use koke_time::MonoTime;
use thiserror::Error;

use super::program::{Atom, ConfigTable, DeclaredEffect, Kind};
use super::run::{Evaluated, Run, StartError};
use super::start::{Facts, StartContext};

/// The longest a default tier's effect may take to land: config.toml's longest animation.
pub(crate) const SETTLE_WITHIN: Duration = Duration::from_secs(10);

/// Why a declared effect does not come to rest.
#[derive(Clone, Debug, PartialEq, Error)]
pub(crate) enum Unsettled {
    /// It declares no kind to run on.
    #[error("no kind to run on")]
    NoKind,
    /// A case does not start.
    #[error("the case of the facts {0:#x} does not start: {1}")]
    Start(u32, StartError),
    /// A case draws no window at a look on the way.
    #[error("the case of the facts {0:#x} draws no window {1} ms in")]
    Broken(u32, u64),
    /// A case is still moving at the cap.
    #[error("the case of the facts {0:#x} does not land within {SETTLE_WITHIN:?}")]
    Moving(u32),
}

/// Whether `effect` comes to rest with config.toml's values `config` (the module's rule).
pub(crate) fn settles(effect: &Rc<DeclaredEffect>, config: &ConfigTable) -> Result<(), Unsettled> {
    let kind = *effect.kinds.first().ok_or(Unsettled::NoKind)?;
    let showing = !matches!(kind, Kind::Close | Kind::Minimize);
    let rest = rect(400.0, 200.0, 800.0, 600.0);
    let output = rect(0.0, 0.0, 1920.0, 1080.0);
    let start = MonoTime::from_since_origin(Duration::from_secs(1000));
    let mut solver = Solver::default();
    let atoms = u32::try_from(effect.atoms.len()).unwrap_or(u32::MAX).min(8);
    for mask in 0..1u32 << atoms {
        let mut context = StartContext::new(kind, showing, rest, output);
        let holds = |atom: Atom| {
            effect
                .atoms
                .iter()
                .position(|a| *a == atom)
                .is_some_and(|i| mask & 1 << i != 0)
        };
        context.target_hint = holds(Atom::HasTarget).then(|| rect(900.0, 1040.0, 120.0, 40.0));
        context.facts = Facts {
            maximized: holds(Atom::Maximized),
            fullscreen: holds(Atom::Fullscreen),
            dialog: holds(Atom::Dialog),
        };
        context.switch = [output.width() + 20.0, 0.0];
        let run = Run::start(
            Rc::clone(effect),
            &context,
            config,
            |_, _| None,
            None,
            start,
            &mut solver,
        )
        .map_err(|error| Unsettled::Start(mask, error))?;
        for ms in [0, 16, 100, 250, 500, 1000, 2500, 5000] {
            let t = start
                .checked_add(Duration::from_millis(ms))
                .unwrap_or(start);
            if run.evaluate(rest, t, &mut solver) == Evaluated::Broken {
                return Err(Unsettled::Broken(mask, ms));
            }
        }
        let cap = start.checked_add(SETTLE_WITHIN).unwrap_or(start);
        if !run.is_done(cap) {
            return Err(Unsettled::Moving(mask));
        }
    }
    Ok(())
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rectangle")
}
