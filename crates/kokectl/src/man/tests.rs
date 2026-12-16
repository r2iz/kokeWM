// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: kokectl's man page (m6-plan I3): made from the command table, and installed as made.

use std::path::Path;

use super::page;
use crate::table::COMMANDS;

#[test]
fn the_page_tells_every_command_with_its_words_bold_and_values_italic() {
    let page = page();
    assert!(
        page.starts_with(".\\\" SPDX-License-Identifier: GPL-3.0-or-later\n"),
        "{page}"
    );
    assert!(page.contains("\n.TH KOKECTL 1 "), "{page}");
    for section in [
        "NAME",
        "SYNOPSIS",
        "DESCRIPTION",
        "COMMANDS",
        "ENVIRONMENT",
        "EXIT STATUS",
    ] {
        assert!(page.contains(&format!("\n.SH {section}\n")), "{section}");
    }
    assert!(
        page.contains(
            "\\fBoutput\\fR \\fINAME\\fR \\fBscale\\fR \\fISCALE\\fR [\\fB\\-\\-save\\fR]"
        ),
        "{page}"
    );
    assert!(
        page.contains("\\fBevents\\fR [\\fB\\-\\-kind\\fR \\fIKIND[,KIND...]\\fR]..."),
        "{page}"
    );
    assert!(page.matches("\n.TP\n").count() >= COMMANDS.len());
    assert!(
        page.contains("or a window screenshot failed or could not be written."),
        "{page}"
    );
    assert!(
        page.contains("\nkokectl screenshot window \\-\\-focused \\-o shot.png\n"),
        "{page}"
    );
    for spec in COMMANDS {
        let about = spec.about.replace('-', "\\-");
        assert!(page.contains(&about), "{about}");
    }
    // No line of text starts as a request would.
    for line in page.lines().filter(|l| !l.starts_with('.')) {
        assert!(!line.starts_with('\''), "{line:?}");
    }
}

/// The installed page (`data/man/kokectl.1`) is the one made. `KOKECTL_BLESS=1` writes it
/// again (look at the diff before keeping it).
#[test]
fn the_installed_page_is_kokectls() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/man/kokectl.1");
    if std::env::var_os("KOKECTL_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("the directory");
        std::fs::write(&path, page()).expect("the page is written");
    }
    let installed = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (KOKECTL_BLESS=1 writes it)", path.display()));
    assert_eq!(installed, page());
}
