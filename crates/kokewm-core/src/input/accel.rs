// SPDX-License-Identifier: GPL-3.0-or-later
//! How the motion of a pointing device is accelerated (ADR-049): by one of libinput's rules, or
//! by curves the configuration draws.

/// How pointer motion is accelerated.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub(crate) enum AccelProfile {
    /// The faster the device moves, the farther the pointer goes.
    #[default]
    Adaptive,
    /// One factor for every speed.
    Flat,
    /// The pointer's speed for each speed of the device, for its resolution and the screen's.
    /// `accel_speed` changes nothing.
    Custom(AccelCurves),
}

/// The curves of [`AccelProfile::Custom`].
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(crate) struct AccelCurves {
    /// For moving the pointer.
    pub(crate) motion: AccelCurve,
    /// For scrolling. By default it is not accelerated.
    pub(crate) scroll: Option<AccelCurve>,
}

/// A speed for each speed of the device, in its units per millisecond: the first point for a
/// device at rest, each of the others for one `step` more. Between two points, and past the
/// last, it goes on in a straight line.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(crate) struct AccelCurve {
    #[cfg_attr(test, schemars(extend("exclusiveMinimum" = 0, "maximum" = AccelCurve::MOST)))]
    pub(crate) step: f64,
    #[cfg_attr(test, schemars(length(min = 2, max = 64)))]
    #[cfg_attr(test, schemars(inner(range(min = 0.0, max = AccelCurve::MOST))))]
    pub(crate) points: Vec<f64>,
}

impl AccelCurve {
    /// The highest step and point libinput takes.
    const MOST: f64 = 10_000.0;

    /// What libinput would refuse in it.
    fn mistake(&self) -> Option<&'static str> {
        if !(self.step > 0.0 && self.step <= Self::MOST) {
            return Some("expected a step above 0, of at most 10000");
        }
        if !(2..=64).contains(&self.points.len()) {
            return Some("expected 2 to 64 points");
        }
        let sound = |point| (0.0..=Self::MOST).contains(point);
        (!self.points.iter().all(sound)).then_some("expected points from 0 to 10000")
    }
}

impl AccelProfile {
    /// What libinput would refuse in it, and in which curve.
    pub(crate) fn mistake(&self) -> Option<(&'static str, &'static str)> {
        let Self::Custom(AccelCurves { motion, scroll }) = self else {
            return None;
        };
        let named = |name, curve: &AccelCurve| Some((name, curve.mistake()?));
        named("motion", motion).or_else(|| named("scroll", scroll.as_ref()?))
    }
}

#[cfg(test)]
mod tests {
    use super::{AccelCurve, AccelCurves, AccelProfile};

    fn curve(step: f64, points: &[f64]) -> AccelCurve {
        AccelCurve {
            step,
            points: points.to_vec(),
        }
    }

    #[test]
    fn a_curve_is_what_libinput_takes() {
        for (curve, sound) in [
            (curve(0.5, &[0.0, 1.0]), true),
            (curve(10_000.0, &[10_000.0; 64]), true),
            (curve(0.0, &[0.0, 1.0]), false),
            (curve(-1.0, &[0.0, 1.0]), false),
            (curve(10_001.0, &[0.0, 1.0]), false),
            (curve(f64::NAN, &[0.0, 1.0]), false),
            (curve(1.0, &[]), false),
            (curve(1.0, &[1.0]), false),
            (curve(1.0, &[1.0; 65]), false),
            (curve(1.0, &[0.0, -0.1]), false),
            (curve(1.0, &[0.0, 10_001.0]), false),
            (curve(1.0, &[0.0, f64::NAN]), false),
        ] {
            assert_eq!(curve.mistake().is_none(), sound, "{curve:?}");
        }
    }

    #[test]
    fn a_mistake_names_its_curve() {
        let (sound, flawed) = (curve(1.0, &[0.0, 1.0]), curve(0.0, &[0.0, 1.0]));
        let named = |motion: &AccelCurve, scroll: Option<&AccelCurve>| {
            let curves = AccelCurves {
                motion: motion.clone(),
                scroll: scroll.cloned(),
            };
            AccelProfile::Custom(curves).mistake().map(|(name, _)| name)
        };
        assert_eq!(named(&sound, None), None);
        assert_eq!(named(&sound, Some(&sound)), None);
        assert_eq!(named(&flawed, Some(&flawed)), Some("motion"));
        assert_eq!(named(&sound, Some(&flawed)), Some("scroll"));
        assert_eq!(AccelProfile::Flat.mistake(), None);
    }
}
