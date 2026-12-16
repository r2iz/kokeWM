// SPDX-License-Identifier: GPL-3.0-or-later
//! A look's animatable values by property (m6-plan 4.3a, the implicit animations: only
//! `UiProperty`'s properties move; a text's font, an enum, an image's key, a gradient's stop
//! count or a shadow count change at once), as the numbers `koke_ui::animate` moves.
//!
//! | Channel | Numbers | Moves between looks of |
//! |---|---|---|
//! | fill | a solid color, or each stop's color | the same kind (no fill is a transparent solid); a gradient of the same shape and stop offsets |
//! | border | its width and color | any |
//! | color, opacity, corner radius | the value | any |
//! | shadows | each shadow's color, radius, offsets and spread | the same count and blends |
//! | text shadows | each text shadow's color and offsets (its radius and spread are the target's at once: a new mask; m8-plan 3.1) | the same count and blends |
//! | offset, scale, rotation (the transform) | the value | any |
//! | backdrop | its blur radius, saturation and tint | the same `under_client` (no backdrop is a clear one) |

use koke_ui::animate::{Precision, Values};
use koke_ui::limits::MAX_TEXT_SHADOW_OFFSET;
use koke_ui::{
    Backdrop, Blend, Color, Fill, Gradient, GradientShape, Look, Property, Shadow, Stop,
    TextShadow, Vec2,
};

/// The numbers a channel moves (the most: four shadows of eight, eight stops of four).
pub(super) type Numbers = Values<32>;

/// A property's part of a look that moves as one.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Channel {
    Fill,
    Border,
    Color,
    Opacity,
    Corner,
    Shadows,
    Offset,
    Scale,
    Rotation,
    Backdrop,
    TextShadows,
}

/// What a channel's numbers are of: two looks move between each other only when equal.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Shape {
    /// One value, a pair, a color: always.
    Plain,
    /// A gradient of this shape and these stop offsets.
    Gradient(Option<GradientShape>, Vec<f32>),
    /// Shadows (or text shadows) of these blends.
    Shadows(Vec<Option<Blend>>),
    /// A backdrop of this `under_client`.
    Backdrop(Option<bool>),
}

impl Channel {
    /// Every channel.
    pub(super) const ALL: [Channel; 11] = [
        Channel::Fill,
        Channel::Border,
        Channel::Color,
        Channel::Opacity,
        Channel::Corner,
        Channel::Shadows,
        Channel::Offset,
        Channel::Scale,
        Channel::Rotation,
        Channel::Backdrop,
        Channel::TextShadows,
    ];

    /// The property whose animation moves it.
    pub(super) fn property(self) -> Property {
        match self {
            Channel::Fill => Property::Fill,
            Channel::Border => Property::Border,
            Channel::Color => Property::Color,
            Channel::Opacity => Property::Opacity,
            Channel::Corner => Property::CornerRadius,
            Channel::Shadows => Property::Shadows,
            Channel::Offset | Channel::Scale | Channel::Rotation => Property::Transform,
            Channel::Backdrop => Property::Backdrop,
            Channel::TextShadows => Property::TextShadows,
        }
    }

    /// How near its springs land (the finest of its numbers' where they mix).
    pub(super) fn precision(self) -> Precision {
        match self {
            Channel::Corner | Channel::Offset => Precision::Px,
            Channel::Scale => Precision::Scale,
            Channel::Rotation => Precision::Degrees,
            _ => Precision::Fraction,
        }
    }

