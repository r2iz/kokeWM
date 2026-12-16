// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-foreign v1 and v2 as a [`TestClient`] uses them: an application exports its toplevel
//! and passes the handle on; another client (a portal, say) imports it and makes it the
//! parent of a dialog of its own. GTK 3 speaks v1, GTK 4 v2.

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::foreign::zv1::client::zxdg_exported_v1::{self, ZxdgExportedV1};
use wayland_protocols::xdg::foreign::zv1::client::zxdg_exporter_v1::ZxdgExporterV1;
use wayland_protocols::xdg::foreign::zv1::client::zxdg_imported_v1::{self, ZxdgImportedV1};
use wayland_protocols::xdg::foreign::zv1::client::zxdg_importer_v1::ZxdgImporterV1;
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exported_v2::{self, ZxdgExportedV2};
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exporter_v2::ZxdgExporterV2;
use wayland_protocols::xdg::foreign::zv2::client::zxdg_imported_v2::{self, ZxdgImportedV2};
use wayland_protocols::xdg::foreign::zv2::client::zxdg_importer_v2::ZxdgImporterV2;

use super::{ClientError, ClientToplevel, Events, TestClient};

/// The version of xdg-foreign an export or import is made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForeignVersion {
    /// xdg-foreign-unstable-v1 (GTK 3).
    V1,
    /// xdg-foreign-unstable-v2 (GTK 4).
    V2,
}

/// A toplevel a [`TestClient`] exported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientExport(usize);

/// A toplevel a [`TestClient`] imported by its handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientImport(usize);

/// The xdg-foreign objects of a client and what they received.
#[derive(Default)]
pub(super) struct Foreign {
    pub(super) exporter_v1: Option<ZxdgExporterV1>,
    pub(super) importer_v1: Option<ZxdgImporterV1>,
    pub(super) exporter: Option<ZxdgExporterV2>,
    pub(super) importer: Option<ZxdgImporterV2>,
    /// The exports, with their handles once the compositor sent them (`None` once
    /// destroyed).
    exported: Vec<Option<(Exported, Option<String>)>>,
    /// The imports, and whether the compositor told each that its toplevel went (`None`
    /// once destroyed).
    imported: Vec<Option<(Imported, bool)>>,
}

enum Exported {
    V1(ZxdgExportedV1),
    V2(ZxdgExportedV2),
}

enum Imported {
    V1(ZxdgImportedV1),
    V2(ZxdgImportedV2),
}

impl TestClient {
    /// Exports `toplevel` with xdg-foreign v2; [`Self::export_handle`] has its handle once
    /// the compositor sent it.
    pub fn export_toplevel(
        &mut self,
        toplevel: ClientToplevel,
    ) -> Result<ClientExport, ClientError> {
        self.export_toplevel_with(ForeignVersion::V2, toplevel)
    }

    /// Exports `toplevel` with xdg-foreign `version`.
    pub fn export_toplevel_with(
        &mut self,
        version: ForeignVersion,
        toplevel: ClientToplevel,
    ) -> Result<ClientExport, ClientError> {
        let surface = self
            .events
            .toplevel(toplevel)
            .ok_or(ClientError::UnknownToplevel)?
            .surface
            .clone();
        let key = self.events.foreign.exported.len();
        let qh = self.queue.handle();
        let foreign = &self.events.foreign;
        let exported = match version {
            ForeignVersion::V1 => Exported::V1(
                foreign
                    .exporter_v1
                    .as_ref()
                    .ok_or(ClientError::MissingGlobal("zxdg_exporter_v1"))?
                    .export(&surface, &qh, key),
            ),
            ForeignVersion::V2 => Exported::V2(
                foreign
                    .exporter
                    .as_ref()
                    .ok_or(ClientError::MissingGlobal("zxdg_exporter_v2"))?
                    .export_toplevel(&surface, &qh, key),
            ),
        };
        self.events.foreign.exported.push(Some((exported, None)));
        Ok(ClientExport(key))
    }

    /// The handle of `export`, once the compositor sent it.
    pub fn export_handle(&self, export: ClientExport) -> Option<&str> {
        self.events
            .foreign
            .exported
            .get(export.0)?
            .as_ref()?
            .1
            .as_deref()
    }

    /// Revokes `export`: the parent relationships made with its handle end.
    pub fn unexport(&mut self, export: ClientExport) {
        match self
            .events
            .foreign
            .exported
            .get_mut(export.0)
            .and_then(Option::take)
        {
            Some((Exported::V1(exported), _)) => exported.destroy(),
            Some((Exported::V2(exported), _)) => exported.destroy(),
            None => {}
        }
    }

