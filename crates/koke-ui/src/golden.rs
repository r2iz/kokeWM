// SPDX-License-Identifier: GPL-3.0-or-later
//! The text form of a window's decoration (m6-plan 3.49; ADR-031 decision 29): the tests'
//! goldens (`tests/golden/*.txt`) and `kokectl debug ui` print the same.
//!
//! Four sections: `layout` (the window, its insets, the decorated and the client boxes),
//! `nodes` (one line a node in walk order, indented by depth: id, content, role, presence,
//! box, the resolved style's keys that are not 4.3a's defaults, a text's run), `hits` (one
//! line a hit region, [`HitTable::describe`]) and `scene` (the client clip if rounded,
//! then one line an item: node, part, paint, box, radius, opacity, tint, blend, transform
//! when it is not the identity).
//! Numbers are logical px with at most two decimals. A title is printed as its length only
//! (m3-plan 3.51: titles stay out of logs and records).

use crate::hit::HitTable;
use crate::layout::{Layout, UiRect};
use crate::node::{Content, Edges, Text};
use crate::resolve::Selection;
use crate::resolved::Resolved;
use crate::scene::{Item, Paint, Part, UiScene};
use crate::state::WindowFacts;
use crate::style::{Color, Fill, FontFamily, GradientShape, Length, Sides, Vec2};
use crate::tree::Tree;

/// The text form of one window's decoration (the format of [`crate::golden`]).
pub fn describe(
    tree: &Tree,
    selection: &Selection,
    layout: &Layout,
    hits: &HitTable,
    scene: &UiScene,
    facts: &WindowFacts<'_>,
) -> String {
    let mut out = String::from("# layout\n");
    let w = layout.window();
    let i = layout.insets();
    out += &format!(
        "window {}x{} combination {} insets {} {} {} {}\nouter {}\nclient {}\n",
        w.width,
        w.height,
        selection.combination().0,
        i.top,
        i.right,
        i.bottom,
        i.left,
        frame(layout.outer()),
        frame(layout.client())
    );
    out += "# nodes\n";
    for visit in tree.walk() {
        let node = visit.node;
        let Some(selected) = selection.at(visit.index) else {
            continue;
        };
        let mut line = "  ".repeat(visit.depth - 1);
        line += &format!("{} {}", node.id.0, content(&node.content, facts));
        if let Some(role) = node.role {
            line += &format!(" role={role:?}");
        }
        if !selected.present {
            out += &(line + " absent\n");
            continue;
        }
        if let Some(laid) = layout.get(node.id) {
            line += &format!(" {}", frame(laid.frame));
            if let Some(text) = laid.text {
                line += &format!(
                    " run={}x{}^{}",
                    num(f64::from(text.width)),
                    num(f64::from(text.height)),
                    num(f64::from(text.baseline))
                );
            }
        }
        for key in style_keys(selected.style) {
            line += " ";
            line += &key;
        }
        out += &line;
        out += "\n";
    }
    out += "# hits\n";
    out += &hits.describe();
    out += "# scene\n";
    let (clip, corners) = scene.client_clip();
    if corners != [0.0; 4] {
        out += &format!(
            "client clip {} radii {}\n",
            frame(clip),
            radii(corners.map(f64::from))
        );
    }
    for item in scene.items() {
        out += &scene_item(item);
        out += "\n";
    }
    out
}

pub(crate) fn radii(radii: [f64; 4]) -> String {
    let [tl, tr, br, bl] = radii.map(num);
    format!("[{tl},{tr},{br},{bl}]")
}

fn content(content: &Content, facts: &WindowFacts<'_>) -> String {
    match content {
        Content::Box => "box".into(),
        Content::Text(Text::Literal(s)) => format!("text={s:?}"),
        Content::Text(Text::WindowTitle) => format!("title({} bytes)", facts.title().len()),
        Content::Text(Text::WindowAppId) => format!("app-id={:?}", facts.app_id),
        Content::Image(key) => format!("image({} bytes)", key.len()),
        Content::WindowAppIcon => "window-app-icon".into(),
        Content::ClientArea => "client-area".into(),
        Content::Icon(icon) => format!("icon={icon:?}"),
    }
}

