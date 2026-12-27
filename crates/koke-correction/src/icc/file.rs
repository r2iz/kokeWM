// SPDX-License-Identifier: GPL-3.0-or-later
//! A profile's file: its header, its tags and their numbers, each read within its bounds.

use std::fmt;

use super::pipeline::Pcs;

const HEADER_BYTES: usize = 128;

/// More tags than any profile has: the header is not a profile's then.
const MAX_TAGS: u32 = 1024;

/// Four characters that name a tag, its type, or a color space.
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct Signature([u8; 4]);

impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.trim_ascii_end().escape_ascii())
    }
}

impl fmt::Debug for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

/// Why a profile cannot be used for an output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IccError {
    /// It has no profile's header.
    #[error("it is not an ICC profile")]
    NotAProfile,
    /// It has fewer bytes than its header says.
    #[error("it is cut short: {found} of its {declared} bytes are there")]
    CutShort {
        /// The bytes the header says it has.
        declared: u32,
        /// The bytes there are.
        found: usize,
    },
    /// Its header leaves no room for its tags' table.
    #[error("its header says that it ends after {0} bytes, before its tags' table does")]
    TooSmall(u32),
    /// It is of a version that is not read.
    #[error("it is of ICC version {0}; versions 2 to 4 are read")]
    Version(u8),
    /// It is not a monitor's (nor a color space's).
    #[error("it is a profile of the class {0}, not a monitor's (mntr)")]
    Class(Signature),
    /// Its device has other channels.
    #[error("its device's colors are {0}, not RGB")]
    Device(Signature),
    /// It connects through a space that is not read.
    #[error("its connection space is {0}, not XYZ or Lab")]
    ConnectionSpace(Signature),
    /// It has neither a table nor a matrix and curves to the device.
    #[error("it has no way from colors to the monitor's: neither B2A0 nor a matrix with curves")]
    NoWayToDevice,
    /// One of its tags cannot be read.
    #[error("its {tag} tag {problem}")]
    Tag {
        /// Which one.
        tag: Signature,
        /// What is wrong with it.
        problem: TagProblem,
    },
}

/// What is wrong with a profile's tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TagProblem {
    /// It, or what it holds, goes past its end.
    #[error("ends before its data does")]
    CutShort,
    /// It is of a type that it may not have, or that is not read.
    #[error("is of the type {0}, which is not read there")]
    Type(Signature),
    /// Its numbers make no sense.
    #[error("cannot be used: {0}")]
    Invalid(&'static str),
}

impl IccError {
    pub(super) fn tag(name: &[u8; 4], problem: TagProblem) -> Self {
        Self::Tag {
            tag: Signature(*name),
            problem,
        }
    }
}

/// A monitor's profile with its tags' places.
pub(super) struct File<'a> {
    /// As many as its header says it has.
    bytes: &'a [u8],
    tags: &'a [[u8; 12]],
    pub(super) pcs: Pcs,
}

impl<'a> File<'a> {
    /// Reads the header and the tags' table of `bytes`.
    pub(super) fn parse(bytes: &'a [u8]) -> Result<Self, IccError> {
        let header = bytes.get(..HEADER_BYTES).ok_or(IccError::NotAProfile)?;
        let word = |at: usize| [header[at], header[at + 1], header[at + 2], header[at + 3]];
        if word(36) != *b"acsp" {
            return Err(IccError::NotAProfile);
        }
        let declared = u32::from_be_bytes(word(0));
        let bytes = bytes.get(..declared as usize).ok_or(IccError::CutShort {
            declared,
            found: bytes.len(),
        })?;
        let too_small = IccError::TooSmall(declared);
        let version = header[8];
        if !(2..=4).contains(&version) {
            return Err(IccError::Version(version));
        }
        // A color space's own profile (`spac`: sRGB's) says as much as a monitor's.
        if ![*b"mntr", *b"spac"].contains(&word(12)) {
            return Err(IccError::Class(Signature(word(12))));
        }
        if word(16) != *b"RGB " {
            return Err(IccError::Device(Signature(word(16))));
        }
        let pcs = match &word(20) {
            b"XYZ " => Pcs::Xyz,
            b"Lab " => Pcs::Lab,
            other => return Err(IccError::ConnectionSpace(Signature(*other))),
        };
        let (count, table) = (bytes.get(HEADER_BYTES..))
            .and_then(<[u8]>::split_first_chunk::<4>)
            .ok_or(too_small)?;
        let count = u32::from_be_bytes(*count);
        if count > MAX_TAGS {
            return Err(IccError::NotAProfile);
        }
        let tags = table
            .as_chunks::<12>()
            .0
            .get(..count as usize)
            .ok_or(too_small)?;
        Ok(Self { bytes, tags, pcs })
    }

