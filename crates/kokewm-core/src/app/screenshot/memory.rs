// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures asked for by kokeWM itself, given back in its memory instead of a file: a window's
//! raw layer uncut ([`State::picture_window`]) or the whole desktop
//! ([`State::picture_desktop`]).
//!
//! Dropping the [`PictureReceipt`] cancels the picture: it is not drawn if it was not yet, and
//! its pixels are dropped otherwise. The [`Witness`] is called in the same step of the loop as
//! each draw, so that who asked can note what the picture shows.

use std::fmt;
use std::fs::File;
use std::io::{self, Write as _};
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::task::Poll;

use koke_dbus::mutter::{ShotError, ShotKind, ShotName};
use koke_geom::{GlobalLogical, Rect, Scale120};
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};
use rustix::io::Errno;
use smithay::utils::{Physical, Rectangle};

use super::ShotTo;
use super::compose::Picture;
use super::limits::PictureSize;
use super::save;
use crate::app::State;
use crate::input::OutputId;

/// The most bytes of one encoded picture.
pub(crate) const MAX_PNG: usize = 16 * 1024 * 1024;

/// What makes a memory file unchangeable, whoever holds a copy of its fd.
const SEALS: SealFlags = SealFlags::SHRINK
    .union(SealFlags::GROW)
    .union(SealFlags::WRITE)
    .union(SealFlags::SEAL);

/// A PNG in a memory file that nothing can change anymore, so that another process may be
/// handed a copy of the fd.
#[derive(Debug)]
pub(crate) struct PngPicture {
    /// Copies share its offset: it is only ever read with `pread`.
    pub(crate) fd: OwnedFd,
    /// The file's length.
    pub(crate) bytes: usize,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PictureFailure {
    #[error("the picture is over {MAX_PNG} bytes")]
    TooLarge,
    #[error("{0}")]
    Failed(String),
}

type Outcome = Result<PngPicture, PictureFailure>;

/// Where the outcome is put, from the loop or a writer thread. The first one counts.
#[derive(Clone, Debug)]
pub(crate) struct PictureReply(Weak<Mutex<Option<Outcome>>>);

impl PictureReply {
    pub(super) fn is_abandoned(&self) -> bool {
        self.0.strong_count() == 0
    }

    pub(super) fn settle(&self, outcome: Outcome) {
        if let Some(slot) = self.0.upgrade() {
            slot.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert(outcome);
        }
    }

    pub(super) fn fail(&self, why: impl Into<String>) {
        self.settle(Err(PictureFailure::Failed(why.into())));
    }
}

#[derive(Debug)]
pub(crate) struct PictureReceipt(Arc<Mutex<Option<Outcome>>>);

impl PictureReceipt {
    /// The outcome, once there is one; a failure if nobody is left to answer.
    pub(crate) fn poll(&self) -> Poll<Outcome> {
        // Before the slot is read: the last reply settles before it goes.
        let unanswerable = Arc::weak_count(&self.0) == 0;
        let outcome = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        match outcome {
            Some(outcome) => Poll::Ready(outcome),
            None if unanswerable => {
                Poll::Ready(Err(PictureFailure::Failed("its writer stopped".into())))
            }
            None => Poll::Pending,
        }
    }
}

pub(crate) fn picture_channel() -> (PictureReply, PictureReceipt) {
    let slot = Arc::default();
    (PictureReply(Arc::downgrade(&slot)), PictureReceipt(slot))
}

/// What was just drawn of a picture.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Drawn {
    /// A window's layer: what it covers of the surface tree's physical space, and where the
    /// window's geometry is there.
    Window {
        rect: Rectangle<i32, Physical>,
        geometry: Rectangle<i32, Physical>,
        scale: Scale120,
    },
    /// An output's part of the desktop. Told again if the renderer dropped the first one.
    Output(OutputId),
}

type Saw = dyn Fn(&State, Drawn);

#[derive(Clone)]
pub(crate) struct Witness(Rc<Saw>);

impl Witness {
    pub(crate) fn new(saw: impl Fn(&State, Drawn) + 'static) -> Self {
        Self(Rc::new(saw))
    }

    pub(super) fn saw(&self, state: &State, drawn: Drawn) {
        (self.0)(state, drawn);
    }
}

impl fmt::Debug for Witness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Witness")
    }
}

/// What a desktop picture covers, and its size.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct DesktopPicture {
    pub(crate) area: Rect<i32, GlobalLogical>,
    pub(crate) scale: Scale120,
    pub(crate) image_size: (u32, u32),
}

/// `picture` as a PNG in memory, within [`MAX_PNG`].
pub(super) fn encoded(picture: &Picture) -> Outcome {
    let png = save::encode_within(picture, MAX_PNG)
        .map_err(|e| PictureFailure::Failed(e.to_string()))?
        .ok_or(PictureFailure::TooLarge)?;
    let fd = sealed(&png).map_err(|e| PictureFailure::Failed(format!("no memory file: {e}")))?;
    Ok(PngPicture {
        fd,
        bytes: png.len(),
        width: picture.width,
        height: picture.height,
    })
}

