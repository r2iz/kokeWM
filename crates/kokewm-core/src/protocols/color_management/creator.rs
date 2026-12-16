// SPDX-License-Identifier: GPL-3.0-or-later
//! The parametric creator, `wp_image_description_creator_params_v1` (m5b-tables 2.2–2.4):
//! each request sets one property of the set, checked in m5b-tables 2.1's order (a feature
//! not offered, then a property already set, then a value not offered or out of range);
//! `create` checks the set as koke-color's [`ImageDescription::parametric`] does and makes
//! the description: ready, or failed `unsupported` for a set kokeWM cannot show (primaries
//! that are no gamut). The creator holds a reservation of its client's budget until its
//! `create` (its destructor) or its client's going: the interface has no destroy, and the
//! handler is told of a creator that goes unfinished.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use koke_color::{
    DescriptionError, ImageDescription, Luminances, MasteringLuminance, Nits, ParametricParams,
    PrimariesParam, Tf,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, Resource, WEnum,
};
use smithay::wayland::Dispatch2;
use wayland_protocols::wp::color_management::v1::server::{
    wp_image_description_creator_params_v1::{self, Error, WpImageDescriptionCreatorParamsV1},
    wp_image_description_v1::{Cause, WpImageDescriptionV1},
};

use super::advertisement::Advertisement;
use super::description::{self, ImageDescriptionData, Outcome};
use super::wire::{primaries_of, tf_of};
use super::{ColorManagementHandler, ColorSupport, Reservation};

/// The data of a parametric creator: the set so far.
#[derive(Debug)]
pub(crate) struct ParamsCreator {
    support: ColorSupport,
    params: Mutex<ParametricParams>,
    /// Its `create` came (whatever it made of the set).
    created: AtomicBool,
    _reservation: Reservation,
}

impl ParamsCreator {
    /// A creator with nothing set, offering what `support` allows.
    pub(super) fn new(support: ColorSupport, reservation: Reservation) -> Self {
        Self {
            support,
            params: Mutex::new(ParametricParams::default()),
            created: AtomicBool::new(false),
            _reservation: reservation,
        }
    }
}

/// A protocol error of the creator.
#[derive(Debug, PartialEq)]
struct CreatorError(Error, String);

impl CreatorError {
    fn already_set(property: &str) -> Self {
        Self(Error::AlreadySet, format!("the {property} is already set"))
    }

    fn invalid_luminance(error: DescriptionError) -> Self {
        Self(Error::InvalidLuminance, error.to_string())
    }
}

/// A luminance as the wire gives it (the minimums × 10000).
fn nits(value: u32, scale: f64) -> Nits {
    Nits::new(f64::from(value) / scale).expect("a uint is a finite, positive luminance")
}

/// The xy of `values` (× 1M on the wire): red, green, blue, white.
fn xy(values: [i32; 8]) -> [[f64; 2]; 4] {
    let v = values.map(|v| f64::from(v) / 1e6);
    [[v[0], v[1]], [v[2], v[3]], [v[4], v[5]], [v[6], v[7]]]
}

/// Sets `slot` to `value`, unless it is set: `already_set`.
fn set_once<T>(slot: &mut Option<T>, value: T, property: &str) -> Result<(), CreatorError> {
    if slot.is_some() {
        return Err(CreatorError::already_set(property));
    }
    *slot = Some(value);
    Ok(())
}