fn scene_item(item: &Item) -> String {
    let part = match item.part {
        Part::Shadow(i) => format!("shadow{i}"),
        Part::Backdrop => "backdrop".into(),
        Part::Fill => "fill".into(),
        Part::Border => "border".into(),
        Part::TextShadow(i) => format!("text-shadow{i}"),
        Part::Content => "content".into(),
    };
    let paint = match &item.paint {
        Paint::Shadow(s) => format!(
            "{} r{} at {},{} spread {}",
            color(s.color),
            num(f64::from(s.radius)),
            num(f64::from(s.offset_x)),
            num(f64::from(s.offset_y)),
            num(f64::from(s.spread))
        ),
        Paint::Backdrop(b) => format!(
            "blur {} saturation {} tint {}",
            num(f64::from(b.blur_radius)),
            num(f64::from(b.saturation.unwrap_or(1.0))),
            color(b.tint)
        ),
        Paint::Fill(f) => fill(f),
        Paint::Border { width, color: c } => format!("{} {}", num(f64::from(*width)), color(*c)),
        Paint::TextShadow { shadow: s, text: t } => format!(
            "{} r{} at {},{} spread {} of text({} bytes)",
            color(s.color),
            num(f64::from(s.radius)),
            num(f64::from(s.offset_x)),
            num(f64::from(s.offset_y)),
            num(f64::from(s.spread)),
            t.text.len()
        ),
        Paint::Text(t) => format!(
            "text({} bytes) {} {} {} {:?} {:?}",
            t.text.len(),
            family(&t.family),
            num(f64::from(t.size)),
            color(t.color),
            t.align,
            t.overflow
        ),
        Paint::Image(key) => format!("image({} bytes)", key.len()),
        Paint::WindowAppIcon => "window-app-icon".into(),
        Paint::Icon { icon, color: c } => format!("{icon:?} {}", color(*c)),
    };
    let mut line = format!(
        "{} {part} {paint} {} r{}",
        item.node.0,
        frame(item.frame),
        num(f64::from(item.corner_radius))
    );
    if item.opacity != 1.0 {
        line += &format!(" opacity {}", num(f64::from(item.opacity)));
    }
    if item.tint != Color::WHITE {
        line += &format!(" tint {}", color(item.tint));
    }
    if item.blend != Default::default() {
        line += &format!(" blend {:?}", item.blend);
    }
    if !item.is_still() {
        let [[a, b, tx], [c, d, ty]] = item.transform;
        line += &format!(
            " transform [{} {} {}; {} {} {}]",
            num(a),
            num(b),
            num(tx),
            num(c),
            num(d),
            num(ty)
        );
    }
    line
}

