// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::tally`'s declaration tally counts each window's configures and revisions as
//! that window's: a window that unmaps or goes while it is open takes them out with it
//! (J-5088 (2)), so the configures always are those of the windows it counts.

use koke_ui::Insets;

use super::{ConfigureSettled, Declaration, DeclarationSettled};
use crate::app::ui::test_support::window;

fn settled(n: u32) -> ConfigureSettled {
    ConfigureSettled {
        window: window(n),
        states: 0,
        configures: 1,
        timed_out: false,
    }
}

/// Window 1 is configured for new insets, then unmaps before its revision settles; window 2
/// settles its own: the tally is window 2's alone (1 configure for 1 window whose insets
/// changed, 1 revision), not window 1's configure besides.
#[test]
fn a_window_that_unmaps_while_it_is_open_takes_its_configures_out() {
    let mut open = Declaration::open([(window(1), Insets::all(20)), (window(2), Insets::all(20))]);
    open.configured(window(1));
    open.configured(window(2));
    open.unmapped(window(1));
    open.settled(&settled(2));
    let tally = open.close(|id| (id == window(2)).then_some(Insets::all(30)));
    assert_eq!(
        tally,
        DeclarationSettled {
            declarations: 1,
            windows: 1,
            insets_changed: 1,
            configures: 1,
            settled: 1,
            timed_out: 0,
        }
    );
}

/// A window that went without its unmap being told (none of its insets at the close) is
/// not counted, nor its configures and its revisions.
#[test]
fn a_window_gone_at_the_close_is_not_counted() {
    let mut open = Declaration::open([(window(1), Insets::all(20)), (window(2), Insets::all(20))]);
    for n in [1, 2] {
        open.configured(window(n));
        open.settled(&settled(n));
    }
    let tally = open.close(|id| (id == window(2)).then_some(Insets::all(30)));
    assert_eq!(
        (
            tally.windows,
            tally.insets_changed,
            tally.configures,
            tally.settled
        ),
        (1, 1, 1, 1)
    );
}
