// SPDX-License-Identifier: GPL-3.0-or-later
//! The scanout buffers a chain asks KMS for when it changes depth, and how it asks.

use smithay::backend::allocator::format::{FormatSet, get_opaque};
use smithay::backend::allocator::{Fourcc, Modifier};

use super::{ScanoutDepth, ScanoutError};
use crate::drm_modifiers::I915_4_TILED_DG2_RC_CCS_CC;

/// The buffers of one depth: the depth's opaque fourcc with every modifier the renderer can
/// draw it with. KMS keeps those the primary plane takes (Smithay's `test_format`), and GBM
/// picks one of them for each buffer.
///
/// Only the opaque fourcc is asked for (XR24, XR30): the primary plane of the A770 takes both
/// (P1), and the alpha fourccs are a fallback of `DrmCompositor::new` only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScanoutFormat {
    fourcc: Fourcc,
    modifiers: Vec<Modifier>,
}

impl ScanoutFormat {
    pub(super) fn current(fourcc: Fourcc, modifiers: &[Modifier]) -> Self {
        Self {
            fourcc,
            modifiers: modifiers.to_vec(),
        }
    }

    /// Smithay intersects the requested modifiers with the plane's in plane order.
    pub(super) fn matches_swapchain(&self, plane: &FormatSet, current: &[Modifier]) -> bool {
        let opaque = get_opaque(self.fourcc).unwrap_or(self.fourcc);
        let mut supported = self.modifiers.iter().filter(|&&modifier| {
            plane.iter().any(|format| {
                format.modifier == modifier && (format.code == self.fourcc || format.code == opaque)
            })
        });
        supported.clone().count() == current.len() && supported.all(|m| current.contains(m))
    }

    /// Smithay exports an opaque framebuffer only if the plane lacks the allocator's code.
    pub(super) fn framebuffer_code(code: Fourcc, plane: &FormatSet) -> Fourcc {
        match get_opaque(code) {
            Some(opaque) if !plane.iter().any(|format| format.code == code) => opaque,
            _ => code,
        }
    }

    /// GBM may pick any supplied modifier, including one with no asynchronous formats.
    pub(super) fn for_async(&self, formats: &FormatSet, code: Fourcc) -> Option<Self> {
        let modifiers: Vec<_> = self
            .modifiers
            .iter()
            .copied()
            .filter(|&modifier| {
                modifier != Modifier::Invalid
                    && formats.contains(&smithay::backend::allocator::Format { code, modifier })
            })
            .collect();
        (!modifiers.is_empty()).then_some(Self {
            fourcc: self.fourcc,
            modifiers,
        })
    }

    pub(super) fn request_preferred(
        &self,
        formats: Option<&FormatSet>,
        mut ask: impl FnMut(&Self) -> Result<(), ScanoutError>,
    ) -> Result<(), ScanoutError> {
        if let Some(preferred) = formats.and_then(|set| self.for_async(set, self.fourcc))
            && &preferred != self
        {
            match ask(&preferred) {
                Err(ScanoutError::Kms(e)) => {
                    tracing::info!(%e, "retrying with ordinary scanout modifiers")
                }
                result => return result,
            }
        }
        self.request(ask)
    }

    /// The buffers of `depth`, with `render`'s modifiers for the depth's opaque fourcc in
    /// `render`'s order. [`ScanoutError::NoRenderFormat`] when `render` has none.
    pub(crate) fn of(depth: ScanoutDepth, render: &FormatSet) -> Result<Self, ScanoutError> {
        let [fourcc, _] = depth.fourccs();
        Self::for_code(fourcc, render)
    }

    /// The buffers of `depth`'s alpha fourcc (`AR24`, `AR30`), used as a fallback when GBM or
    /// the primary plane refuses the opaque fourcc (e.g. NVIDIA GBM refuses `XR30`).
    pub(crate) fn alpha_fallback(depth: ScanoutDepth, render: &FormatSet) -> Option<Self> {
        let [_, alpha] = depth.fourccs();
        Self::for_code(alpha, render).ok()
    }

