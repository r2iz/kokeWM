// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of how far rectangles go on from a line: as counting whole px of them says.

use super::*;

const SIDE: i32 = 12;

type Px = [i32; 4];

/// How many whole px beside `line` are covered all along `spans`, px by px.
fn counted(rects: &[Px], column: bool, line: i32, toward: Toward, spans: &[[i32; 2]]) -> i32 {
    let covered = |at: i32, along: i32| {
        let (x, y) = if column { (at, along) } else { (along, at) };
        (rects.iter()).any(|[l, t, r, b]| (*l..*r).contains(&x) && (*t..*b).contains(&y))
    };
    (0..SIDE)
        .take_while(|step| {
            let at = match toward {
                Toward::After => line + step,
                Toward::Before => line - 1 - step,
            };
            spans
                .iter()
                .all(|[from, to]| (*from..*to).all(|along| covered(at, along)))
        })
        .count() as i32
}

/// The same numbers below `most` on every run (a linear congruence).
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, most: i32) -> i32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        ((self.0 >> 33) % most as u64) as i32
    }

    /// A span of whole px, at least 1 long, that ends by `SIDE`.
    fn span(&mut self) -> [i32; 2] {
        let from = self.below(SIDE);
        [from, from + 1 + self.below(SIDE - from)]
    }
}

#[test]
fn it_goes_on_as_far_as_every_px_beside_the_line_is_covered() {
    let mut numbers = Numbers(1);
    let mut beyond = 0;
    for _ in 0..20_000 {
        let rects: Vec<Px> = (0..numbers.below(9))
            .map(|_| {
                let ([l, r], [t, b]) = (numbers.span(), numbers.span());
                [l, t, r, b]
            })
            .collect();
        let spans: Vec<[i32; 2]> = (0..1 + numbers.below(2)).map(|_| numbers.span()).collect();
        let line = numbers.below(SIDE + 1);
        let most = f64::from(numbers.below(2 * SIDE)) / 2.0;
        let over = Over::of(rects.iter().map(|r| {
            let [l, t, r, b] = r.map(f64::from);
            Rect::from_edges(l, t, r, b).expect("a rectangle")
        }));
        let along = spans.iter().map(|span| span.map(f64::from));
        for toward in [Toward::After, Toward::Before] {
            for column in [true, false] {
                let counted = counted(&rects, column, line, toward, &spans);
                beyond += usize::from(counted > 1);
                let at = f64::from(line);
                let went = match column {
                    true => over.past_column(at, toward, along.clone(), most),
                    false => over.past_row(at, toward, along.clone(), most),
                };
                let what = format!("{rects:?} from {line} over {spans:?}, {toward:?} {column}");
                assert_eq!(went, f64::from(counted).min(most), "{what}");
            }
        }
    }
    assert!(beyond > 1000, "the premise: {beyond}");
}

#[test]
fn a_hole_goes_on_everywhere() {
    let spans = [[0.0, 5.0]].into_iter();
    assert_eq!(
        Over::Everywhere.past_column(3.0, Toward::After, spans.clone(), 0.5),
        0.5
    );
    let nothing = Over::of([]);
    assert_eq!(nothing.past_row(3.0, Toward::Before, spans, 0.5), 0.0);
}
