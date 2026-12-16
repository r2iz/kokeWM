// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-foreign v1 and v2 as kokeWM serves them (m3-plan R1): a client exports its toplevel
//! and gets a handle; another client imports the handle and makes the toplevel the parent
//! of a toplevel of its own (a portal's dialog over the application that asked for it).
//! Smithay serves v2 only, with a table of its own typed to v2's objects, so a v1 export
//! could not be imported with v2 (GTK 3 applications export with v1, the GTK 4 portal
//! imports with v2): here both versions share one table of handles.
//!
//! This module speaks the protocols and keeps the table; whether a surface is a toplevel,
//! and setting and ending a parent, are the handler's. An export of a surface that is not a
//! toplevel, and a `set_parent_of` the handler refuses, are protocol errors (v2's
//! `invalid_surface`, the same code for v1, which defines none). An import is told it is
//! destroyed when its handle names nothing, when the export is revoked, and when the
//! exported toplevel goes ([`XdgForeign::toplevel_gone`]); the parents set through it end
//! with it.

use std::collections::HashMap;

use rustix::rand::{GetRandomFlags, getrandom};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::xdg::foreign::zv1::server::{
    zxdg_exported_v1::{self, ZxdgExportedV1},
    zxdg_exporter_v1::{self, ZxdgExporterV1},
    zxdg_imported_v1::{self, ZxdgImportedV1},
    zxdg_importer_v1::{self, ZxdgImporterV1},
};
use wayland_protocols::xdg::foreign::zv2::server::{
    zxdg_exported_v2::{self, ZxdgExportedV2},
    zxdg_exporter_v2::{self, ZxdgExporterV2},
    zxdg_imported_v2::{self, ZxdgImportedV2},
    zxdg_importer_v2::{self, ZxdgImporterV2},
};

/// The version of each global.
const VERSION: u32 = 1;

/// The error code of a surface that is not an xdg_toplevel (v2's `invalid_surface`).
const INVALID_SURFACE: u32 = 0;

/// What the compositor does for xdg-foreign.
pub(crate) trait XdgForeignHandler {
    /// The table of the exported toplevels and their imports.
    fn xdg_foreign(&mut self) -> &mut XdgForeign;

    /// Whether `surface` is an xdg_toplevel: what may be exported.
    fn is_toplevel(&self, surface: &WlSurface) -> bool;

    /// Makes `parent` the parent of `child`; false if it may not be (`child` is not a
    /// toplevel, or the parent would be its own ancestor).
    fn set_foreign_parent(&mut self, child: &WlSurface, parent: &WlSurface) -> bool;

    /// Ends the parent `set_foreign_parent` gave `child`, if `parent` still is its parent.
    fn unset_foreign_parent(&mut self, child: &WlSurface, parent: &WlSurface);
}

/// Creates the v1 and v2 exporter and importer globals on `display`, for every client.
pub(crate) fn create_globals<D>(display: &DisplayHandle)
where
    D: GlobalDispatch<ZxdgExporterV1, ForeignGlobal>
        + GlobalDispatch<ZxdgImporterV1, ForeignGlobal>
        + GlobalDispatch<ZxdgExporterV2, ForeignGlobal>
        + GlobalDispatch<ZxdgImporterV2, ForeignGlobal>
        + 'static,
{
    display.create_global::<D, ZxdgExporterV1, _>(VERSION, ForeignGlobal);
    display.create_global::<D, ZxdgImporterV1, _>(VERSION, ForeignGlobal);
    display.create_global::<D, ZxdgExporterV2, _>(VERSION, ForeignGlobal);
    display.create_global::<D, ZxdgImporterV2, _>(VERSION, ForeignGlobal);
}

/// The data of the globals and of the bound exporters and importers.
#[derive(Debug)]
pub(crate) struct ForeignGlobal;

/// An exported toplevel's object's data: its handle.
#[derive(Debug)]
pub(crate) struct ExportData {
    handle: String,
}

/// Identifies one import while it exists (never reused).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ImportId(u64);

/// An imported toplevel's object's data.
#[derive(Debug)]
pub(crate) struct ImportData {
    id: ImportId,
}

