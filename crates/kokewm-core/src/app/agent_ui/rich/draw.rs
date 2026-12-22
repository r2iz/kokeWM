// SPDX-License-Identifier: GPL-3.0-or-later
//! A laid-out surface as scanout items. Whatever cannot be drawn refuses the whole surface:
//! consent is never asked with a part missing.

use std::rc::Rc;

use koke_geom::{OutputFrame, OutputPhysical, Point, Rect};
use koke_ui::{Blend, Fill, Item, Paint, TextAlign, UiRect, UiScene};

use super::Surface;
use super::glyph::Glyph;
use crate::app::agent_ui::Location;
use crate::app::agent_ui::typography::SetLine;
use crate::app::ui::paint::premultiplied;
use crate::elements::effect::{Radii, RoundedArea, SdfShape};
use crate::elements::scanout::ScanoutItem;

type Physical = Rect<f64, OutputPhysical>;

impl Surface {
    /// The layers of `scene`, which is its own, back to front; the items in each back to front.
    pub(super) fn items(
        &self,
        scene: &UiScene,
        frame: OutputFrame,
        lines: &[Rc<SetLine>],
    ) -> Option<Vec<Vec<ScanoutItem>>> {
        let place = Place {
            frame,
            origin: self.origin,
        };
        let mut layers = vec![Vec::new(); self.layers.values().max()? + 1];
        for item in scene.items() {
            let layer = &mut layers[*self.layers.get(&item.node)?];
            if let Paint::Text(text) = &item.paint {
                let line = lines.get(*self.texts.get(&item.node)?)?;
                layer.push(place.text(item, text.align, text.color, line)?);
            } else {
                layer.extend(place.shapes(item)?.into_iter().map(ScanoutItem::Shape));
            }
        }
        layers.retain(|layer| !layer.is_empty());
        Some(layers)
    }
}

struct Place {
    frame: OutputFrame,
    origin: Location,
}

impl Place {
    fn scale(&self) -> f64 {
        self.frame.scale().as_f64()
    }

    /// `rect` on the output, each edge on a whole pixel.
    fn rect(&self, rect: UiRect) -> Option<Physical> {
        let corner = |x: f64, y: f64| {
            let at = Location::new(self.origin.x() + x, self.origin.y() + y);
            self.frame.snap(at).ok()
        };
        let from = corner(rect.left(), rect.top())?;
        let to = corner(rect.right(), rect.bottom())?;
        Rect::from_edges(
            from.x().into(),
            from.y().into(),
            to.x().into(),
            to.y().into(),
        )
        .ok()
    }

    fn shapes(&self, item: &Item) -> Option<Vec<SdfShape>> {
        if !item.is_still() || item.blend != Blend::Normal {
            return None;
        }
        let scale = self.scale();
        let rect = self.rect(item.frame)?;
        let radius =
            (f64::from(item.corner_radius) * scale).min(rect.width().min(rect.height()) / 2.);
        let area = RoundedArea {
            rect,
            radii: Radii([radius; 4]),
        };
        let color = |color| premultiplied(color, item.opacity, item.tint);
        Some(match &item.paint {
            Paint::Fill(Fill::Solid(fill)) => vec![SdfShape::Fill {
                area,
                color: color(*fill),
            }],
            Paint::Border { width, color: line } => vec![SdfShape::Border {
                area,
                width: (f64::from(*width) * scale).round().max(1.),
                color: color(*line),
            }],
            // As the decorations': no spread is used here, so none is drawn.
            Paint::Shadow(shadow) if shadow.spread == 0. => {
                let origin = Point::new(
                    rect.left() + f64::from(shadow.offset_x) * scale,
                    rect.top() + f64::from(shadow.offset_y) * scale,
                );
                vec![SdfShape::Shadow {
                    area: RoundedArea {
                        rect: Rect::new(origin, rect.size()).ok()?,
                        ..area
                    },
                    sigma: (f64::from(shadow.radius) * scale / SdfShape::SHADOW_REACH)
                        .max(SdfShape::MIN_SIGMA),
                    color: color(shadow.color),
                    cutout: Some(area),
                }]
            }
            Paint::Image(key) => {
                let (glyph, ink) = Glyph::of_key(key)?;
                glyph.shapes(rect, color(ink))
            }
            _ => return None,
        })
    }

    fn text(
        &self,
        item: &Item,
        align: TextAlign,
        color: koke_ui::Color,
        line: &SetLine,
    ) -> Option<ScanoutItem> {
        let rect = self.rect(item.frame)?;
        let spare = rect.width() - line.width * self.scale();
        let x = match align {
            TextAlign::Start => 0.,
            TextAlign::Center => spare / 2.,
            TextAlign::End => spare,
        };
        let y = (rect.height() - line.height * self.scale()) / 2.;
        let at = (
            (rect.left() + x).round() as i32,
            (rect.top() + y).round() as i32,
        );
        Some(ScanoutItem::Texture {
            texture: line.texture.clone(),
            at: at.into(),
            tint: premultiplied(color, item.opacity, item.tint),
        })
    }
}