    pub(super) fn for_code(fourcc: Fourcc, render: &FormatSet) -> Result<Self, ScanoutError> {
        let modifiers: Vec<Modifier> = render
            .iter()
            .filter(|f| f.code == fourcc)
            .map(|f| f.modifier)
            .collect();
        if modifiers.is_empty() {
            return Err(ScanoutError::NoRenderFormat(fourcc));
        }
        Ok(Self { fourcc, modifiers })
    }

    pub(crate) fn fourcc(&self) -> Fourcc {
        self.fourcc
    }

    pub(crate) fn modifiers(&self) -> &[Modifier] {
        &self.modifiers
    }

    /// Asks for these buffers with `ask` (one `DrmCompositor::set_format`), and when KMS
    /// refuses them ([`ScanoutError::Kms`], not a session going away), asks once more
    /// without DG2's clear-color modifier if another one is left. GBM gives every buffer
    /// RC_CCS_CC whenever the list has it, and Smithay's TEST_ONLY commit tests only the
    /// first buffer (P1): without the second ask a refused RC_CCS_CC would refuse the depth.
    /// The second ask is logged at INFO after Smithay's WARN `Mode-setting failed with
    /// buffer format`.
    pub(crate) fn request(
        &self,
        mut ask: impl FnMut(&Self) -> Result<(), ScanoutError>,
    ) -> Result<(), ScanoutError> {
        let refused = match ask(self) {
            Err(e @ ScanoutError::Kms(_)) => e,
            answer => return answer,
        };
        let Some(retry) = self.without_clear_color() else {
            return Err(refused);
        };
        tracing::info!(
            fourcc = %self.fourcc,
            error = %refused,
            "KMS refused the scanout buffers; asking again without the clear-color modifier"
        );
        ask(&retry)
    }

    /// The buffers a configuration prepares in turn while KMS refuses its device TEST
    /// (m5a-plan 4.8, P3.md 7): these, then these without RC_CCS_CC (as
    /// [`request`](Self::request) asks again), then the implicit modifier alone (as the
    /// configurator asks again for a refused head, `ScanoutModifiers::Implicit`). Each is
    /// left out where it has nothing or asks for what the one before asked.
    pub(crate) fn fallbacks(&self) -> Vec<Self> {
        let implicit = self.modifiers.contains(&Modifier::Invalid).then(|| Self {
            fourcc: self.fourcc,
            modifiers: vec![Modifier::Invalid],
        });
        let mut asks = vec![self.clone()];
        for ask in [self.without_clear_color(), implicit].into_iter().flatten() {
            if asks.last() != Some(&ask) {
                asks.push(ask);
            }
        }
        asks
    }

    /// The buffers of these that the primary plane taking `primary` (its IN_FORMATS, as
    /// `card::primary_plane_formats` reads them) scans out, as Smithay's `test_format` keeps
    /// them (`compositor/mod.rs:1476-1500`): the modifiers listed for this fourcc or its
    /// opaque form, and the implicit modifier for any fourcc the plane lists (Smithay adds it
    /// to every one, `drm/mod.rs:279-296`), in these buffers' order. `None` if none is left:
    /// GBM, given the rest, could pick a modifier the plane does not take.
    pub(crate) fn on_primary(&self, primary: &FormatSet) -> Option<Self> {
        let opaque = get_opaque(self.fourcc).unwrap_or(self.fourcc);
        let ours = |code: Fourcc| code == self.fourcc || code == opaque;
        let listed = primary.iter().any(|f| ours(f.code));
        let takes = |modifier: Modifier| {
            (modifier == Modifier::Invalid && listed)
                || primary
                    .iter()
                    .any(|f| ours(f.code) && f.modifier == modifier)
        };
        let modifiers: Vec<Modifier> = self
            .modifiers
            .iter()
            .copied()
            .filter(|&m| takes(m))
            .collect();
        (!modifiers.is_empty()).then_some(Self {
            fourcc: self.fourcc,
            modifiers,
        })
    }

