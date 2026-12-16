// SPDX-License-Identifier: GPL-3.0-or-later
//! An atomic commit request as the probe builds it: property writes on KMS objects, some of
//! whose values exist only once the device has made them (blobs and framebuffers), so that
//! the same request can be printed by --dry-run and sent by a run.

use std::fmt;

/// A KMS object the probe writes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Object {
    Connector(u32),
    Crtc(u32),
    Plane(u32),
}

impl Object {
    pub(crate) fn id(self) -> u32 {
        match self {
            Object::Connector(id) | Object::Crtc(id) | Object::Plane(id) => id,
        }
    }
}

impl fmt::Display for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Object::Connector(id) => write!(f, "connector {id}"),
            Object::Crtc(id) => write!(f, "crtc {id}"),
            Object::Plane(id) => write!(f, "plane {id}"),
        }
    }
}

/// A property value; the symbolic ones name an object the device makes before the commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Value {
    Raw(u64),
    /// The MODE_ID blob of the probe's mode.
    ModeBlob,
    /// The HDR_OUTPUT_METADATA blob of the probe's metadata.
    HdrBlob,
    /// The framebuffer showing test image `n`.
    Image(u8),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Raw(v) => write!(f, "{v}"),
            Value::ModeBlob => f.write_str("<mode blob>"),
            Value::HdrBlob => f.write_str("<hdr metadata blob>"),
            Value::Image(n) => write!(f, "<fb of image {n}>"),
        }
    }
}

/// One property write of a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Write {
    pub(crate) object: Object,
    pub(crate) property: String,
    pub(crate) property_id: u32,
    pub(crate) value: Value,
    /// How the value reads, such as an enum name.
    pub(crate) meaning: Option<String>,
}

/// The writes of one DRM_IOCTL_MODE_ATOMIC, at most one per object and property.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AtomicRequest {
    writes: Vec<Write>,
}

impl AtomicRequest {
    /// Adds `write`, replacing an earlier write to the same property of the same object.
    pub(crate) fn set(&mut self, write: Write) {
        match self
            .writes
            .iter_mut()
            .find(|w| w.object == write.object && w.property_id == write.property_id)
        {
            Some(earlier) => *earlier = write,
            None => self.writes.push(write),
        }
    }

    pub(crate) fn writes(&self) -> &[Write] {
        &self.writes
    }

    /// This request with the writes of `other` added over it.
    pub(crate) fn with(&self, other: &AtomicRequest) -> AtomicRequest {
        let mut both = self.clone();
        for write in &other.writes {
            both.set(write.clone());
        }
        both
    }
}

/// The flags of DRM_IOCTL_MODE_ATOMIC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommitFlags(u32);

impl CommitFlags {
    pub(crate) const PAGE_FLIP_EVENT: CommitFlags = CommitFlags(0x01);
    pub(crate) const TEST_ONLY: CommitFlags = CommitFlags(0x100);
    pub(crate) const NONBLOCK: CommitFlags = CommitFlags(0x200);
    pub(crate) const ALLOW_MODESET: CommitFlags = CommitFlags(0x400);
    /// A blocking commit that must not modeset.
    pub(crate) const NONE: CommitFlags = CommitFlags(0);

    pub(crate) fn bits(self) -> u32 {
        self.0
    }

    pub(crate) fn contains(self, other: CommitFlags) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for CommitFlags {
    type Output = CommitFlags;

    fn bitor(self, other: CommitFlags) -> CommitFlags {
        CommitFlags(self.0 | other.0)
    }
}

impl fmt::Display for CommitFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = [
            (CommitFlags::TEST_ONLY, "TEST_ONLY"),
            (CommitFlags::NONBLOCK, "NONBLOCK"),
            (CommitFlags::ALLOW_MODESET, "ALLOW_MODESET"),
            (CommitFlags::PAGE_FLIP_EVENT, "PAGE_FLIP_EVENT"),
        ];
        let set: Vec<&str> = names
            .iter()
            .filter(|(flag, _)| self.contains(*flag))
            .map(|(_, name)| *name)
            .collect();
        if set.is_empty() {
            f.write_str("none")
        } else {
            f.write_str(&set.join("|"))
        }
    }
}

/// An error number the kernel returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Errno(pub(crate) i32);