    /// The tag of that name, if the profile has it.
    pub(super) fn tag(&self, name: &[u8; 4]) -> Option<Tag<'a>> {
        let [_, _, _, _, place @ ..] = self.tags.iter().find(|tag| tag.starts_with(name))?;
        let [a, b, c, d, e, f, g, h] = *place;
        let start = u32::from_be_bytes([a, b, c, d]) as usize;
        let length = u32::from_be_bytes([e, f, g, h]) as usize;
        Some(Tag {
            name: *name,
            bytes: (start.checked_add(length)).and_then(|end| self.bytes.get(start..end)),
        })
    }
}

/// A tag of a profile.
pub(super) struct Tag<'a> {
    name: [u8; 4],
    /// `None` if it is not within the file.
    bytes: Option<&'a [u8]>,
}

impl<'a> Tag<'a> {
    /// The tag's data from its start.
    pub(super) fn data(&self) -> Result<Data<'a>, IccError> {
        let bytes = (self.bytes).ok_or(IccError::tag(&self.name, TagProblem::CutShort))?;
        Ok(Data {
            tag: self.name,
            bytes,
            at: 0,
        })
    }

    /// The data after the type and the reserved bytes of a tag of the type `kind`.
    pub(super) fn of_type(&self, kind: &[u8; 4]) -> Result<Data<'a>, IccError> {
        let mut data = self.data()?;
        let found = data.kind()?;
        if found == *kind {
            Ok(data)
        } else {
            Err(data.wrong_type(found))
        }
    }
}

/// A tag's data, read from where the last reading ended.
#[derive(Clone)]
pub(super) struct Data<'a> {
    tag: [u8; 4],
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Data<'a> {
    pub(super) fn bytes(&mut self, count: usize) -> Result<&'a [u8], IccError> {
        let end = self.at.checked_add(count);
        let bytes = end.and_then(|end| self.bytes.get(self.at..end));
        self.at = self.at.saturating_add(count);
        bytes.ok_or(self.problem(TagProblem::CutShort))
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], IccError> {
        let bytes = self.bytes(N)?;
        Ok(std::array::from_fn(|i| bytes[i]))
    }

    pub(super) fn u8(&mut self) -> Result<u8, IccError> {
        Ok(u8::from_be_bytes(self.array()?))
    }

    pub(super) fn u16(&mut self) -> Result<u16, IccError> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub(super) fn u32(&mut self) -> Result<u32, IccError> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    /// An `s15Fixed16Number`.
    pub(super) fn s15f16(&mut self) -> Result<f64, IccError> {
        Ok(f64::from(i32::from_be_bytes(self.array()?)) / 65536.0)
    }

    /// The bytes of the whole tag.
    pub(super) fn len(&self) -> usize {
        self.bytes.len()
    }

    /// `count` samples of `width` bytes (1 or 2), as 16-bit ones.
    pub(super) fn samples(&mut self, count: usize, width: usize) -> Result<Box<[u16]>, IccError> {
        let bytes = count
            .checked_mul(width)
            .ok_or(self.problem(TagProblem::CutShort))?;
        let bytes = self.bytes(bytes)?;
        match width {
            1 => Ok(bytes.iter().map(|&v| u16::from(v) * 257).collect()),
            2 => Ok(bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&v| u16::from_be_bytes(v))
                .collect()),
            _ => Err(self.invalid("its samples have neither 8 nor 16 bits")),
        }
    }

    /// The type of the element that starts here, and past its reserved bytes.
    pub(super) fn kind(&mut self) -> Result<[u8; 4], IccError> {
        let kind = self.array()?;
        self.bytes(4)?;
        Ok(kind)
    }

    /// Past the bytes that fill the last 4 up, counted from the tag's start.
    pub(super) fn align(&mut self) {
        self.at = self.at.next_multiple_of(4);
    }

    /// The same tag's data from `offset` bytes after its start.
    pub(super) fn at_offset(&self, offset: u32) -> Self {
        Self {
            at: offset as usize,
            ..self.clone()
        }
    }

    pub(super) fn wrong_type(&self, found: [u8; 4]) -> IccError {
        self.problem(TagProblem::Type(Signature(found)))
    }

    pub(super) fn invalid(&self, why: &'static str) -> IccError {
        self.problem(TagProblem::Invalid(why))
    }

    fn problem(&self, problem: TagProblem) -> IccError {
        IccError::tag(&self.tag, problem)
    }
}