/// Applies `request` (not `create`) to `params`, as a creator offered `offers` checks it.
fn apply(
    params: &mut ParametricParams,
    request: wp_image_description_creator_params_v1::Request,
    offers: &Advertisement,
) -> Result<(), CreatorError> {
    use wp_image_description_creator_params_v1::Request;
    match request {
        Request::SetTfNamed { tf } => {
            if params.tf.is_some() {
                return Err(CreatorError::already_set("transfer function"));
            }
            let tf = match tf {
                WEnum::Value(tf) if offers.offers_tf(tf) => tf_of(tf),
                _ => None,
            }
            .ok_or_else(|| {
                CreatorError(
                    Error::InvalidTf,
                    format!("the transfer function {tf:?} is not offered"),
                )
            })?;
            params.tf = Some(tf);
        }
        // kokeWM offers no set_tf_power (m5b-tables 1.2): the exponent is not looked at.
        Request::SetTfPower { .. } => {
            return Err(CreatorError(
                Error::UnsupportedFeature,
                "set_tf_power is not supported".to_owned(),
            ));
        }
        Request::SetPrimariesNamed { primaries } => {
            if params.primaries.is_some() {
                return Err(CreatorError::already_set("primaries"));
            }
            let named = match primaries {
                WEnum::Value(p) if offers.offers_primaries(p) => primaries_of(p),
                _ => None,
            }
            .ok_or_else(|| {
                CreatorError(
                    Error::InvalidPrimariesNamed,
                    format!("the primaries {primaries:?} are not offered"),
                )
            })?;
            params.primaries = Some(PrimariesParam::Named(named));
        }
        Request::SetPrimaries {
            r_x,
            r_y,
            g_x,
            g_y,
            b_x,
            b_y,
            w_x,
            w_y,
        } => {
            let chromaticities = xy([r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y]);
            set_once(
                &mut params.primaries,
                PrimariesParam::Chromaticities(chromaticities),
                "primaries",
            )?;
        }
        // The maximum is checked here once a transfer function other than st2084_pq is set
        // (CP-M5b-2 I3-03), else at `create`, which knows the transfer function (J-2274).
        Request::SetLuminances {
            min_lum,
            max_lum,
            reference_lum,
        } => {
            if params.luminances.is_some() {
                return Err(CreatorError::already_set("luminances"));
            }
            let (min, max) = (nits(min_lum, 1e4), nits(max_lum, 1.0));
            let luminances = Luminances::new(min, max, nits(reference_lum, 1.0))
                .map_err(CreatorError::invalid_luminance)?;
            if params.tf.is_some_and(|tf| tf != Tf::St2084Pq) && max <= min {
                return Err(CreatorError::invalid_luminance(
                    DescriptionError::LuminanceRange {
                        min: min.get(),
                        max: max.get(),
                    },
                ));
            }
            params.luminances = Some(luminances);
        }
        Request::SetMasteringDisplayPrimaries {
            r_x,
            r_y,
            g_x,
            g_y,
            b_x,
            b_y,
            w_x,
            w_y,
        } => set_once(
            &mut params.mastering_primaries,
            xy([r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y]),
            "mastering display primaries",
        )?,
        Request::SetMasteringLuminance { min_lum, max_lum } => {
            if params.mastering_luminance.is_some() {
                return Err(CreatorError::already_set("mastering luminance"));
            }
            let range = MasteringLuminance::new(nits(min_lum, 1e4), nits(max_lum, 1.0))
                .map_err(CreatorError::invalid_luminance)?;
            params.mastering_luminance = Some(range);
        }
        // A later value replaces an earlier one (J-2275).
        Request::SetMaxCll { max_cll } => params.max_cll = Some(nits(max_cll, 1.0)),
        Request::SetMaxFall { max_fall } => params.max_fall = Some(nits(max_fall, 1.0)),
        Request::Create { .. } => unreachable!("create is handled by the creator"),
        _ => unreachable!("wp_image_description_creator_params_v1 has no other request"),
    }
    Ok(())
}

/// What `create` makes of `params`, checked as a creator of `version` checks it (version 1
/// also checks the light levels against the mastering range: CM:1100-1106): a description,
/// or `failed(unsupported)` for a set kokeWM cannot show, or a protocol error. Mastering
/// display primaries that are no gamut are read as unset (metadata; m5b-tables 2.4's 4),
/// told at DEBUG.
fn finish(
    params: ParametricParams,
    version: u32,
) -> Result<Result<ImageDescription, DescriptionError>, CreatorError> {
    let checked = ImageDescription::parametric(ParametricParams {
        light_levels_within_mastering: version == 1,
        ..params
    });
    match checked {
        Ok(description) => {
            if let Some(primaries) = params.mastering_primaries
                && description.mastering_primaries().is_none()
            {
                tracing::debug!(
                    ?primaries,
                    "a description's mastering display primaries are no gamut: read as unset"
                );
            }
            Ok(Ok(description))
        }
        Err(error @ (DescriptionError::NoTransferFunction | DescriptionError::NoPrimaries)) => {
            Err(CreatorError(Error::IncompleteSet, error.to_string()))
        }
        Err(error @ DescriptionError::Primaries(_)) => Ok(Err(error)),
        Err(error) => Err(CreatorError::invalid_luminance(error)),
    }
}

impl<D> Dispatch2<WpImageDescriptionCreatorParamsV1, D> for ParamsCreator
where
    D: ColorManagementHandler + Dispatch<WpImageDescriptionV1, ImageDescriptionData<D::Record>>,
{
    fn request(
        &self,
        state: &mut D,
        client: &Client,
        resource: &WpImageDescriptionCreatorParamsV1,
        request: wp_image_description_creator_params_v1::Request,
        handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        let mut params = self.params.lock().unwrap_or_else(PoisonError::into_inner);
        if let wp_image_description_creator_params_v1::Request::Create { image_description } =
            request
        {
            self.created.store(true, Ordering::Relaxed);
            let made = match finish(*params, resource.version()) {
                Ok(made) => made,
                Err(CreatorError(error, message)) => {
                    resource.post_error(error, message);
                    return;
                }
            };
            drop(params);
            description::make(
                state,
                client,
                handle,
                data_init,
                image_description,
                |state| match made {
                    Ok(description) => Outcome::record(state, client, description, false),
                    Err(refused) => Outcome::Failed(Cause::Unsupported, refused.to_string()),
                },
            );
            return;
        }
        let offers = Advertisement::new(self.support, resource.version());
        if let Err(CreatorError(error, message)) = apply(&mut params, request, &offers) {
            resource.post_error(error, message);
        }
    }

    /// A creator goes with its `create` or, unfinished, with its client.
    fn destroyed(
        &self,
        state: &mut D,
        client: ClientId,
        _resource: &WpImageDescriptionCreatorParamsV1,
    ) {
        if !self.created.load(Ordering::Relaxed) {
            let set = *self.params.lock().unwrap_or_else(PoisonError::into_inner);
            state.creator_left_unfinished(&client, &set);
        }
    }
}