    /// Its shape and numbers in `look`; `None`: not movable now (an image fill).
    pub(super) fn read(self, look: &Look) -> Option<(Shape, Numbers)> {
        let mut n = [0.0; 32];
        let shape = match self {
            Channel::Fill => match &look.fill {
                None => Shape::Plain,
                Some(Fill::Solid(c)) => {
                    put_color(&mut n, 0, *c);
                    Shape::Plain
                }
                Some(Fill::Gradient(g)) => {
                    for (i, stop) in g.stops.iter().take(8).enumerate() {
                        put_color(&mut n, 4 * i, stop.color);
                    }
                    Shape::Gradient(g.shape, g.stops.iter().map(|s| s.offset).collect())
                }
                Some(Fill::Image(_) | Fill::Shader(_)) => return None,
            },
            Channel::Border => {
                n[0] = f64::from(look.border_width);
                put_color(&mut n, 1, look.border_color);
                Shape::Plain
            }
            Channel::Color => {
                put_color(&mut n, 0, look.color);
                Shape::Plain
            }
            Channel::Opacity => {
                n[0] = f64::from(look.opacity);
                Shape::Plain
            }
            Channel::Corner => {
                n[0] = f64::from(look.corner_radius);
                Shape::Plain
            }
            Channel::Shadows => {
                for (i, s) in look.shadows.iter().take(4).enumerate() {
                    let at = 8 * i;
                    put_color(&mut n, at, s.color);
                    n[at + 4] = f64::from(s.radius);
                    n[at + 5] = f64::from(s.offset_x);
                    n[at + 6] = f64::from(s.offset_y);
                    n[at + 7] = f64::from(s.spread);
                }
                Shape::Shadows(look.shadows.iter().map(|s| s.blend).collect())
            }
            Channel::TextShadows => {
                for (i, s) in look.text_shadows.iter().take(4).enumerate() {
                    let at = 6 * i;
                    put_color(&mut n, at, s.color);
                    n[at + 4] = f64::from(s.offset_x);
                    n[at + 5] = f64::from(s.offset_y);
                }
                Shape::Shadows(look.text_shadows.iter().map(|s| s.blend).collect())
            }
            Channel::Offset => {
                n[0] = f64::from(look.offset.x);
                n[1] = f64::from(look.offset.y);
                Shape::Plain
            }
            Channel::Scale => {
                n[0] = f64::from(look.scale.x);
                n[1] = f64::from(look.scale.y);
                Shape::Plain
            }
            Channel::Rotation => {
                n[0] = f64::from(look.rotation);
                Shape::Plain
            }
            Channel::Backdrop => match look.backdrop {
                None => {
                    n[1] = 1.0;
                    Shape::Backdrop(None)
                }
                Some(b) => {
                    n[0] = f64::from(b.blur_radius);
                    n[1] = f64::from(b.saturation.unwrap_or(1.0));
                    put_color(&mut n, 2, b.tint);
                    Shape::Backdrop(b.under_client)
                }
            },
        };
        Some((shape, Values(n)))
    }

    /// `look` with this channel's numbers `n` (read from a look of the same shape), each
    /// clamped to its property's range (J-4173).
    pub(super) fn write(self, look: &mut Look, n: Numbers) {
        let n = n.0;
        match self {
            Channel::Fill => match &mut look.fill {
                None | Some(Fill::Solid(_)) => look.fill = Some(Fill::Solid(color_at(&n, 0))),
                Some(Fill::Gradient(Gradient { stops, .. })) => {
                    for (i, stop) in stops.iter_mut().take(8).enumerate() {
                        *stop = Stop {
                            color: color_at(&n, 4 * i),
                            ..*stop
                        };
                    }
                }
                Some(Fill::Image(_) | Fill::Shader(_)) => {}
            },
            Channel::Border => {
                look.border_width = within(n[0], 0.0, 1024.0);
                look.border_color = color_at(&n, 1);
            }
            Channel::Color => look.color = color_at(&n, 0),
            Channel::Opacity => look.opacity = within(n[0], 0.0, 1.0),
            Channel::Corner => look.corner_radius = within(n[0], 0.0, 1024.0),
            Channel::Shadows => {
                for (i, s) in look.shadows.iter_mut().take(4).enumerate() {
                    let at = 8 * i;
                    *s = Shadow {
                        color: color_at(&n, at),
                        radius: within(n[at + 4], 0.0, 256.0),
                        offset_x: within(n[at + 5], -256.0, 256.0),
                        offset_y: within(n[at + 6], -256.0, 256.0),
                        spread: within(n[at + 7], 0.0, 256.0),
                        ..*s
                    };
                }
            }
            Channel::Offset => {
                look.offset = Vec2 {
                    x: within(n[0], -256.0, 256.0),
                    y: within(n[1], -256.0, 256.0),
                }
            }
            Channel::Scale => {
                look.scale = Vec2 {
                    x: within(n[0], 0.0, 4.0),
                    y: within(n[1], 0.0, 4.0),
                }
            }
            Channel::Rotation => look.rotation = within(n[0], -3600.0, 3600.0),
            Channel::TextShadows => {
                let far = f64::from(MAX_TEXT_SHADOW_OFFSET);
                for (i, s) in look.text_shadows.iter_mut().take(4).enumerate() {
                    let at = 6 * i;
                    *s = TextShadow {
                        color: color_at(&n, at),
                        offset_x: within(n[at + 4], -far, far),
                        offset_y: within(n[at + 5], -far, far),
                        ..*s
                    };
                }
            }
            Channel::Backdrop => {
                let under_client = look.backdrop.and_then(|b| b.under_client);
                look.backdrop = Some(Backdrop {
                    blur_radius: within(n[0], 0.0, 64.0),
                    saturation: Some(within(n[1], 0.0, 2.0)),
                    tint: color_at(&n, 2),
                    under_client,
                });
            }
        }
    }
}

