// SPDX-License-Identifier: GPL-3.0-or-later
//! The E0/E1 join held to kokeWM's own look (m7-plan 4.3; round 1's throwaway check made a
//! test): the SDK's sample effects as its `IrBuilder` records them (koke-ir's
//! `testdata/effects-sdk-grid.txt`, the programs of the wire fixture `effects-sdk`), solved by
//! koke-ir on the grid's inputs, draw what [`Look::visual`] draws of the same values, bit for
//! bit. None of them calls hypot. The grid's other effects (CX2-1's untaken ones) are no look
//! of kokeWM's.

use koke_geom::{GlobalLogical, Rect};

use super::Look;

use crate::fx::declared::effects_grid::{Scenario, cases, same};

fn rect(scenario: &Scenario, edges: [&str; 4]) -> Option<Rect<f64, GlobalLogical>> {
    let [l, t, r, b] = edges.map(|e| scenario.symbols.get(e).copied());
    Rect::from_edges(l?, t?, r?, b?).ok()
}

#[test]
fn the_sdks_sample_effects_draw_what_the_fx_look_draws() {
    let mut compared = 0usize;
    let looks = ["zoom", "fade", "zap", "squeezimize"];
    for case in cases()
        .into_iter()
        .filter(|c| looks.contains(&c.effect.as_str()))
    {
        let solved = case.check();
        let channel = |driven: &[f64], name: &str| {
            case.values
                .iter()
                .position(|(c, _, _)| c == name)
                .map(|i| driven[i])
        };
        for scenario in &case.scenarios {
            let rest = rect(scenario, ["RestLeft", "RestTop", "RestRight", "RestBottom"])
                .unwrap_or_else(|| panic!("{}: no rest rectangle", case.name()));
            let into = rect(
                scenario,
                ["TargetLeft", "TargetTop", "TargetRight", "TargetBottom"],
            )
            .unwrap_or(rest);
            let started = solved.start(&case, scenario);
            for (driven, _) in &scenario.points {
                let look = Look {
                    scale: channel(driven, "Scale").unwrap_or(1.0),
                    alpha: channel(driven, "Alpha").unwrap_or(1.0),
                    squeeze: channel(driven, "Squeeze").unwrap_or(0.0),
                    zap: channel(driven, "Zap").unwrap_or(0.0),
                };
                let visual = look.visual(rest, Some(into));
                let got = solved.frame(&case, &started, driven);
                for (field, value) in case.outputs.iter().zip(&got) {
                    let want = match field.as_str() {
                        "DrawnLeft" => visual.drawn.left(),
                        "DrawnTop" => visual.drawn.top(),
                        "DrawnRight" => visual.drawn.right(),
                        "DrawnBottom" => visual.drawn.bottom(),
                        "Alpha" => visual.alpha,
                        // The look squeezes nothing at 0 (either sign) and the program says 0.
                        "Squeeze" => match visual.squeeze {
                            Some(squeeze) => squeeze.t,
                            None if *value == 0.0 => *value,
                            None => 0.0,
                        },
                        other => panic!("{}: fx draws no {other}", case.name()),
                    };
                    assert!(
                        same(*value, want),
                        "{} driven {driven:?} {field}: KIR1 {value:e}, fx {want:e}",
                        case.name()
                    );
                    compared += 1;
                }
            }
        }
    }
    assert!(compared >= 6000, "only {compared} values compared");
}
