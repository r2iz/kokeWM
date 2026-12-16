// SPDX-License-Identifier: GPL-3.0-or-later
//! The bus addresses koke-dbus connects to: only one the app names explicitly, and only a
//! unix socket path (m3-plan 3 の 47; ADR-007, M3-0 addendum 1 and its 2026-10-10 addendum).
//!
//! zbus falls back to the user's buses when no address is given, and its `unixexec:` and
//! `ibus:` transports start processes: an address string the app passes through from the
//! environment must not do either.

use std::path::{Path, PathBuf};

/// A bus address koke-dbus may connect to: a single `unix:path=PATH` entry, PATH absolute
/// (after its `%XX` escapes), optionally with a `guid`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusAddress {
    address: String,
    path: PathBuf,
    guid: Option<String>,
}

/// Why an address is refused.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    /// It is not one `unix:path=` entry: another transport (`tcp:`, `unixexec:`,
    /// `autolaunch:`, ...), a unix socket found some other way (`runtime=yes`, `dir=`,
    /// `abstract=`), several entries, or nothing.
    #[error("{0:?} is not one `unix:path=` socket address")]
    NotUnixPath(String),
    /// Its socket path is relative, or an escape in it is malformed.
    #[error("{0:?} does not name an absolute socket path")]
    NotAbsolute(String),
}

impl BusAddress {
    /// Accepts `address` if it is a single `unix:path=` entry with an absolute path.
    pub fn parse(address: &str) -> Result<Self, AddressError> {
        let not_unix = || AddressError::NotUnixPath(address.to_owned());
        let keys = address.strip_prefix("unix:").ok_or_else(not_unix)?;
        if address.contains(';') {
            return Err(not_unix());
        }
        let mut path = None;
        let mut guid = None;
        for pair in keys.split(',') {
            match pair.split_once('=') {
                Some(("path", value)) if path.is_none() => path = Some(value),
                Some(("guid", value)) => guid = Some(value.to_owned()),
                _ => return Err(not_unix()),
            }
        }
        let path = path.ok_or_else(not_unix)?;
        match unescape(path) {
            Some(path) if path.starts_with('/') => Ok(Self {
                address: address.to_owned(),
                path: PathBuf::from(path),
                guid,
            }),
            _ => Err(AddressError::NotAbsolute(address.to_owned())),
        }
    }

    /// The address, as it was given.
    pub fn as_str(&self) -> &str {
        &self.address
    }

    /// The socket's path, its escapes decoded.
    pub(crate) fn socket_path(&self) -> &Path {
        &self.path
    }

    /// The bus's GUID, when the address names one: the bus must have it.
    pub(crate) fn guid(&self) -> Option<&str> {
        self.guid.as_deref()
    }
}

/// `value` with its `%XX` escapes decoded; `None` when an escape is malformed or the result
/// is no UTF-8.
fn unescape(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        if b == b'%' {
            let hex = std::str::from_utf8(tail.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &tail[2..];
        } else {
            bytes.push(b);
            rest = tail;
        }
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unix_socket_path_is_accepted() {
        for address in [
            "unix:path=/run/user/1000/bus",
            "unix:path=/t/run/bus,guid=0123456789abcdef0123456789abcdef",
            "unix:guid=0123456789abcdef0123456789abcdef,path=/t/run/bus",
            "unix:path=%2ft%2frun%2fbus",
        ] {
            assert_eq!(
                BusAddress::parse(address).map(|a| a.as_str().to_owned()),
                Ok(address.to_owned())
            );
        }
    }

    /// The service connects to the socket itself (J-6846: [`crate::bus_socket`]): the path
    /// with its escapes decoded, and the GUID the bus must have.
    #[test]
    fn the_socket_path_and_the_guid_are_read() {
        let plain = BusAddress::parse("unix:path=/t/run/bus").unwrap();
        assert_eq!(plain.socket_path(), Path::new("/t/run/bus"));
        assert_eq!(plain.guid(), None);
        let escaped =
            BusAddress::parse("unix:guid=0123456789abcdef0123456789abcdef,path=%2ft%2fr%20n%2fbus")
                .unwrap();
        assert_eq!(escaped.socket_path(), Path::new("/t/r n/bus"));
        assert_eq!(escaped.guid(), Some("0123456789abcdef0123456789abcdef"));
    }

    /// Another transport may start a process (`unixexec:`, `ibus:`) or reach another
    /// machine, and a unix socket found some other way may be the user's default bus.
    #[test]
    fn anything_but_one_unix_socket_path_is_refused() {
        for address in [
            "",
            "unix:",
            "unix:runtime=yes",
            "unix:abstract=/tmp/dbus-x",
            "unix:dir=/tmp",
            "unix:tmpdir=/tmp",
            "unix:path=/a,path=/b",
            "unix:path=/a;unix:path=/b",
            "unixexec:path=/bin/sh,argv1=-c",
            "ibus:",
            "tcp:host=localhost,port=4000",
            "autolaunch:",
            "systemd:",
            "launchd:env=X",
            "vsock:cid=2,port=4000",
        ] {
            assert_eq!(
                BusAddress::parse(address),
                Err(AddressError::NotUnixPath(address.to_owned())),
                "{address:?}"
            );
        }
    }

    #[test]
    fn a_relative_or_malformed_path_is_refused() {
        for address in [
            "unix:path=bus",
            "unix:path=./bus",
            "unix:path=",
            "unix:path=/a%zz",
        ] {
            assert_eq!(
                BusAddress::parse(address),
                Err(AddressError::NotAbsolute(address.to_owned())),
                "{address:?}"
            );
        }
    }
}
