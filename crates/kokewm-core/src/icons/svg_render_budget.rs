// SPDX-License-Identifier: GPL-3.0-or-later
use resvg::tiny_skia::{IntRect, IntSize, Path, PathSegment, PathStroker, Point, Transform};
use resvg::usvg::{ClipPath, Group, Mask, Node, NonZeroRect, Paint, filter};

const MAX_DEPTH: usize = 64;
const MAX_LAYER_DEPTH: usize = 8;
const MAX_NODES: usize = 4096;
const MAX_PATH_SEGMENTS: usize = 65_536;
const MAX_DASHES: usize = 2048;
const MAX_DASH_MEASUREMENTS: usize = 65_536;
const MIN_DASH_PERIOD_PX: f64 = 0.1;
const MAX_FILTERS: usize = 64;
const MAX_PRIMITIVES_PER_FILTER: usize = 16;
const MAX_PRIMITIVES: usize = 256;
const MAX_PIXELS: usize = 16 * 1024 * 1024;
const PIXMAPS_PER_PRIMITIVE: usize = 6;
const MAX_LAYER_EDGE: u32 = 1024;
const MAX_FILTER_EDGE: f32 = 512.0;
const MAX_COORDINATE: f32 = 32_768.0;
const MAX_BLUR_SIGMA: f32 = 32.0;
const MAX_COLOR_COEFFICIENT: f32 = 1024.0;

/// Checks the scene using resvg 0.47.0's layer and filter coordinate spaces.
pub(super) fn validate(root: &Group, transform: Transform, width: u32, height: u32) -> Option<()> {
    let size = IntSize::from_wh(width, height)?;
    let mut budget = Budget {
        canvas: IntRect::from_xywh(
            -(width as i32) * 2,
            -(height as i32) * 2,
            width * 5,
            height * 5,
        )?,
        nodes: MAX_NODES,
        segments: MAX_PATH_SEGMENTS,
        dashes: MAX_DASHES,
        dash_measurements: MAX_DASH_MEASUREMENTS,
        filters: MAX_FILTERS,
        primitives: MAX_PRIMITIVES,
        pixels: MAX_PIXELS.checked_sub(area(size))?,
    };
    let frame = Frame {
        transform,
        depth: 1,
        layers: 0,
        size,
        in_clip: false,
    };
    budget.children(root, frame)
}

#[derive(Clone, Copy)]
struct Frame {
    transform: Transform,
    depth: usize,
    layers: usize,
    size: IntSize,
    in_clip: bool,
}

impl Frame {
    fn descend(self) -> Option<Self> {
        let depth = self.depth + 1;
        (depth <= MAX_DEPTH).then_some(Self { depth, ..self })
    }

    fn layer(self, size: IntSize) -> Option<Self> {
        let layers = self.layers + 1;
        (layers <= MAX_LAYER_DEPTH).then_some(Self {
            layers,
            size,
            ..self
        })
    }
}

struct Budget {
    canvas: IntRect,
    nodes: usize,
    segments: usize,
    dashes: usize,
    dash_measurements: usize,
    filters: usize,
    primitives: usize,
    pixels: usize,
}

impl Budget {
    fn children(&mut self, group: &Group, frame: Frame) -> Option<()> {
        self.nodes = self.nodes.checked_sub(1)?;
        for node in group.children() {
            let child = frame.descend()?;
            match node {
                Node::Group(group) => self.group(group, child)?,
                Node::Path(path) => {
                    self.nodes = self.nodes.checked_sub(1)?;
                    self.segments = self.segments.checked_sub(path.data().len())?;
                    if let Some(dasharray) = path.stroke().and_then(|stroke| stroke.dasharray()) {
                        let (dashes, measurements) =
                            dash_cost(path.data(), dasharray, child.transform)?;
                        self.dashes = self.dashes.checked_sub(dashes)?;
                        self.dash_measurements =
                            self.dash_measurements.checked_sub(measurements)?;
                    }
                    // Pattern pixmaps are allocated before resvg clips them to the canvas.
                    if path
                        .fill()
                        .is_some_and(|fill| matches!(fill.paint(), Paint::Pattern(_)))
                        || path
                            .stroke()
                            .is_some_and(|stroke| matches!(stroke.paint(), Paint::Pattern(_)))
                    {
                        return None;
                    }
                }
                Node::Image(_) | Node::Text(_) => return None,
            }
        }
        Some(())
    }