    /// Imports the toplevel of `handle` (which another client exported) with xdg-foreign v2.
    pub fn import_toplevel(&mut self, handle: &str) -> Result<ClientImport, ClientError> {
        self.import_toplevel_with(ForeignVersion::V2, handle)
    }

    /// Imports the toplevel of `handle` with xdg-foreign `version`.
    pub fn import_toplevel_with(
        &mut self,
        version: ForeignVersion,
        handle: &str,
    ) -> Result<ClientImport, ClientError> {
        let key = self.events.foreign.imported.len();
        let qh = self.queue.handle();
        let foreign = &self.events.foreign;
        let imported = match version {
            ForeignVersion::V1 => Imported::V1(
                foreign
                    .importer_v1
                    .as_ref()
                    .ok_or(ClientError::MissingGlobal("zxdg_importer_v1"))?
                    .import(handle.into(), &qh, key),
            ),
            ForeignVersion::V2 => Imported::V2(
                foreign
                    .importer
                    .as_ref()
                    .ok_or(ClientError::MissingGlobal("zxdg_importer_v2"))?
                    .import_toplevel(handle.into(), &qh, key),
            ),
        };
        self.events.foreign.imported.push(Some((imported, false)));
        Ok(ClientImport(key))
    }

    /// Makes the imported toplevel the parent of `child`, a toplevel of this client.
    pub fn set_parent_of(
        &mut self,
        import: ClientImport,
        child: ClientToplevel,
    ) -> Result<(), ClientError> {
        let surface = &self
            .events
            .toplevel(child)
            .ok_or(ClientError::UnknownToplevel)?
            .surface;
        let Some(Some((imported, _))) = self.events.foreign.imported.get(import.0) else {
            return Err(ClientError::UnknownToplevel);
        };
        match imported {
            Imported::V1(imported) => imported.set_parent_of(surface),
            Imported::V2(imported) => imported.set_parent_of(surface),
        }
        Ok(())
    }

    /// Destroys `import`: the parent relationships made with it end.
    pub fn unimport(&mut self, import: ClientImport) {
        match self
            .events
            .foreign
            .imported
            .get_mut(import.0)
            .and_then(Option::take)
        {
            Some((Imported::V1(imported), _)) => imported.destroy(),
            Some((Imported::V2(imported), _)) => imported.destroy(),
            None => {}
        }
    }

    /// Whether the compositor told `import` that the imported toplevel is gone (or its
    /// handle never named one).
    pub fn import_destroyed(&self, import: ClientImport) -> bool {
        self.events
            .foreign
            .imported
            .get(import.0)
            .is_some_and(|i| i.as_ref().is_some_and(|(_, destroyed)| *destroyed))
    }
}

impl Events {
    fn foreign_handle(&mut self, key: usize, handle: String) {
        if let Some(Some((_, sent))) = self.foreign.exported.get_mut(key) {
            *sent = Some(handle);
        }
    }

    fn foreign_import_destroyed(&mut self, key: usize) {
        if let Some(Some((_, destroyed))) = self.foreign.imported.get_mut(key) {
            *destroyed = true;
        }
    }
}

impl Dispatch<ZxdgExportedV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ZxdgExportedV1,
        event: zxdg_exported_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_exported_v1::Event::Handle { handle } = event {
            events.foreign_handle(*key, handle);
        }
    }
}

impl Dispatch<ZxdgExportedV2, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ZxdgExportedV2,
        event: zxdg_exported_v2::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_exported_v2::Event::Handle { handle } = event {
            events.foreign_handle(*key, handle);
        }
    }
}

impl Dispatch<ZxdgImportedV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ZxdgImportedV1,
        event: zxdg_imported_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_imported_v1::Event::Destroyed = event {
            events.foreign_import_destroyed(*key);
        }
    }
}

impl Dispatch<ZxdgImportedV2, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ZxdgImportedV2,
        event: zxdg_imported_v2::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_imported_v2::Event::Destroyed = event {
            events.foreign_import_destroyed(*key);
        }
    }
}

delegate_noop!(Events: ignore ZxdgExporterV1);
delegate_noop!(Events: ignore ZxdgImporterV1);
delegate_noop!(Events: ignore ZxdgExporterV2);
delegate_noop!(Events: ignore ZxdgImporterV2);