impl Errno {
    pub(crate) const EINTR: Errno = Errno(4);
    pub(crate) const EAGAIN: Errno = Errno(11);
    pub(crate) const EACCES: Errno = Errno(13);
    pub(crate) const EBUSY: Errno = Errno(16);
    pub(crate) const EINVAL: Errno = Errno(22);

    /// The symbolic name, for the errors a commit can return.
    pub(crate) fn name(self) -> Option<&'static str> {
        Some(match self.0 {
            1 => "EPERM",
            2 => "ENOENT",
            4 => "EINTR",
            11 => "EAGAIN",
            12 => "ENOMEM",
            13 => "EACCES",
            14 => "EFAULT",
            16 => "EBUSY",
            22 => "EINVAL",
            28 => "ENOSPC",
            34 => "ERANGE",
            95 => "EOPNOTSUPP",
            _ => return None,
        })
    }
}

impl fmt::Display for Errno {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(name) => write!(f, "{name} ({})", self.0),
            None => write!(f, "errno {}", self.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(object: Object, property: &str, value: u64) -> Write {
        let property_id = match property {
            "Colorspace" => 528,
            "max bpc" => 527,
            _ => 23,
        };
        Write {
            object,
            property: property.into(),
            property_id,
            value: Value::Raw(value),
            meaning: None,
        }
    }

    #[test]
    fn a_later_write_to_the_same_property_replaces_the_earlier() {
        let mut r = AtomicRequest::default();
        r.set(write(Object::Connector(521), "max bpc", 8));
        r.set(write(Object::Crtc(151), "ACTIVE", 1));
        r.set(write(Object::Connector(521), "max bpc", 10));
        r.set(write(Object::Plane(35), "max bpc", 3));
        assert_eq!(
            r.writes(),
            [
                write(Object::Connector(521), "max bpc", 10),
                write(Object::Crtc(151), "ACTIVE", 1),
                write(Object::Plane(35), "max bpc", 3),
            ]
        );
    }

    #[test]
    fn with_adds_the_other_requests_writes_over_this_one() {
        let mut a = AtomicRequest::default();
        a.set(write(Object::Connector(521), "Colorspace", 9));
        let mut b = AtomicRequest::default();
        b.set(write(Object::Connector(521), "max bpc", 10));
        b.set(write(Object::Connector(521), "Colorspace", 0));
        let both = a.with(&b);
        assert_eq!(
            both.writes(),
            [
                write(Object::Connector(521), "Colorspace", 0),
                write(Object::Connector(521), "max bpc", 10)
            ]
        );
        assert_eq!(a.writes().len(), 1);
    }

    #[test]
    fn flag_bits_are_the_kernels() {
        assert_eq!(
            CommitFlags::PAGE_FLIP_EVENT.bits(),
            drm_ffi::DRM_MODE_PAGE_FLIP_EVENT
        );
        assert_eq!(
            CommitFlags::TEST_ONLY.bits(),
            drm_ffi::DRM_MODE_ATOMIC_TEST_ONLY
        );
        assert_eq!(
            CommitFlags::NONBLOCK.bits(),
            drm_ffi::DRM_MODE_ATOMIC_NONBLOCK
        );
        assert_eq!(
            CommitFlags::ALLOW_MODESET.bits(),
            drm_ffi::DRM_MODE_ATOMIC_ALLOW_MODESET
        );
    }

    #[test]
    fn flags_print_as_the_kernel_names() {
        assert_eq!(CommitFlags::NONE.to_string(), "none");
        assert_eq!(
            (CommitFlags::TEST_ONLY | CommitFlags::ALLOW_MODESET).to_string(),
            "TEST_ONLY|ALLOW_MODESET"
        );
        assert_eq!(
            (CommitFlags::PAGE_FLIP_EVENT | CommitFlags::NONBLOCK).to_string(),
            "NONBLOCK|PAGE_FLIP_EVENT"
        );
        assert!((CommitFlags::TEST_ONLY | CommitFlags::NONBLOCK).contains(CommitFlags::TEST_ONLY));
        assert!(!CommitFlags::NONBLOCK.contains(CommitFlags::TEST_ONLY));
    }

    #[test]
    fn errno_prints_its_name_and_number() {
        assert_eq!(Errno::EINVAL.to_string(), "EINVAL (22)");
        assert_eq!(Errno(34).to_string(), "ERANGE (34)");
        assert_eq!(Errno(9999).to_string(), "errno 9999");
    }
}
