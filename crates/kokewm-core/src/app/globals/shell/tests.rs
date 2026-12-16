// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-foreign (row D6; v1 and v2 with one table, m3-plan R1): the window of one client as
//! the parent of another client's dialog, as a portal opens its file chooser over the
//! application that asked for it. GTK 3 applications export with v1, the GTK 4 portal
//! imports with v2.

use koke_geom::Point;
use koke_resource::census::CensusSnapshot;

use crate::assert_census_eq;
use crate::testkit::client::{ClientExport, ClientImport, ForeignVersion, TestClient};
use crate::testkit::fixture::Fixture;
use crate::wm::{WindowId, WindowView};

/// The window views, by id.
fn views(fixture: &Fixture) -> Vec<WindowView> {
    fixture.state().windows().world().windows
}

fn view(fixture: &Fixture, id: WindowId) -> WindowView {
    views(fixture)
        .into_iter()
        .find(|v| v.id == id)
        .expect("a mapped window")
}

/// The ids of the windows, in the order they were added.
fn window_ids(fixture: &Fixture) -> Vec<WindowId> {
    fixture.state().windows().iter().map(|(id, _)| id).collect()
}

/// An application with two windows (at the origin, the one it exports, and at (32, 32)) and
/// a portal that imported the exported one by its handle and has a dialog over it.
struct Portal {
    fixture: Fixture,
    /// The census before any client connected.
    base: CensusSnapshot,
    app: TestClient,
    portal: TestClient,
    export: ClientExport,
    import: ClientImport,
}

impl Portal {
    fn open() -> Self {
        Self::open_with(ForeignVersion::V2, ForeignVersion::V2)
    }

    /// The application exports with `export`, the portal imports with `import`.
    fn open_with(export: ForeignVersion, import: ForeignVersion) -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut app = fixture.connect().expect("a client");
        let mut portal = fixture.connect().expect("a client");
        let parent = fixture.map_toplevel(&mut app).expect("a mapped toplevel");
        fixture.map_toplevel(&mut app).expect("a mapped toplevel");
        let export = app.export_toplevel_with(export, parent).expect("an export");
        fixture.roundtrip(&mut app).expect("a roundtrip");
        let handle = app.export_handle(export).expect("a handle").to_owned();

        let import = portal
            .import_toplevel_with(import, &handle)
            .expect("an import");
        let dialog = portal.create_toplevel_without_commit().expect("a toplevel");
        portal.set_parent_of(import, dialog).expect("a request");
        portal.commit(dialog).expect("the initial commit");
        fixture.roundtrip(&mut portal).expect("a roundtrip");
        portal.ack_configure_and_attach(dialog).expect("mapped");
        fixture
            .settle(&mut [&mut app, &mut portal])
            .expect("settled");
        Self {
            fixture,
            base,
            app,
            portal,
            export,
            import,
        }
    }
}

/// The dialog of the portal goes over the window it was made a dialog of (a step into it),
/// not onto the next step of the cascade, and the policy's world names its parent.
#[test]
fn a_dialog_opens_over_the_window_another_client_exported() {
    let p = Portal::open();
    let ids = window_ids(&p.fixture);

    let dialog = view(&p.fixture, ids[2]);
    assert_eq!(dialog.facts.parent, Some(ids[0]));
    assert_eq!(
        dialog.rect.origin(),
        Point::new(32.0, 32.0),
        "a step into its parent at the origin, not the free step (64, 64)"
    );
    assert!(!p.portal.import_destroyed(p.import));
}

/// Once the application revokes its export, the dialog has no parent any more.
#[test]
fn a_revoked_export_ends_the_parent() {
    let mut p = Portal::open();
    let ids = window_ids(&p.fixture);

    p.app.unexport(p.export);
    p.fixture
        .settle(&mut [&mut p.app, &mut p.portal])
        .expect("settled");

    assert_eq!(view(&p.fixture, ids[2]).facts.parent, None);
    assert_eq!(views(&p.fixture).len(), 3, "the dialog stays");
}

/// A handle that names no exported window is told so at once.
#[test]
fn an_unknown_handle_imports_nothing() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut portal = fixture.connect().expect("a client");

    let import = portal.import_toplevel("no-such-handle").expect("an import");
    fixture.roundtrip(&mut portal).expect("a roundtrip");

    assert!(portal.import_destroyed(import));
}

/// The application and the portal go: the export, the import and the parent relationship
/// hold nothing back.
#[test]
fn the_exports_and_imports_go_with_their_clients() {
    let Portal {
        mut fixture,
        base,
        app,
        portal,
        ..
    } = Portal::open();

    fixture.disconnect(app).expect("disconnected");
    fixture.disconnect(portal).expect("disconnected");

    assert_census_eq!(base, fixture.census());
}