#[cfg(test)]
mod tests {
    use wayland_protocols::wp::color_management::v1::server::wp_color_manager_v1::{
        Primaries, TransferFunction,
    };
    use wayland_protocols::wp::color_management::v1::server::wp_image_description_creator_params_v1::Request;

    use super::*;

    const SUPPORT: ColorSupport = ColorSupport {
        windows_scrgb: true,
        extended_target_volume: false,
    };

    fn applied(version: u32, requests: Vec<Request>) -> Result<ParametricParams, CreatorError> {
        let offers = Advertisement::new(SUPPORT, version);
        let mut params = ParametricParams::default();
        for request in requests {
            apply(&mut params, request, &offers)?;
        }
        Ok(params)
    }

    /// The wire's numbers become koke-color's values: xy and luminances unscaled, the
    /// minimums from ten-thousandths.
    #[test]
    fn the_wires_numbers_are_unscaled() {
        let params = applied(
            2,
            vec![
                Request::SetTfNamed {
                    tf: WEnum::Value(TransferFunction::St2084Pq),
                },
                Request::SetPrimaries {
                    r_x: 708_000,
                    r_y: 292_000,
                    g_x: 170_000,
                    g_y: 797_000,
                    b_x: 131_000,
                    b_y: 46_000,
                    w_x: 312_700,
                    w_y: 329_000,
                },
                Request::SetLuminances {
                    min_lum: 50,
                    max_lum: 1000,
                    reference_lum: 203,
                },
                Request::SetMaxCll { max_cll: 800 },
            ],
        )
        .expect("a set");
        let description = finish(params, 2).expect("no error").expect("a description");
        let luminance = description.luminance();
        assert_eq!(luminance.black().get(), 0.005);
        assert_eq!(luminance.reference_white().get(), 203.0);
        assert_eq!(description.primaries().green(), [0.17, 0.797]);
        assert_eq!(description.max_cll().map(Nits::get), Some(800.0));
    }

    /// m5b-tables 2.1's order: a property already set is `already_set` before its value is
    /// looked at.
    #[test]
    fn already_set_comes_before_the_value() {
        let error = applied(
            1,
            vec![
                Request::SetPrimariesNamed {
                    primaries: WEnum::Value(Primaries::Srgb),
                },
                Request::SetPrimariesNamed {
                    primaries: WEnum::Unknown(99),
                },
            ],
        )
        .expect_err("an error");
        assert_eq!(error.0, Error::AlreadySet);
    }

    /// m5b-tables 2.4's 4: mastering display primaries that are no gamut (here all three at
    /// one point) are read as unset, which a DEBUG line tells of for each description so
    /// made; primaries that are a gamut are kept, and nothing is told.
    #[test]
    fn mastering_primaries_that_are_no_gamut_are_unset_and_told_at_debug() {
        use crate::testkit::log_capture::capture;

        let mastered = |[r_x, r_y, g_x, g_y, b_x, b_y]: [i32; 6]| {
            applied(
                2,
                vec![
                    Request::SetTfNamed {
                        tf: WEnum::Value(TransferFunction::St2084Pq),
                    },
                    Request::SetPrimariesNamed {
                        primaries: WEnum::Value(Primaries::Bt2020),
                    },
                    Request::SetMasteringDisplayPrimaries {
                        r_x,
                        r_y,
                        g_x,
                        g_y,
                        b_x,
                        b_y,
                        w_x: 312_700,
                        w_y: 329_000,
                    },
                ],
            )
            .expect("a set")
        };
        let told = |log: &crate::testkit::log_capture::CapturedLog| {
            log.at_or_above(tracing::Level::DEBUG)
                .iter()
                .filter(|e| e.message.contains("mastering display primaries"))
                .count()
        };
        let degenerate = mastered([640_000, 330_000, 640_000, 330_000, 640_000, 330_000]);
        let (made, log) = capture(|| finish(degenerate, 2));
        let description = made.expect("no error").expect("a description");
        assert_eq!(description.mastering_primaries(), None, "read as unset");
        assert_eq!(told(&log), 1, "{log:?}");

        let p3 = mastered([680_000, 320_000, 265_000, 690_000, 150_000, 60_000]);
        let (made, log) = capture(|| finish(p3, 2));
        let description = made.expect("no error").expect("a description");
        assert!(description.mastering_primaries().is_some(), "kept");
        assert_eq!(told(&log), 0, "{log:?}");
    }
}