/// Every value of `look` within its property's range (an animator's look is drawn clamped:
/// a spring's or a curve's overshoot, J-4173).
pub(super) fn clamp(look: &mut Look) {
    for channel in [
        Channel::Border,
        Channel::Opacity,
        Channel::Corner,
        Channel::Shadows,
        Channel::Offset,
        Channel::Scale,
        Channel::Rotation,
        Channel::TextShadows,
    ] {
        if let Some((_, n)) = channel.read(look) {
            channel.write(look, n);
        }
    }
    if let Some(b) = &mut look.backdrop {
        b.blur_radius = within(f64::from(b.blur_radius), 0.0, 64.0);
        b.saturation = b.saturation.map(|s| within(f64::from(s), 0.0, 2.0));
    }
}

/// `look`'s colors of `channel` mixed toward `to` by `amount` (`0..=1`; a binding's mix).
pub(super) fn mix(look: &mut Look, channel: Channel, to: Color, amount: f64) {
    let amount = if amount.is_nan() {
        0.0
    } else {
        amount.clamp(0.0, 1.0)
    };
    let toward = |c: Color| {
        let (a, b) = (Values::of_color(c), Values::of_color(to));
        Values(std::array::from_fn(|i| a.0[i] + (b.0[i] - a.0[i]) * amount)).color()
    };
    match channel {
        Channel::Fill => match &mut look.fill {
            None => look.fill = Some(Fill::Solid(toward(Color::TRANSPARENT))),
            Some(Fill::Solid(c)) => *c = toward(*c),
            Some(Fill::Gradient(g)) => {
                for stop in &mut g.stops {
                    stop.color = toward(stop.color);
                }
            }
            Some(Fill::Image(_) | Fill::Shader(_)) => {}
        },
        Channel::Color => look.color = toward(look.color),
        Channel::Shadows => {
            for s in &mut look.shadows {
                s.color = toward(s.color);
            }
        }
        Channel::TextShadows => {
            for s in &mut look.text_shadows {
                s.color = toward(s.color);
            }
        }
        _ => {}
    }
}

fn put_color(n: &mut [f64; 32], at: usize, color: Color) {
    n[at..at + 4].copy_from_slice(&Values::of_color(color).0);
}

fn color_at(n: &[f64; 32], at: usize) -> Color {
    Values([n[at], n[at + 1], n[at + 2], n[at + 3]]).color()
}

/// `v` in `lo..=hi`, as `f32`; one that is not a number is `lo`.
fn within(v: f64, lo: f64, hi: f64) -> f32 {
    if v.is_nan() {
        lo as f32
    } else {
        v.clamp(lo, hi) as f32
    }
}
