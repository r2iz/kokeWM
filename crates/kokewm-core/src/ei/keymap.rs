// SPDX-License-Identifier: GPL-3.0-or-later
//! The seat's keymap as EI hands it to a client: a read-only file of xkb's text.

use std::fs::File;
use std::io::{self, Write as _};
use std::os::fd::{AsFd as _, AsRawFd as _, OwnedFd};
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
    file: File,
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
        let mut file = File::from(fd);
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

    /// The keymap for one client, unless kokeWM is out of descriptors.
    pub(super) fn for_a_client(&self) -> Option<SentKeymap> {
        let opened = || {
            let path = format!("/proc/self/fd/{}", self.0.file.as_raw_fd());
            let file = File::open(path)?;
            let spare = file.as_fd().try_clone_to_owned()?;
            io::Result::Ok(SentKeymap {
                file,
                len: self.0.len,
                spare,
            })
        };
        opened()
            .inspect_err(|e| tracing::warn!(%e, "no keymap for an EI keyboard"))
            .ok()
    }
}

/// A keymap on its way to one client, opened for it alone: it may read the file from where
/// the descriptor stands, which clients of the same one would move for each other.
pub(super) struct SentKeymap {
    file: File,
    len: u32,
    /// Kept for the copy `reis` makes of the descriptor: without one left it panics.
    spare: OwnedFd,
}

impl SentKeymap {
    /// Says that it is the keymap of the new keyboard `device`, before that is done.
    pub(super) fn tell(self, device: &Device) {
        if let Some(keyboard) = device.interface::<eis::Keyboard>() {
            drop(self.spare);
            keyboard.keymap(KeymapType::Xkb, self.len, self.file.as_fd());
        }
    }
}

impl PartialEq for EiKeymap {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.text == other.0.text
    }
}