/// The exported toplevels by handle, and the live imports, of both versions.
#[derive(Debug, Default)]
pub(crate) struct XdgForeign {
    exports: HashMap<String, WlSurface>,
    imports: HashMap<ImportId, Import>,
    /// Exports made, which keeps the handles unique.
    exported: u64,
    next_import: u64,
}

/// A live import: the handle it named while that names an export, and the toplevels it was
/// made the parent of.
#[derive(Debug)]
struct Import {
    handle: Option<String>,
    object: Imported,
    children: Vec<WlSurface>,
}

/// An imported toplevel's object, of either version.
#[derive(Debug)]
enum Imported {
    V1(ZxdgImportedV1),
    V2(ZxdgImportedV2),
}

impl Imported {
    fn destroyed(&self) {
        match self {
            Self::V1(imported) => imported.destroyed(),
            Self::V2(imported) => imported.destroyed(),
        }
    }

    fn invalid_surface(&self) {
        let message = "the surface cannot have this parent";
        match self {
            Self::V1(imported) => imported.post_error(INVALID_SURFACE, message),
            Self::V2(imported) => {
                imported.post_error(zxdg_imported_v2::Error::InvalidSurface, message);
            }
        }
    }
}

impl XdgForeign {
    /// Whether nothing is exported or imported.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.exports.is_empty() && self.imports.is_empty()
    }

    /// The exported `surface` is gone: the imports of its handles are told so, and the
    /// handles name nothing any more. Returns the parents that end with them, as (child,
    /// parent) for [`XdgForeignHandler::unset_foreign_parent`].
    pub(crate) fn toplevel_gone(&mut self, surface: &WlSurface) -> Vec<(WlSurface, WlSurface)> {
        let handles: Vec<String> = self
            .exports
            .iter()
            .filter(|(_, exported)| *exported == surface)
            .map(|(handle, _)| handle.clone())
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| self.revoke(&handle))
            .collect()
    }

    /// Exports `surface` under a new handle, and returns the handle.
    fn export(&mut self, surface: WlSurface) -> String {
        self.exported += 1;
        let handle = format!("{}-{}", unguessable(), self.exported);
        self.exports.insert(handle.clone(), surface);
        handle
    }

    /// Revokes `handle`: its imports are told they are destroyed and name nothing any more.
    /// Returns the parents that end, as (child, parent).
    fn revoke(&mut self, handle: &str) -> Vec<(WlSurface, WlSurface)> {
        let Some(parent) = self.exports.remove(handle) else {
            return Vec::new();
        };
        let mut ended = Vec::new();
        for import in self.imports.values_mut() {
            if import.handle.as_deref() == Some(handle) {
                import.handle = None;
                import.object.destroyed();
                ended.extend(import.children.drain(..).map(|c| (c, parent.clone())));
            }
        }
        ended
    }

    fn new_import_id(&mut self) -> ImportId {
        self.next_import += 1;
        ImportId(self.next_import)
    }

    /// Adds import `id` of `handle`; one whose handle names no live export is told at once
    /// that it is destroyed.
    fn import(&mut self, id: ImportId, handle: String, object: Imported) {
        let known = self.exports.get(&handle).is_some_and(Resource::is_alive);
        if !known {
            object.destroyed();
        }
        let import = Import {
            handle: known.then_some(handle),
            object,
            children: Vec::new(),
        };
        self.imports.insert(id, import);
    }

    /// The toplevel import `id` names, if it still names one.
    fn imported(&self, id: ImportId) -> Option<WlSurface> {
        let handle = self.imports.get(&id)?.handle.as_ref()?;
        self.exports.get(handle).cloned()
    }

    /// Import `id` is gone. Returns the parents that end with it, as (child, parent).
    fn import_gone(&mut self, id: ImportId) -> Vec<(WlSurface, WlSurface)> {
        let parent = self.imported(id);
        let Some(import) = self.imports.remove(&id) else {
            return Vec::new();
        };
        parent.map_or_else(Vec::new, |parent| {
            import
                .children
                .into_iter()
                .map(|child| (child, parent.clone()))
                .collect()
        })
    }
}

