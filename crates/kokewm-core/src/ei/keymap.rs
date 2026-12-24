// SPDX-License-Identifier: GPL-3.0-or-later
//! The seat's keymap as EI hands it to a client: a read-only file of xkb's text.

use std::io::{self, Write as _};
use std::os::fd::AsFd as _;
use std::sync::Arc;

use reis::eis;
use reis::eis::keyboard::KeymapType;
use reis::request::Device;
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};

/// A keymap in a sealed file, shared by the connections it is offered on.
#[derive(Clone, Debug)]
pub(crate) struct EiKeymap(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    text: String,
    file: std::fs::File,
    len: u32,
}

impl EiKeymap {
    /// The keymap of `text` (xkb's text format). The file ends in a NUL that its length does
    /// not count: a client may read it as a buffer or as a string.
    ///
    /// # Errors
    /// The file cannot be made.
    pub(crate) fn new(text: &str) -> io::Result<Self> {
        let len = u32::try_from(text.len()).map_err(io::Error::other)?;
        let fd = memfd_create(
            "kokewm-ei-keymap",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )?;
        let mut file = std::fs::File::from(fd);
        file.write_all(text.as_bytes())?;
        file.write_all(&[0])?;
        let seals = SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL;
        fcntl_add_seals(&file, seals)?;
        Ok(Self(Arc::new(Inner {
            text: text.to_owned(),
            file,
            len,
        })))
    }

    /// Whether it is the keymap of `text`.
    pub(crate) fn is(&self, text: &str) -> bool {
        self.0.text == text
    }

    /// Whether there is a descriptor for the copy `reis` makes of the file's to send it,
    /// without which it panics.
    pub(super) fn can_be_sent(&self) -> bool {
        self.0.file.try_clone().is_ok()
    }

    /// Says that it is the keymap of the new keyboard `device`, before that is done.
    pub(super) fn describe(&self, device: &Device) {
        if let Some(keyboard) = device.interface::<eis::Keyboard>() {
            keyboard.keymap(KeymapType::Xkb, self.0.len, self.0.file.as_fd());
        }
    }
}

impl PartialEq for EiKeymap {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.text == other.0.text
    }
}