    /// The same buffers without RC_CCS_CC; `None` if they do not have it or have nothing else.
    fn without_clear_color(&self) -> Option<Self> {
        if !self.modifiers.contains(&I915_4_TILED_DG2_RC_CCS_CC) {
            return None;
        }
        let modifiers: Vec<Modifier> = self
            .modifiers
            .iter()
            .copied()
            .filter(|&m| m != I915_4_TILED_DG2_RC_CCS_CC)
            .collect();
        (!modifiers.is_empty()).then_some(Self {
            fourcc: self.fourcc,
            modifiers,
        })
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use std::collections::VecDeque;

    use smithay::backend::allocator::format::FormatSet;
    use smithay::backend::allocator::{Format, Fourcc, Modifier};
    use tracing::Level;

    use super::ScanoutFormat;
    use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC};
    use crate::output::drm::{ScanoutDepth, ScanoutError};
    use crate::testkit::log_capture::capture;

    const RETRY: &str =
        "KMS refused the scanout buffers; asking again without the clear-color modifier";

    fn formats(list: &[(Fourcc, Modifier)]) -> FormatSet {
        list.iter()
            .map(|&(code, modifier)| Format { code, modifier })
            .collect()
    }

    /// XR30 with the four modifiers the A770 renders and scans it out with (P1).
    fn a770_xr30() -> ScanoutFormat {
        let render = formats(&[
            (Fourcc::Xrgb2101010, Modifier::Linear),
            (Fourcc::Xrgb2101010, I915_4_TILED),
            (Fourcc::Xrgb2101010, I915_4_TILED_DG2_RC_CCS),
            (Fourcc::Xrgb2101010, I915_4_TILED_DG2_RC_CCS_CC),
        ]);
        ScanoutFormat::of(ScanoutDepth::Bits10, &render).expect("XR30")
    }

    #[test]
    fn alpha_swapchain_uses_opaque_async_pairs_only_when_smithay_exports_opaque() {
        let alpha = Fourcc::Argb8888;
        let opaque = Fourcc::Xrgb8888;
        let plane = formats(&[(opaque, Modifier::Linear)]);
        let both = formats(&[(alpha, Modifier::Linear), (opaque, Modifier::Linear)]);
        let request = ScanoutFormat::current(alpha, &[Modifier::Linear]);
        let exported = ScanoutFormat::framebuffer_code(alpha, &plane);
        assert_eq!(exported, opaque);
        assert_eq!(request.for_async(&plane, exported).as_ref(), Some(&request));
        let exported = ScanoutFormat::framebuffer_code(alpha, &both);
        assert_eq!(exported, alpha);
        assert_eq!(request.for_async(&plane, exported), None);
    }

    #[test]
    fn live_reselection_compares_the_planes_intersection_regardless_of_order() {
        let all = a770_xr30();
        let plane = formats(&[
            (Fourcc::Xrgb2101010, I915_4_TILED_DG2_RC_CCS),
            (Fourcc::Xrgb2101010, I915_4_TILED),
            (Fourcc::Xrgb8888, I915_4_TILED_DG2_RC_CCS_CC),
        ]);
        let both = [I915_4_TILED, I915_4_TILED_DG2_RC_CCS];
        assert!(all.matches_swapchain(&plane, &both));
        assert!(!all.matches_swapchain(&plane, &both[..1]));
        assert!(!all.matches_swapchain(&plane, all.modifiers()));
    }

    #[test]
    fn async_preference_is_an_explicit_intersection_and_retries_the_ordinary_set() {
        let mut all = a770_xr30();
        all.modifiers.push(Modifier::Invalid);
        let async_formats = formats(&[
            (Fourcc::Xrgb8888, I915_4_TILED_DG2_RC_CCS_CC),
            (Fourcc::Xrgb2101010, I915_4_TILED_DG2_RC_CCS),
            (Fourcc::Xrgb2101010, I915_4_TILED),
            (Fourcc::Xrgb2101010, Modifier::Invalid),
        ]);
        let preferred = all.for_async(&async_formats, all.fourcc()).unwrap();
        assert_eq!(
            preferred.modifiers(),
            &[I915_4_TILED, I915_4_TILED_DG2_RC_CCS]
        );
        assert_eq!(all.for_async(&FormatSet::default(), all.fourcc()), None);
        let mut calls = Vec::new();
        all.request_preferred(Some(&async_formats), |choice| {
            calls.push(choice.clone());
            if choice == &all {
                Ok(())
            } else {
                Err(kms_refusal())
            }
        })
        .unwrap();
        assert_eq!(calls, [preferred.clone(), all.clone()]);
        calls.clear();
        assert!(matches!(
            all.request_preferred(Some(&async_formats), |choice| {
                calls.push(choice.clone());
                Err(ScanoutError::Inactive)
            }),
            Err(ScanoutError::Inactive)
        ));
        assert_eq!(calls, [preferred]);
    }