    fn group(&mut self, group: &Group, mut frame: Frame) -> Option<()> {
        frame.transform = frame.transform.pre_concat(group.transform());
        if !frame.transform.is_finite() {
            return None;
        }
        if frame.in_clip {
            if let Some(clip) = group.clip_path() {
                frame = frame.layer(frame.size)?;
                self.pixels = self.pixels.checked_sub(area(frame.size))?;
                self.clip(clip, frame)?;
            }
            return self.children(group, frame);
        }
        if group.should_isolate() {
            let bbox = group.layer_bounding_box().transform(frame.transform)?;
            let filtered = !group.filters().is_empty();
            bounded_rect(
                bbox,
                if filtered {
                    MAX_FILTER_EDGE
                } else {
                    MAX_COORDINATE
                },
            )?;
            let rect = if filtered {
                bbox.to_int_rect()
            } else {
                IntRect::from_xywh(
                    bbox.x().floor() as i32 - 2,
                    bbox.y().floor() as i32 - 2,
                    bbox.width().ceil() as u32 + 4,
                    bbox.height().ceil() as u32 + 4,
                )?
            };
            if let Some(rect) = IntRect::from_ltrb(
                rect.left().max(self.canvas.left()),
                rect.top().max(self.canvas.top()),
                rect.right().min(self.canvas.right()),
                rect.bottom().min(self.canvas.bottom()),
            ) {
                if rect.width().max(rect.height()) > MAX_LAYER_EDGE {
                    return None;
                }
                frame = frame.layer(rect.size())?;
                self.pixels = self.pixels.checked_sub(area(frame.size))?;
                // Match resvg's shift to the clipped, integer layer origin.
                let dx = bbox.x() - (bbox.x() - rect.x() as f32);
                let dy = bbox.y() - (bbox.y() - rect.y() as f32);
                frame.transform = Transform::from_translate(-dx, -dy).pre_concat(frame.transform);
            }
        }

        for filter in group.filters() {
            self.filter(filter, frame)?;
        }
        if let Some(clip) = group.clip_path() {
            self.clip(clip, frame)?;
        }
        if let Some(mask) = group.mask() {
            self.mask(mask, frame)?;
        }
        self.children(group, frame)
    }

    fn clip(&mut self, clip: &ClipPath, frame: Frame) -> Option<()> {
        let frame = frame.descend()?.layer(frame.size)?;
        self.pixels = self.pixels.checked_sub(area(frame.size) * 2)?;
        let transform = frame.transform.pre_concat(clip.transform());
        if !transform.is_finite() {
            return None;
        }
        self.children(
            clip.root(),
            Frame {
                transform,
                in_clip: true,
                ..frame
            },
        )?;
        if let Some(link) = clip.clip_path() {
            self.clip(link, frame)?;
        }
        Some(())
    }

    fn mask(&mut self, mask: &Mask, frame: Frame) -> Option<()> {
        let frame = frame.descend()?.layer(frame.size)?;
        self.pixels = self.pixels.checked_sub(area(frame.size) * 2)?;
        bounded_rect(mask.rect().transform(frame.transform)?, MAX_COORDINATE)?;
        self.children(mask.root(), frame)?;
        if let Some(link) = mask.mask() {
            self.mask(link, frame)?;
        }
        Some(())
    }

    fn filter(&mut self, filter: &filter::Filter, frame: Frame) -> Option<()> {
        self.filters = self.filters.checked_sub(1)?;
        let primitives = filter.primitives();
        if primitives.len() > MAX_PRIMITIVES_PER_FILTER {
            return None;
        }
        self.primitives = self.primitives.checked_sub(primitives.len())?;

        let rect = filter.rect().transform(frame.transform)?;
        bounded_rect(rect, MAX_FILTER_EDGE)?;
        let filter_size = rect.to_int_rect().size();
        for primitive in primitives {
            let rect = primitive.rect().transform(frame.transform)?;
            bounded_rect(rect, MAX_FILTER_EDGE)?;
            let pixels = area(frame.size)
                .max(area(filter_size))
                .max(area(rect.to_int_rect().size()));
            self.pixels = self.pixels.checked_sub(pixels * PIXMAPS_PER_PRIMITIVE)?;
            if !valid_primitive(primitive.kind(), frame.transform, frame.size == filter_size) {
                return None;
            }
        }
        Some(())
    }
}

fn bounded_rect(rect: NonZeroRect, max_edge: f32) -> Option<()> {
    ([rect.left(), rect.top(), rect.right(), rect.bottom()]
        .into_iter()
        .all(|coordinate| coordinate.abs() <= MAX_COORDINATE)
        && rect.width() <= max_edge
        && rect.height() <= max_edge)
        .then_some(())
}

fn area(size: IntSize) -> usize {
    (size.width() * size.height()) as usize
}

