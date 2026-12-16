// SPDX-License-Identifier: GPL-3.0-or-later
//! The cases of a test's table, each run to its end though another fails: a case runs on a
//! thread of its own, so that its panic ends that thread alone, with what it held (its
//! fixture, a log capture under way), and the next case starts afresh. The test fails once
//! every case ran, naming the cases that failed (each panic's own message is printed as it
//! happens).

use std::fmt::Debug;

/// Runs `case` for each of `cases` in turn, each on a thread of its own; fails with the
/// cases that failed, after every case ran.
///
/// # Panics
/// If a case failed, or a thread cannot be started.
pub(crate) fn every_case<C, F>(cases: &[C], case: F)
where
    C: Copy + Debug + Send + 'static,
    F: Fn(C) + Clone + Send + 'static,
{
    let failed: Vec<C> = cases
        .iter()
        .copied()
        .filter(|&c| {
            let run = case.clone();
            std::thread::Builder::new()
                .name(format!("{c:?}"))
                .spawn(move || run(c))
                .expect("a thread for the case")
                .join()
                .is_err()
        })
        .collect();
    assert!(failed.is_empty(), "the cases that failed: {failed:?}");
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::every_case;

    /// A failing case does not stop the cases after it, and the run fails naming each case
    /// that failed.
    #[test]
    fn every_case_runs_and_the_failing_ones_are_named() {
        let ran = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&ran);
        let run = std::thread::spawn(move || {
            every_case(&[1, 2, 3, 4], move |c: i32| {
                seen.lock().expect("the cases run").push(c);
                assert!(c % 2 == 1, "case {c} fails");
            });
        })
        .join();
        assert_eq!(*ran.lock().expect("the cases ran"), [1, 2, 3, 4]);
        let message = run.expect_err("the run fails");
        let message = message
            .downcast_ref::<String>()
            .expect("an assertion's message");
        assert!(
            message.contains("the cases that failed: [2, 4]"),
            "{message}"
        );
    }
}