/// The keys of `style` that are not 4.3a's defaults (the text fields: not the root's
/// defaults, which every text inherits).
fn style_keys(style: &Resolved) -> Vec<String> {
    let d = Resolved::default();
    let mut keys = Vec::new();
    let mut key = |name: &str, differs: bool, value: String| {
        if differs {
            keys.push(format!("{name}={value}"));
        }
    };
    key(
        "direction",
        style.direction != d.direction,
        format!("{:?}", style.direction),
    );
    key(
        "align",
        style.align_items != d.align_items,
        format!("{:?}", style.align_items),
    );
    key(
        "justify",
        style.justify_content != d.justify_content,
        format!("{:?}", style.justify_content),
    );
    key("gap", style.gap != d.gap, num(f64::from(style.gap)));
    key("padding", style.padding != d.padding, sides(style.padding));
    key("margin", style.margin != d.margin, sides(style.margin));
    key("width", style.width != d.width, length(style.width));
    key("height", style.height != d.height, length(style.height));
    key(
        "min-width",
        style.min_width != d.min_width,
        length(style.min_width),
    );
    key(
        "min-height",
        style.min_height != d.min_height,
        length(style.min_height),
    );
    key(
        "max-width",
        style.max_width != d.max_width,
        length(style.max_width),
    );
    key(
        "max-height",
        style.max_height != d.max_height,
        length(style.max_height),
    );
    key("grow", style.grow != d.grow, num(f64::from(style.grow)));
    key(
        "shrink",
        style.shrink != d.shrink,
        num(f64::from(style.shrink)),
    );
    key(
        "border",
        style.border_width != d.border_width || style.border_color != d.border_color,
        format!(
            "{} {}",
            num(f64::from(style.border_width)),
            color(style.border_color)
        ),
    );
    key(
        "radius",
        style.corner_radius != d.corner_radius,
        num(f64::from(style.corner_radius)),
    );
    key(
        "opacity",
        style.opacity != d.opacity,
        num(f64::from(style.opacity)),
    );
    key(
        "font",
        style.font_family != d.font_family,
        family(&style.font_family),
    );
    key(
        "size",
        style.font_size != d.font_size,
        num(f64::from(style.font_size)),
    );
    key(
        "weight",
        style.font_weight != d.font_weight,
        style.font_weight.to_string(),
    );
    key("color", style.color != d.color, color(style.color));
    key(
        "text-align",
        style.text_align != d.text_align,
        format!("{:?}", style.text_align),
    );
    key(
        "overflow",
        style.overflow != d.overflow,
        format!("{:?}", style.overflow),
    );
    key("offset", style.offset != d.offset, vec2(style.offset));
    key("scale", style.scale != d.scale, vec2(style.scale));
    key(
        "rotation",
        style.rotation != d.rotation,
        num(f64::from(style.rotation)),
    );
    key(
        "origin",
        style.origin != d.origin,
        format!(
            "{},{}",
            num(f64::from(style.origin.x)),
            num(f64::from(style.origin.y))
        ),
    );
    if let Some(f) = &style.fill {
        key("fill", true, fill(f));
    }
    if let Some(b) = style.backdrop {
        key(
            "backdrop",
            true,
            format!("{} {}", num(f64::from(b.blur_radius)), color(b.tint)),
        );
    }
    key(
        "shadows",
        !style.shadows.is_empty(),
        style.shadows.len().to_string(),
    );
    key(
        "blend",
        style.blend != d.blend,
        format!("{:?}", style.blend),
    );
    key(
        "text-shadows",
        !style.text_shadows.is_empty(),
        style.text_shadows.len().to_string(),
    );
    keys
}

pub(crate) fn num(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    let text = format!("{rounded:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

pub(crate) fn frame(r: UiRect) -> String {
    format!(
        "{},{} {}x{}",
        num(r.left()),
        num(r.top()),
        num(r.width()),
        num(r.height())
    )
}

pub(crate) fn edges(e: Edges) -> String {
    let mut s = String::new();
    for (on, c) in [(e.top, 't'), (e.right, 'r'), (e.bottom, 'b'), (e.left, 'l')] {
        if on {
            s.push(c);
        }
    }
    s
}

fn color(c: Color) -> String {
    format!("#{:08X}", c.0)
}

fn sides(s: Sides) -> String {
    let n = |v: f32| num(f64::from(v));
    format!("{} {} {} {}", n(s.top), n(s.right), n(s.bottom), n(s.left))
}

fn length(l: Length) -> String {
    match l {
        Length::Auto => "auto".into(),
        Length::Px(v) => num(f64::from(v)),
        Length::Fraction(v) => format!("{}%", num(f64::from(v) * 100.0)),
    }
}

fn vec2(v: Vec2) -> String {
    format!("{},{}", num(f64::from(v.x)), num(f64::from(v.y)))
}

fn family(f: &FontFamily) -> String {
    match f {
        FontFamily::Generic(g) => format!("{g:?}"),
        FontFamily::Name(n) => format!("{n:?}"),
    }
}

fn fill(f: &Fill) -> String {
    match f {
        Fill::Solid(c) => color(*c),
        Fill::Gradient(g) => {
            let shape = match g.shape {
                Some(GradientShape::Radial(r)) => format!("radial {}", num(f64::from(r.radius))),
                Some(GradientShape::Linear(deg)) => format!("linear {}", num(f64::from(deg))),
                None => "linear 180".into(),
            };
            let stops: Vec<String> = g
                .stops
                .iter()
                .map(|s| format!("{}@{}", color(s.color), num(f64::from(s.offset))))
                .collect();
            format!("{shape} {}", stops.join(" "))
        }
        Fill::Image(i) => format!("image({} bytes)", i.image_key.len()),
        Fill::Shader(s) => format!(
            "shader({} bytes, {} params{})",
            s.key.len(),
            s.params.len(),
            if s.animated { ", animated" } else { "" }
        ),
    }
}