const VERSIONS: [(ForeignVersion, ForeignVersion); 4] = [
    (ForeignVersion::V1, ForeignVersion::V1),
    (ForeignVersion::V1, ForeignVersion::V2),
    (ForeignVersion::V2, ForeignVersion::V1),
    (ForeignVersion::V2, ForeignVersion::V2),
];

/// A handle exported with either version names the same window to an import of either: the
/// two versions share one table.
#[test]
fn v1_and_v2_handles_share_one_table() {
    for (export, import) in VERSIONS {
        let p = Portal::open_with(export, import);
        let ids = window_ids(&p.fixture);
        let dialog = view(&p.fixture, ids[2]);
        assert_eq!(
            dialog.facts.parent,
            Some(ids[0]),
            "exported with {export:?}, imported with {import:?}"
        );
        assert_eq!(dialog.rect.origin(), Point::new(32.0, 32.0));
        assert!(!p.portal.import_destroyed(p.import));
    }
}

/// A revoked export, of either version, ends the parent and tells its imports, of either
/// version, that they are gone.
#[test]
fn a_revoked_export_destroys_its_imports() {
    for (export, import) in VERSIONS {
        let mut p = Portal::open_with(export, import);
        let ids = window_ids(&p.fixture);

        p.app.unexport(p.export);
        p.fixture
            .settle(&mut [&mut p.app, &mut p.portal])
            .expect("settled");

        assert_eq!(
            view(&p.fixture, ids[2]).facts.parent,
            None,
            "{export:?} {import:?}"
        );
        assert!(p.portal.import_destroyed(p.import), "{export:?} {import:?}");
    }
}

/// The portal destroys its import: the dialog it made a dialog of the window has no parent
/// any more.
#[test]
fn a_destroyed_import_ends_the_parent() {
    for (export, import) in VERSIONS {
        let mut p = Portal::open_with(export, import);
        let ids = window_ids(&p.fixture);

        p.portal.unimport(p.import);
        p.fixture
            .settle(&mut [&mut p.app, &mut p.portal])
            .expect("settled");

        assert_eq!(
            view(&p.fixture, ids[2]).facts.parent,
            None,
            "{export:?} {import:?}"
        );
    }
}

/// The exported window goes: its imports are told, and a later import of its handle finds
/// nothing.
#[test]
fn an_exported_window_that_goes_destroys_its_imports() {
    for (export, import) in VERSIONS {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut app = fixture.connect().expect("a client");
        let mut portal = fixture.connect().expect("a client");
        let parent = fixture.map_toplevel(&mut app).expect("a mapped toplevel");
        let exported = app.export_toplevel_with(export, parent).expect("an export");
        fixture.roundtrip(&mut app).expect("a roundtrip");
        let handle = app.export_handle(exported).expect("a handle").to_owned();
        let first = portal
            .import_toplevel_with(import, &handle)
            .expect("an import");
        fixture.roundtrip(&mut portal).expect("a roundtrip");
        assert!(!portal.import_destroyed(first));

        app.destroy_toplevel(parent).expect("destroyed");
        fixture
            .settle(&mut [&mut app, &mut portal])
            .expect("settled");
        assert!(portal.import_destroyed(first), "{export:?} {import:?}");

        let second = portal
            .import_toplevel_with(import, &handle)
            .expect("an import");
        fixture.roundtrip(&mut portal).expect("a roundtrip");
        assert!(portal.import_destroyed(second), "{export:?} {import:?}");
    }
}

/// A v1 handle that names no exported window is told so at once, as a v2 one is.
#[test]
fn an_unknown_handle_imports_nothing_with_v1() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut portal = fixture.connect().expect("a client");

    let import = portal
        .import_toplevel_with(ForeignVersion::V1, "no-such-handle")
        .expect("an import");
    fixture.roundtrip(&mut portal).expect("a roundtrip");

    assert!(portal.import_destroyed(import));
}

/// The clients go, with exports and imports of both versions: the table holds nothing back.
#[test]
fn the_exports_and_imports_of_both_versions_go_with_their_clients() {
    for (export, import) in VERSIONS {
        let Portal {
            mut fixture,
            base,
            app,
            portal,
            ..
        } = Portal::open_with(export, import);

        fixture.disconnect(app).expect("disconnected");
        fixture.disconnect(portal).expect("disconnected");

        assert_census_eq!(base, fixture.census());
        assert!(
            fixture.state().globals.shell.xdg_foreign.is_empty(),
            "{export:?} {import:?}"
        );
    }
}