/// A handle another client cannot guess, from the kernel's randomness (none if it gives
/// none: the count of exports keeps the handles unique).
fn unguessable() -> String {
    let mut bytes = [0u8; 16];
    if let Err(e) = getrandom(&mut bytes, GetRandomFlags::empty()) {
        tracing::warn!(%e, "no randomness for an xdg-foreign handle");
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Exports `surface` and returns its handle, if it is a toplevel; else `exporter` is sent
/// the protocol error.
fn export<D: XdgForeignHandler>(
    state: &mut D,
    surface: WlSurface,
    exporter: &impl Resource,
) -> Option<String> {
    if !state.is_toplevel(&surface) {
        exporter.post_error(INVALID_SURFACE, "only an xdg_toplevel can be exported");
        return None;
    }
    Some(state.xdg_foreign().export(surface))
}

/// Ends each (child, parent) of `ended`.
fn unset_parents<D: XdgForeignHandler>(state: &mut D, ended: Vec<(WlSurface, WlSurface)>) {
    for (child, parent) in ended {
        state.unset_foreign_parent(&child, &parent);
    }
}

/// Makes the toplevel import `id` names the parent of `child`.
fn set_parent_of<D: XdgForeignHandler>(state: &mut D, id: ImportId, child: WlSurface) {
    let Some(parent) = state.xdg_foreign().imported(id) else {
        return;
    };
    if !state.set_foreign_parent(&child, &parent) {
        if let Some(import) = state.xdg_foreign().imports.get(&id) {
            import.object.invalid_surface();
        }
        return;
    }
    if let Some(import) = state.xdg_foreign().imports.get_mut(&id)
        && !import.children.contains(&child)
    {
        import.children.push(child);
    }
}

impl<D> GlobalDispatch2<ZxdgExporterV1, D> for ForeignGlobal
where
    D: Dispatch<ZxdgExporterV1, ForeignGlobal> + 'static,
{
    fn bind(
        &self,
        _state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZxdgExporterV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        data_init.init(resource, ForeignGlobal);
    }
}

impl<D> GlobalDispatch2<ZxdgExporterV2, D> for ForeignGlobal
where
    D: Dispatch<ZxdgExporterV2, ForeignGlobal> + 'static,
{
    fn bind(
        &self,
        _state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZxdgExporterV2>,
        data_init: &mut DataInit<'_, D>,
    ) {
        data_init.init(resource, ForeignGlobal);
    }
}

impl<D> GlobalDispatch2<ZxdgImporterV1, D> for ForeignGlobal
where
    D: Dispatch<ZxdgImporterV1, ForeignGlobal> + 'static,
{
    fn bind(
        &self,
        _state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZxdgImporterV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        data_init.init(resource, ForeignGlobal);
    }
}

impl<D> GlobalDispatch2<ZxdgImporterV2, D> for ForeignGlobal
where
    D: Dispatch<ZxdgImporterV2, ForeignGlobal> + 'static,
{
    fn bind(
        &self,
        _state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZxdgImporterV2>,
        data_init: &mut DataInit<'_, D>,
    ) {
        data_init.init(resource, ForeignGlobal);
    }
}

impl<D> Dispatch2<ZxdgExporterV1, D> for ForeignGlobal
where
    D: Dispatch<ZxdgExportedV1, ExportData> + XdgForeignHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &ZxdgExporterV1,
        request: zxdg_exporter_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zxdg_exporter_v1::Request::Export { id, surface } => {
                if let Some(handle) = export(state, surface, resource) {
                    let exported = data_init.init(
                        id,
                        ExportData {
                            handle: handle.clone(),
                        },
                    );
                    exported.handle(handle);
                }
            }
            zxdg_exporter_v1::Request::Destroy => {}
            _ => unreachable!("zxdg_exporter_v1 has no other request"),
        }
    }
}