/// A new memory file of `bytes`, under [`SEALS`].
fn sealed(bytes: &[u8]) -> io::Result<OwnedFd> {
    let create = |flags| {
        let flags = flags | MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
        memfd_create("kokewm-picture", flags)
    };
    let fd = match create(MemfdFlags::NOEXEC_SEAL) {
        // Linux before 6.3 does not know the flag.
        Err(Errno::INVAL) => create(MemfdFlags::empty()),
        created => created,
    }?;
    let mut file = File::from(fd);
    file.write_all(bytes)?;
    fcntl_add_seals(&file, SEALS)?;
    Ok(file.into())
}

impl State {
    /// Takes a picture of the whole desktop, without the cursor and what only scanouts show.
    pub(crate) fn picture_desktop(
        &mut self,
        reply: PictureReply,
        witness: Witness,
    ) -> Result<DesktopPicture, ShotError> {
        let failed = |why: String| ShotError(why);
        let framed = self.framed(ShotKind::Screen)?;
        let area = framed.area;
        let (scale, size) =
            PictureSize::fit(area, self.scales_of(framed)).map_err(|e| failed(e.to_string()))?;
        let scale = Scale120::from_f64_rounded(scale).map_err(|e| failed(e.to_string()))?;
        // No file is written: the name is not used.
        let name = ShotName::parse("Screenshot").map_err(|e| failed(e.to_string()))?;
        self.start_shot(framed, false, name, None, ShotTo::Memory(reply))
            .map_err(|(e, _)| e)?;
        if let Some(shot) = self.screenshots.pending.last_mut() {
            shot.witness = Some(witness);
        }
        Ok(DesktopPicture {
            area,
            scale,
            image_size: (size.width, size.height),
        })
    }

    /// How many desktop pictures are being drawn (they count as captures).
    pub(crate) fn desktop_pictures_under_way(&self) -> usize {
        (self.screenshots.pending.iter())
            .filter(|shot| matches!(shot.answer, ShotTo::Memory(_)))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Picture {
        Picture {
            width: 2,
            height: 1,
            rgba: vec![1, 2, 3, 255, 0, 0, 0, 0],
        }
    }

    /// The whole file: a byte more than it should have is asked for.
    fn contents(png: &PngPicture) -> Vec<u8> {
        let mut bytes = vec![0; png.bytes + 1];
        let read = rustix::io::pread(&png.fd, &mut bytes, 0).unwrap();
        bytes.truncate(read);
        bytes
    }

    #[test]
    fn the_first_outcome_is_told_once() {
        let (reply, receipt) = picture_channel();
        assert!(receipt.poll().is_pending());
        reply.settle(encoded(&picture()));
        reply.fail("too late");
        let Poll::Ready(Ok(png)) = receipt.poll() else {
            panic!("the picture");
        };
        assert_eq!((png.width, png.height), (2, 1));
        assert!(contents(&png).starts_with(b"\x89PNG"));
        assert!(receipt.poll().is_pending(), "taken");
    }

    #[test]
    fn a_picture_is_a_file_that_nobody_can_change() {
        let png = encoded(&picture()).unwrap();
        let written = save::encode_within(&picture(), MAX_PNG).unwrap().unwrap();
        assert_eq!(png.bytes, written.len());
        assert_eq!(contents(&png), written);

        let seals = rustix::fs::fcntl_get_seals(&png.fd).unwrap();
        assert!(seals.contains(SEALS), "{seals:?}");
        let copy = png.fd.try_clone().unwrap();
        let refused = Err(Errno::PERM);
        assert_eq!(rustix::io::pwrite(&copy, b"x", 0), refused);
        assert_eq!(rustix::fs::ftruncate(&copy, 1), refused.map(drop));
        let longer = png.bytes as u64 + 1;
        assert_eq!(rustix::fs::ftruncate(&copy, longer), refused.map(drop));
        let more = SealFlags::FUTURE_WRITE;
        assert_eq!(rustix::fs::fcntl_add_seals(&copy, more), refused.map(drop));
        let flags = rustix::io::fcntl_getfd(&png.fd).unwrap();
        assert!(flags.contains(rustix::io::FdFlags::CLOEXEC));
    }

    #[test]
    fn dropping_either_side_tells_the_other() {
        let (reply, receipt) = picture_channel();
        assert!(!reply.is_abandoned());
        drop(receipt);
        assert!(reply.is_abandoned());
        reply.fail("nobody hears it");

        let (reply, receipt) = picture_channel();
        drop(reply);
        assert!(matches!(receipt.poll(), Poll::Ready(Err(_))));
    }
}
