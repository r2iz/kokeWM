// SPDX-License-Identifier: GPL-3.0-or-later
//! The primary plane's explicit format and modifier pairs for asynchronous flips.

use std::io;

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::drm::DrmSurface;
use smithay::reexports::drm::control::{Device as ControlDevice, property};

use crate::backend::tty::card;

/// Only a missing IN_FORMATS_ASYNC permits a legacy probe. An unreadable or malformed
/// property leaves no known async pairs.
pub(super) fn read(surface: &DrmSurface) -> Option<FormatSet> {
    advertised(primary_blob(surface))
}

fn primary_blob(surface: &DrmSurface) -> io::Result<Option<Vec<u8>>> {
    for (&id, &value) in surface.get_properties(surface.plane())?.iter() {
        let info = surface.get_property(id)?;
        if info.name().to_bytes() != b"IN_FORMATS_ASYNC" {
            continue;
        }
        if info.value_type() != property::ValueType::Blob || value == 0 || value > u32::MAX.into() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        return surface.get_property_blob(value).map(Some);
    }
    Ok(None)
}

fn advertised(blob: io::Result<Option<Vec<u8>>>) -> Option<FormatSet> {
    let bytes = match blob {
        Ok(None) => return None,
        Ok(Some(bytes)) => bytes,
        Err(error) => {
            tracing::warn!(%error, "cannot read IN_FORMATS_ASYNC, disabling async flips");
            return Some(FormatSet::default());
        }
    };
    let Some(pairs) = card::in_formats(&bytes) else {
        tracing::warn!("malformed IN_FORMATS_ASYNC, disabling async flips");
        return Some(FormatSet::default());
    };
    let formats = pairs
        .into_iter()
        .filter_map(|(code, modifier)| {
            let modifier = Modifier::from(modifier);
            (modifier != Modifier::Invalid).then_some(Format {
                code: Fourcc::try_from(code).ok()?,
                modifier,
            })
        })
        .collect();
    Some(formats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC};

    #[test]
    fn only_a_missing_property_allows_the_legacy_probe() {
        assert!(advertised(Ok(None)).is_none());
        for blob in [
            Err(io::ErrorKind::PermissionDenied.into()),
            Ok(Some(Vec::new())),
            Ok(Some(vec![0; 24])),
        ] {
            assert!(advertised(blob).unwrap().iter().next().is_none());
        }
    }

    #[test]
    fn dg2_clear_color_has_an_empty_mask_and_xr30_uses_only_its_listed_modifiers() {
        let blob = card::in_formats_blob(
            &[Fourcc::Xrgb8888 as u32, Fourcc::Xrgb2101010 as u32],
            &[
                (I915_4_TILED_DG2_RC_CCS_CC.into(), 0, &[]),
                (I915_4_TILED_DG2_RC_CCS.into(), 0, &[0, 1]),
                (I915_4_TILED.into(), 0, &[1]),
                (Modifier::Invalid.into(), 0, &[0, 1]),
            ],
        );
        let formats = advertised(Ok(Some(blob))).unwrap();
        assert_eq!(formats.iter().count(), 3);
        for (code, modifier) in [
            (Fourcc::Xrgb8888, I915_4_TILED_DG2_RC_CCS),
            (Fourcc::Xrgb2101010, I915_4_TILED_DG2_RC_CCS),
            (Fourcc::Xrgb2101010, I915_4_TILED),
        ] {
            assert!(formats.contains(&Format { code, modifier }));
        }
    }

    #[test]
    fn unknown_fourccs_do_not_shift_the_mask_or_imply_support() {
        let blob = card::in_formats_blob(
            &[u32::MAX, Fourcc::Xrgb2101010 as u32],
            &[(0, 0, &[0]), (I915_4_TILED.into(), 0, &[1])],
        );
        let formats = advertised(Ok(Some(blob))).unwrap();
        assert_eq!(formats.iter().count(), 1);
        assert!(formats.contains(&Format {
            code: Fourcc::Xrgb2101010,
            modifier: I915_4_TILED,
        }));
    }
}