impl<D> Dispatch2<ZxdgExporterV2, D> for ForeignGlobal
where
    D: Dispatch<ZxdgExportedV2, ExportData> + XdgForeignHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &ZxdgExporterV2,
        request: zxdg_exporter_v2::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zxdg_exporter_v2::Request::ExportToplevel { id, surface } => {
                if let Some(handle) = export(state, surface, resource) {
                    let exported = data_init.init(
                        id,
                        ExportData {
                            handle: handle.clone(),
                        },
                    );
                    exported.handle(handle);
                }
            }
            zxdg_exporter_v2::Request::Destroy => {}
            _ => unreachable!("zxdg_exporter_v2 has no other request"),
        }
    }
}

impl<D> Dispatch2<ZxdgImporterV1, D> for ForeignGlobal
where
    D: Dispatch<ZxdgImportedV1, ImportData> + XdgForeignHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        _resource: &ZxdgImporterV1,
        request: zxdg_importer_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zxdg_importer_v1::Request::Import { id, handle } => {
                let key = state.xdg_foreign().new_import_id();
                let imported = data_init.init(id, ImportData { id: key });
                state
                    .xdg_foreign()
                    .import(key, handle, Imported::V1(imported));
            }
            zxdg_importer_v1::Request::Destroy => {}
            _ => unreachable!("zxdg_importer_v1 has no other request"),
        }
    }
}

impl<D> Dispatch2<ZxdgImporterV2, D> for ForeignGlobal
where
    D: Dispatch<ZxdgImportedV2, ImportData> + XdgForeignHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        _resource: &ZxdgImporterV2,
        request: zxdg_importer_v2::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zxdg_importer_v2::Request::ImportToplevel { id, handle } => {
                let key = state.xdg_foreign().new_import_id();
                let imported = data_init.init(id, ImportData { id: key });
                state
                    .xdg_foreign()
                    .import(key, handle, Imported::V2(imported));
            }
            zxdg_importer_v2::Request::Destroy => {}
            _ => unreachable!("zxdg_importer_v2 has no other request"),
        }
    }
}

impl<D> Dispatch2<ZxdgExportedV1, D> for ExportData
where
    D: XdgForeignHandler + 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        _resource: &ZxdgExportedV1,
        request: zxdg_exported_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            // The export is revoked once the request is handled (`destroyed`).
            zxdg_exported_v1::Request::Destroy => {}
            _ => unreachable!("zxdg_exported_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _resource: &ZxdgExportedV1) {
        let ended = state.xdg_foreign().revoke(&self.handle);
        unset_parents(state, ended);
    }
}

impl<D> Dispatch2<ZxdgExportedV2, D> for ExportData
where
    D: XdgForeignHandler + 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        _resource: &ZxdgExportedV2,
        request: zxdg_exported_v2::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            // The export is revoked once the request is handled (`destroyed`).
            zxdg_exported_v2::Request::Destroy => {}
            _ => unreachable!("zxdg_exported_v2 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _resource: &ZxdgExportedV2) {
        let ended = state.xdg_foreign().revoke(&self.handle);
        unset_parents(state, ended);
    }
}

impl<D> Dispatch2<ZxdgImportedV1, D> for ImportData
where
    D: XdgForeignHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        _resource: &ZxdgImportedV1,
        request: zxdg_imported_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zxdg_imported_v1::Request::SetParentOf { surface } => {
                set_parent_of(state, self.id, surface);
            }
            // The import is gone once the request is handled (`destroyed`).
            zxdg_imported_v1::Request::Destroy => {}
            _ => unreachable!("zxdg_imported_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _resource: &ZxdgImportedV1) {
        let ended = state.xdg_foreign().import_gone(self.id);
        unset_parents(state, ended);
    }
}

impl<D> Dispatch2<ZxdgImportedV2, D> for ImportData
where
    D: XdgForeignHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        _resource: &ZxdgImportedV2,
        request: zxdg_imported_v2::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zxdg_imported_v2::Request::SetParentOf { surface } => {
                set_parent_of(state, self.id, surface);
            }
            // The import is gone once the request is handled (`destroyed`).
            zxdg_imported_v2::Request::Destroy => {}
            _ => unreachable!("zxdg_imported_v2 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _resource: &ZxdgImportedV2) {
        let ended = state.xdg_foreign().import_gone(self.id);
        unset_parents(state, ended);
    }
}