    fn kms_refusal() -> ScanoutError {
        ScanoutError::Kms("refused".into())
    }

    /// The buffers asked for, in order.
    type Asked = Vec<(Fourcc, Vec<Modifier>)>;

    /// Requests `format`, answering the asks with `answers` in turn: the result, and the
    /// buffers asked for.
    fn requested(
        format: &ScanoutFormat,
        answers: Vec<Result<(), ScanoutError>>,
    ) -> (Result<(), ScanoutError>, Asked) {
        let mut answers = VecDeque::from(answers);
        let mut asked = Vec::new();
        let result = format.request(|f| {
            asked.push((f.fourcc(), f.modifiers().to_vec()));
            answers.pop_front().expect("an answer for each ask")
        });
        assert!(answers.is_empty(), "unused answers: {answers:?}");
        (result, asked)
    }

    #[test]
    fn a_depth_asks_for_the_render_modifiers_of_its_opaque_fourcc() {
        let render = formats(&[
            (Fourcc::Xrgb8888, Modifier::Linear),
            (Fourcc::Xrgb2101010, I915_4_TILED_DG2_RC_CCS_CC),
            (Fourcc::Argb2101010, Modifier::I915_x_tiled),
            (Fourcc::Xrgb2101010, Modifier::Linear),
            (Fourcc::Xbgr2101010, I915_4_TILED_DG2_RC_CCS),
            (Fourcc::Xrgb2101010, I915_4_TILED),
        ]);

        let ten = ScanoutFormat::of(ScanoutDepth::Bits10, &render).expect("XR30");
        let eight = ScanoutFormat::of(ScanoutDepth::Bits8, &render).expect("XR24");

        assert_eq!(ten.fourcc(), Fourcc::Xrgb2101010);
        assert_eq!(
            ten.modifiers(),
            [I915_4_TILED_DG2_RC_CCS_CC, Modifier::Linear, I915_4_TILED],
            "XR30's only, in the render formats' order"
        );
        assert_eq!(eight.fourcc(), Fourcc::Xrgb8888);
        assert_eq!(eight.modifiers(), [Modifier::Linear]);
    }

    /// The alpha fourcc is no substitute: `set_format` asks for the opaque one only.
    #[test]
    fn a_depth_whose_opaque_fourcc_the_renderer_cannot_draw_is_refused() {
        let render = formats(&[
            (Fourcc::Xrgb8888, Modifier::Linear),
            (Fourcc::Argb2101010, Modifier::Linear),
            (Fourcc::Xbgr2101010, Modifier::Linear),
        ]);

        let refused = ScanoutFormat::of(ScanoutDepth::Bits10, &render);

        assert!(
            matches!(
                refused,
                Err(ScanoutError::NoRenderFormat(Fourcc::Xrgb2101010))
            ),
            "{refused:?}"
        );
        assert!(matches!(
            ScanoutFormat::of(ScanoutDepth::Bits8, &FormatSet::default()),
            Err(ScanoutError::NoRenderFormat(Fourcc::Xrgb8888))
        ));
    }

    #[test]
    fn accepted_buffers_are_asked_for_once() {
        let (result, asked) = requested(&a770_xr30(), vec![Ok(())]);

        result.expect("accepted");
        assert_eq!(asked.len(), 1);
    }