fn dash_cost(path: &Path, dasharray: &[f32], transform: Transform) -> Option<(usize, usize)> {
    // tiny-skia sums and expands the intervals in path coordinates before transforming.
    let period = f64::from(dasharray.iter().sum::<f32>());
    let scaled_period = period * minimum_scale(transform);
    if !period.is_finite() || !scaled_period.is_finite() || scaled_period < MIN_DASH_PERIOD_PX {
        return None;
    }

    let mut segments = path.segments();
    segments.set_auto_close(true);
    let mut previous = Point::from_xy(0.0, 0.0);
    let mut length = 0.0;
    let mut contours = 0;
    let mut measurements_left = MAX_DASH_MEASUREMENTS;
    let resolution_scale = f64::from(PathStroker::compute_resolution_scale(&transform));
    for segment in segments {
        let (distance, end, is_curve) = match segment {
            PathSegment::MoveTo(point) => {
                previous = point;
                contours += 1;
                continue;
            }
            PathSegment::LineTo(end) => (point_distance(previous, end), end, false),
            PathSegment::QuadTo(control, end) => (
                point_distance(previous, control) + point_distance(control, end),
                end,
                true,
            ),
            PathSegment::CubicTo(first, second, end) => (
                point_distance(previous, first)
                    + point_distance(first, second)
                    + point_distance(second, end),
                end,
                true,
            ),
            PathSegment::Close => continue,
        };
        let measurements = if is_curve {
            // Each bisection halves the maximum control edge. Account for up to three
            // edges and tiny-skia's half-pixel flatness tolerance, with rounding margin.
            let subdivisions = (distance * resolution_scale * 12.0).ceil();
            if !subdivisions.is_finite() || subdivisions > MAX_DASH_MEASUREMENTS as f64 {
                return None;
            }
            (subdivisions as usize).max(1).next_power_of_two() * 2 - 1
        } else {
            1
        };
        measurements_left = measurements_left.checked_sub(measurements)?;
        length += distance;
        previous = end;
    }
    // The control polygon bounds curve length. Each contour restarts the dash phase.
    let cycles = (length / period).ceil() + f64::from(contours) * 2.0;
    let dashes = cycles * (dasharray.len() / 2) as f64;
    (dashes <= MAX_DASHES as f64)
        .then_some((dashes as usize, MAX_DASH_MEASUREMENTS - measurements_left))
}

fn point_distance(a: Point, b: Point) -> f64 {
    (f64::from(a.x) - f64::from(b.x)).hypot(f64::from(a.y) - f64::from(b.y))
}

fn minimum_scale(transform: Transform) -> f64 {
    let [sx, sy, kx, ky] = [transform.sx, transform.sy, transform.kx, transform.ky].map(f64::from);
    let norm = (sx * sx + sy * sy + kx * kx + ky * ky).sqrt();
    // abs(det) / Frobenius norm is a lower bound for the smallest singular value.
    (sx * sy - kx * ky).abs() / norm
}

fn valid_primitive(kind: &filter::Kind, transform: Transform, same_size: bool) -> bool {
    use filter::Kind;

    let (sx, sy) = transform.get_scale();
    let blur = |x: f32, y: f32| (x * sx <= MAX_BLUR_SIGMA) && (y * sy <= MAX_BLUR_SIGMA);
    let offset =
        |x: f32, y: f32| (x * sx).abs() <= MAX_FILTER_EDGE && (y * sy).abs() <= MAX_FILTER_EDGE;
    match kind {
        Kind::GaussianBlur(blur_filter) => {
            blur(blur_filter.std_dev_x().get(), blur_filter.std_dev_y().get())
        }
        Kind::DropShadow(shadow) => {
            blur(shadow.std_dev_x().get(), shadow.std_dev_y().get())
                && offset(shadow.dx(), shadow.dy())
        }
        Kind::Offset(shift) => offset(shift.dx(), shift.dy()),
        Kind::Merge(merge) => merge.inputs().len() <= 8,
        Kind::Composite(composite) => match composite.operator() {
            // The allowed filter primitives produce either source- or filter-sized pixmaps.
            filter::CompositeOperator::Arithmetic { k1, k2, k3, k4 } => {
                same_size && valid_color_coefficients(&[k1, k2, k3, k4])
            }
            _ => true,
        },
        Kind::ColorMatrix(matrix) => match matrix.kind() {
            filter::ColorMatrixKind::Matrix(values) => valid_color_coefficients(values),
            filter::ColorMatrixKind::Saturate(value) => value.get() <= MAX_COLOR_COEFFICIENT,
            filter::ColorMatrixKind::HueRotate(angle) => angle.is_finite(),
            filter::ColorMatrixKind::LuminanceToAlpha => true,
        },
        Kind::Blend(_) | Kind::Flood(_) => true,
        _ => false,
    }
}

fn valid_color_coefficients(values: &[f32]) -> bool {
    values
        .iter()
        .all(|value| value.abs() <= MAX_COLOR_COEFFICIENT)
}