    /// GBM gives every buffer RC_CCS_CC whenever the list has it (P1), and Smithay tests only
    /// the first buffer: without the second ask a refused RC_CCS_CC would refuse the depth.
    #[test]
    fn refused_buffers_are_asked_for_once_more_without_the_clear_color_modifier() {
        let format = a770_xr30();
        let all = format.modifiers().to_vec();
        let without_cc = vec![Modifier::Linear, I915_4_TILED, I915_4_TILED_DG2_RC_CCS];

        let ((result, asked), log) =
            capture(|| requested(&format, vec![Err(kms_refusal()), Ok(())]));

        result.expect("the second ask is accepted");
        assert_eq!(
            asked,
            [
                (Fourcc::Xrgb2101010, all.clone()),
                (Fourcc::Xrgb2101010, without_cc.clone())
            ]
        );
        let retries = log.lines(RETRY);
        assert_eq!(retries.len(), 1, "the retry is logged");
        assert_eq!(retries[0].level, Level::INFO);
        assert_eq!(retries[0].field("fourcc"), Some("XR30"));

        let (result, asked) = requested(&format, vec![Err(kms_refusal()), Err(kms_refusal())]);

        assert!(matches!(result, Err(ScanoutError::Kms(_))), "{result:?}");
        assert_eq!(
            asked,
            [
                (Fourcc::Xrgb2101010, all),
                (Fourcc::Xrgb2101010, without_cc)
            ],
            "once more only"
        );
    }

    /// A session going away refuses every ask; buffers without RC_CCS_CC, or with no other
    /// modifier, have nothing else to ask for.
    #[test]
    fn refused_buffers_are_not_asked_for_again_for_a_lost_session_or_without_another_choice() {
        for refusal in [ScanoutError::Inactive, ScanoutError::NotMaster] {
            let ((result, asked), log) = capture(|| requested(&a770_xr30(), vec![Err(refusal)]));
            assert!(
                matches!(
                    result,
                    Err(ScanoutError::Inactive | ScanoutError::NotMaster)
                ),
                "{result:?}"
            );
            assert_eq!(asked.len(), 1);
            assert!(log.lines(RETRY).is_empty());
        }
        for modifiers in [
            vec![I915_4_TILED_DG2_RC_CCS_CC],
            vec![Modifier::Linear, I915_4_TILED_DG2_RC_CCS],
        ] {
            let render = modifiers
                .iter()
                .map(|&modifier| Format {
                    code: Fourcc::Xrgb2101010,
                    modifier,
                })
                .collect();
            let format = ScanoutFormat::of(ScanoutDepth::Bits10, &render).expect("XR30");

            let (result, asked) = requested(&format, vec![Err(kms_refusal())]);

            assert!(matches!(result, Err(ScanoutError::Kms(_))), "{result:?}");
            assert_eq!(asked.len(), 1, "{modifiers:?}");
        }
    }

    /// The A770's XR24 render formats (P1 of M4), the implicit one last.
    fn a770_xr24() -> ScanoutFormat {
        let render = formats(&[
            (Fourcc::Xrgb8888, I915_4_TILED_DG2_RC_CCS_CC),
            (Fourcc::Xrgb8888, I915_4_TILED_DG2_RC_CCS),
            (Fourcc::Xrgb8888, I915_4_TILED),
            (Fourcc::Xrgb8888, Modifier::Linear),
            (Fourcc::Xrgb8888, Modifier::Invalid),
        ]);
        ScanoutFormat::of(ScanoutDepth::Bits8, &render).expect("XR24")
    }

    #[test]
    fn a_configuration_falls_back_without_the_clear_color_then_to_the_implicit_modifier() {
        let asks: Vec<Vec<Modifier>> = a770_xr24()
            .fallbacks()
            .iter()
            .map(|f| f.modifiers().to_vec())
            .collect();

        assert_eq!(
            asks,
            [
                vec![
                    I915_4_TILED_DG2_RC_CCS_CC,
                    I915_4_TILED_DG2_RC_CCS,
                    I915_4_TILED,
                    Modifier::Linear,
                    Modifier::Invalid
                ],
                vec![
                    I915_4_TILED_DG2_RC_CCS,
                    I915_4_TILED,
                    Modifier::Linear,
                    Modifier::Invalid
                ],
                vec![Modifier::Invalid],
            ]
        );
        assert!(
            a770_xr24()
                .fallbacks()
                .iter()
                .all(|f| f.fourcc() == Fourcc::Xrgb8888)
        );
    }

    #[test]
    fn a_configuration_falls_back_only_to_buffers_it_has_not_asked_for() {
        let only = |modifiers: &[Modifier]| {
            let render = modifiers
                .iter()
                .map(|&modifier| Format {
                    code: Fourcc::Xrgb8888,
                    modifier,
                })
                .collect();
            let format = ScanoutFormat::of(ScanoutDepth::Bits8, &render).expect("XR24");
            format
                .fallbacks()
                .iter()
                .map(|f| f.modifiers().to_vec())
                .collect::<Vec<_>>()
        };

        assert_eq!(only(&[Modifier::Invalid]), [vec![Modifier::Invalid]]);
        assert_eq!(
            only(&[I915_4_TILED, Modifier::Linear]),
            [vec![I915_4_TILED, Modifier::Linear]],
            "no RC_CCS_CC and no implicit modifier: nothing else"
        );
        assert_eq!(
            only(&[I915_4_TILED_DG2_RC_CCS_CC]),
            [vec![I915_4_TILED_DG2_RC_CCS_CC]],
            "nothing left without RC_CCS_CC"
        );
    }

    /// P3.md 5: GBM picks from the list it is given; a modifier the primary plane does not
    /// take would leave Smithay's `with_format` no modifier (`NoSupportedPlaneFormat`).
    #[test]
    fn the_primary_plane_keeps_the_modifiers_it_takes_in_the_render_order() {
        let primary = formats(&[
            (Fourcc::Xrgb8888, Modifier::Linear),
            (Fourcc::Xrgb8888, I915_4_TILED),
            (Fourcc::Argb8888, I915_4_TILED_DG2_RC_CCS),
            (Fourcc::Xrgb2101010, I915_4_TILED_DG2_RC_CCS_CC),
        ]);

        let on = a770_xr24()
            .on_primary(&primary)
            .expect("the plane takes some");

        assert_eq!(on.fourcc(), Fourcc::Xrgb8888);
        assert_eq!(
            on.modifiers(),
            [I915_4_TILED, Modifier::Linear, Modifier::Invalid],
            "RC_CCS_CC (XR30's only) and RC_CCS (AR24's only) are not XR24's; the implicit \
             modifier goes with any fourcc the plane lists"
        );
    }

    /// Smithay's `test_format` takes the opaque form's modifiers too (`get_opaque`).
    #[test]
    fn the_primary_plane_may_list_the_fourccs_opaque_form() {
        let render = formats(&[
            (Fourcc::Argb8888, I915_4_TILED),
            (Fourcc::Argb8888, Modifier::Linear),
        ]);
        let argb = ScanoutFormat {
            fourcc: Fourcc::Argb8888,
            modifiers: render.iter().map(|f| f.modifier).collect(),
        };
        let primary = formats(&[(Fourcc::Xrgb8888, I915_4_TILED)]);

        let on = argb.on_primary(&primary).expect("the opaque form's");

        assert_eq!(on.modifiers(), [I915_4_TILED]);
    }

    #[test]
    fn a_primary_plane_that_takes_none_of_the_buffers_leaves_nothing() {
        let primary = formats(&[
            (Fourcc::Xrgb2101010, Modifier::Linear),
            (Fourcc::Xrgb8888, I915_4_TILED_DG2_RC_CCS_CC),
        ]);
        let tiled = ScanoutFormat {
            fourcc: Fourcc::Xrgb8888,
            modifiers: vec![I915_4_TILED, Modifier::Linear],
        };

        assert_eq!(tiled.on_primary(&primary), None);
        assert_eq!(
            tiled.on_primary(&FormatSet::default()),
            None,
            "a plane without formats"
        );
    }

    #[test]
    fn alpha_fallback_returns_argb_with_its_render_modifiers() {
        let render = formats(&[
            (Fourcc::Xrgb2101010, Modifier::Linear),
            (Fourcc::Argb2101010, I915_4_TILED),
        ]);
        let alpha = ScanoutFormat::alpha_fallback(ScanoutDepth::Bits10, &render).expect("AR30");
        assert_eq!(alpha.fourcc(), Fourcc::Argb2101010);
        assert_eq!(alpha.modifiers(), [I915_4_TILED]);
        assert_eq!(
            ScanoutFormat::alpha_fallback(ScanoutDepth::Bits8, &render),
            None
        );
    }
}
