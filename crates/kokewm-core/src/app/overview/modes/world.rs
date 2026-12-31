// SPDX-License-Identifier: GPL-3.0-or-later
//! A declared mode's frame on an output, from the world as it is now (O1; m7-plan 4.6): the
//! source's items with their stable IDs, the output's sizes and the grid's, evaluated through
//! the scene model ([`Scene`]) and timed by the modes' CPU watch. Nothing opens a mode or
//! draws one yet (O2, O3): the caller gives the open mode's own state ([`OpenState`]).
//!
//! | Source | The items, in order |
//! |---|---|
//! | `GroupGrid` | the groups with a cell on the output's grid (`wm::Windows::group_cells`), row by row, then column, the first declared of a cell holding it (today's expo); ROWS and COLUMNS the grid's extent; an item's INDEX its cell's number row by row, holes counted (J-6687) |
//! | `GroupRow` | the output's row of groups (`wm::Windows::group_row`) from the one it shows, round to the one before it |
//! | `OutputWindows` | the output's mapped windows, front to back: minimized and hidden ones too |
//! | `ShownOutputWindows` | those of them that show, front to back |
//!
//! Each source gives its first 64 items alone (`MAX_ITEMS`, the most a `for_each` draws):
//! opening, choosing, paging and the frame go by the same items (CX11-3).
//!
//! The open mode gathers its items in an order of its own ([`ItemOrder`]): the source's, a
//! group row from the group shown at the open (J-6710), or the order its items had when a
//! mode of windows that closes over its motion was chosen in or cancelled (kept to the end
//! of its close: judgment-log 142, K2). A kept order lists the items gathered now in that
//! order as one row, those gone left out and new ones not added, before the bound of 64.
//!
//! | Value | |
//! |---|---|
//! | an item's edges (ITEM_*) | a window's logical rectangle on the output (its origin the output's top left); a group's, the output's logical rectangle there (0, 0, its logical width and height) |
//! | the run of no item, a mode value's target | INDEX 0 and ITEM_* the output's logical rectangle (the SDK's reading: J-6676) |
//! | an item's content | a window's rectangle in the output's physical pixels; a group's, the output's |
//! | OUTPUT_WIDTH, OUTPUT_HEIGHT | the output's physical size |
//! | ROWS, COLUMNS | the grid's extent for `GroupGrid`; 1 and the count otherwise |
//! | COUNT | the count of the items (at most 64) |
//! | a config path | config.toml's value now (`app::effects::declared::config_table`; the background `effects.cube.background`) |

use koke_geom::{Point, Rect, Size};
use koke_ui::Animation;

use super::super::cube::prism::BentFace;
use super::super::declared::check::{DeclaredMode, MAX_ITEMS};
use super::super::declared::choice::{Place, index, row};
use super::super::declared::mode::{ItemId, Source};
use super::super::declared::scene::{ConfigValues, Frame, FrameState, Item, Node, Scene};
use crate::app::State;
use crate::app::policy::bridge::policy_window;
use crate::fx::cpu_watch::Stop;
use crate::fx::declared::ConfigTable;
use crate::input::OutputId;
use crate::wm::groups::GroupId;

/// The open mode's own state a frame reads (its opening, choice, drag and wheel): the open
/// mode's (`app::overview::open`), or a test's.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct OpenState {
    /// 0 closed .. 1 open.
    pub(crate) open: f64,
    pub(crate) choice: f64,
    pub(crate) choice_motion: f64,
    pub(crate) drag_x: f64,
    pub(crate) drag_y: f64,
    pub(crate) wheel: f64,
}

/// One evaluated frame of a declared mode on an output: what it draws and hits, and what the
/// app derives from it.
#[derive(Clone, Debug)]
pub(crate) struct ModeFrame {
    /// The source's items, in its order.
    pub(crate) items: Vec<Item>,
    frame: Frame,
    /// RGBA8 behind its nodes.
    pub(crate) background: u32,
}

impl ModeFrame {
    /// The nodes drawn, far to near.
    pub(crate) fn draws(&self) -> &[Node] {
        &self.frame.nodes
    }

    /// Draws and hits `faces` (nearest first), the cube's that its nodes are, in their place:
    /// each by its item, those whose flat face is not seen too, drawn as another is: as `face`
    /// (one of an earlier frame) if every flat face is turned away.
    pub(in crate::app::overview) fn bend(&mut self, faces: Vec<BentFace>, face: Option<&Node>) {
        // A mode at fault draws no node, not a cube turned away.
        let face = face.filter(|_| self.frame.faults.is_empty());
        let Some(any) = self.frame.nodes.first().or(face).cloned() else {
            return;
        };
        let node = |face: BentFace| {
            let of = |node: &&Node| node.item.is_some_and(|(at, _)| at == face.index);
            let flat = self.frame.nodes.iter().find(of).zip(face.flat);
            let (node, dimmed) = match flat {
                // The mode's own brightness on top of the light, if it has one.
                Some((node, light)) => (node.clone(), node.tint.brightness / light),
                None => {
                    let item = self.items.get(face.index)?;
                    let mut node = any.clone();
                    node.item = Some((face.index, item.id));
                    (node, 1.0)
                }
            };
            Some(node.bent(face.fold, dimmed))
        };
        self.frame.nodes = faces.into_iter().rev().filter_map(node).collect();
    }

    /// What its evaluation took.
    pub(crate) fn measured(&self) -> super::super::declared::scene::Measured {
        self.frame.measured
    }
}

/// The tests' readings of a frame.
#[cfg(test)]
impl ModeFrame {
    /// The nodes hit, near to far (the same frame's as [`Self::draws`]).
    pub(crate) fn hits(&self) -> impl Iterator<Item = &Node> {
        self.frame.nodes.iter().rev()
    }

    /// The nearest node at output point `p`.
    pub(crate) fn hit(
        &self,
        p: Point<f64, koke_geom::OutputPhysical>,
    ) -> Option<super::super::declared::scene::Hit> {
        self.frame.hit(p)
    }
}

/// config.toml's values a mode names, as they are now.
pub(crate) struct ConfigNow {
    table: ConfigTable,
    background: u32,
}

impl ConfigNow {
    /// The values the modes name of `config`.
    pub(crate) fn of(config: &crate::config::Config) -> Self {
        Self {
            table: crate::app::effects::declared::config_table(config),
            background: u32::from_be_bytes(config.effects.cube.background.0),
        }
    }
}

impl ConfigValues for ConfigNow {
    fn number(&self, path: &str) -> Option<f64> {
        Some(self.table.number(path)).filter(|v| !v.is_nan())
    }

    fn color(&self, path: &str) -> Option<u32> {
        (path == "effects.cube.background").then_some(self.background)
    }

    fn animation(&self, path: &str) -> Option<Animation> {
        koke_policy::config_symbols::kind_of(path)
            .filter(|kind| *kind == koke_policy::config_symbols::ConfigKind::Animation)
            .map(|_| self.table.animation(path))
    }
}

/// The order an open mode gathers its source's items in (the module's documentation).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ItemOrder {
    /// The source's own (the module's table).
    Source,
    /// A group row from this group when it is in the row (J-6710: the group shown at the
    /// open), else from the one shown.
    RowFrom(GroupId),
    /// These items' order, as one row: the gathered items that are among them, in it; those
    /// gone left out, new ones not added.
    Kept(Vec<ItemId>),
}

/// What a frame hands its programs ([`State::frame_reads`]): CHOICE, COUNT, and each item's
/// id, INDEX and edges (ITEM_LEFT, ITEM_TOP, ITEM_RIGHT, ITEM_BOTTOM), in the items' order.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FrameReads {
    pub(crate) choice: f64,
    pub(crate) count: usize,
    pub(crate) items: Vec<(ItemId, f64, [f64; 4])>,
}

/// The sizes and the items of `source` on an output.
struct Gathered {
    items: Vec<Item>,
    /// Each item's place: a grid's cell (column, row), else its index on one row.
    places: Vec<Place>,
    rows: f64,
    columns: f64,
}

impl State {
    /// The frame of declared mode `id` on `output` with the open mode's state `open`, from the
    /// world as it is now (the module's tables), timed by the modes' CPU watch; `None` when
    /// the set the modes come from holds no such mode kokeWM checked, or no such output. A
    /// scene of its own each call: an open mode keeps its live one (`app::overview::open`).
    #[cfg(test)]
    pub(crate) fn declared_overview_frame(
        &mut self,
        id: koke_policy::contract::OverviewModeId,
        output: OutputId,
        open: &OpenState,
    ) -> Option<ModeFrame> {
        self.follow_declared_overviews();
        let mode = std::rc::Rc::clone(self.declared_overviews.held(id)?);
        let mut scene = Scene::open(std::rc::Rc::clone(&mode), &self.config_now());
        let now = koke_time::Clock::now(&self.clock);
        let (frame, _) =
            self.evaluate_declared(&mut scene, output, open, &ItemOrder::Source, now)?;
        Some(frame)
    }

    /// What a frame of `mode` on `output` reads now as COUNT, ROWS and COLUMNS.
    #[cfg(test)]
    pub(crate) fn declared_extent(
        &self,
        mode: &DeclaredMode,
        output: OutputId,
    ) -> Option<(usize, f64, f64)> {
        let (state, gathered, _) =
            self.frame_inputs(mode, output, &OpenState::default(), &ItemOrder::Source)?;
        Some((
            gathered.items.len().min(MAX_ITEMS),
            state.rows,
            state.columns,
        ))
    }

    /// config.toml's values the modes name, as they are now.
    pub(crate) fn config_now(&self) -> ConfigNow {
        ConfigNow::of(self.config())
    }

    /// The source's items of `mode` on `output` now, in `order`, with their places (a grid's
    /// cells; the others' on one row).
    pub(crate) fn declared_items(
        &self,
        mode: &DeclaredMode,
        output: OutputId,
        order: &ItemOrder,
    ) -> Option<(Vec<Item>, Vec<Place>)> {
        let frame = self.output_frame(output)?;
        let logical = frame.logical_rect().to_f64();
        let scale = frame.scale().as_f64();
        let gathered = self.gather(mode.properties.source, output, logical, scale, order);
        Some((gathered.items, gathered.places))
    }

    /// The grid of groups of `output` as a group grid's mode gathers it now: its items (the
    /// groups) and their cells (an overview's send's grid: m8-plan 3.3).
    pub(crate) fn group_grid_items(&self, output: OutputId) -> Option<(Vec<ItemId>, Vec<Place>)> {
        let frame = self.output_frame(output)?;
        let logical = frame.logical_rect().to_f64();
        let scale = frame.scale().as_f64();
        let gathered = self.gather(
            Source::GroupGrid,
            output,
            logical,
            scale,
            &ItemOrder::Source,
        );
        Some((
            gathered.items.iter().map(|item| item.id).collect(),
            gathered.places,
        ))
    }

    /// `scene`'s frame on `output` at `t` with the open mode's state `open` (its items in
    /// `order`), from the world as it is now, timed by the modes' CPU watch: the frame and the
    /// watch's stop of its mode, if this frame stops it.
    pub(crate) fn evaluate_declared(
        &mut self,
        scene: &mut Scene,
        output: OutputId,
        open: &OpenState,
        order: &ItemOrder,
        t: koke_time::MonoTime,
    ) -> Option<(ModeFrame, Option<Stop>)> {
        let mode = std::rc::Rc::clone(scene.mode());
        let (state, gathered, indices) = self.frame_inputs(&mode, output, open, order)?;
        let meter = std::rc::Rc::clone(&self.declared_overviews.meter);
        let evaluated = scene
            .evaluate_indexed(t, &state, &gathered.items, &indices, meter.as_ref())
            .clone();
        let stop = self
            .declared_overviews
            .watch
            .frame(t, &mode, &evaluated.measured);
        if let Some(stop) = &stop {
            tracing::warn!(
                id = mode.id,
                revision = mode.revision,
                median_us = stop.median.as_micros() as u64,
                "a declared overview mode took more than the overview's share of the main \
                 loop: it does not open again this session (`kokectl effects reset` or a \
                 config reload brings it back)"
            );
        }
        Some((
            ModeFrame {
                items: gathered.items,
                frame: evaluated,
                background: scene.settings().background,
            },
            stop,
        ))
    }

    /// What a frame of `mode` on `output` with the open mode's state `open` (its items in
    /// `order`) hands its programs now: CHOICE, COUNT, and each item's id, INDEX and edges.
    #[cfg(test)]
    pub(crate) fn frame_reads(
        &self,
        mode: &DeclaredMode,
        output: OutputId,
        open: &OpenState,
        order: &ItemOrder,
    ) -> Option<FrameReads> {
        let (state, gathered, indices) = self.frame_inputs(mode, output, open, order)?;
        Some(FrameReads {
            choice: state.choice,
            count: gathered.items.len(),
            items: (gathered.items.iter().zip(indices))
                .map(|(item, index)| (item.id, index, item.edges))
                .collect(),
        })
    }

    /// `scene`'s values driven to their targets at `t` (an input's time: [`Scene::retarget`])
    /// with the open mode's state `open` (its items in `order`), from the world as it is now;
    /// nothing on an output that is not there.
    pub(crate) fn retarget_declared(
        &self,
        scene: &mut Scene,
        output: OutputId,
        open: &OpenState,
        order: &ItemOrder,
        t: koke_time::MonoTime,
    ) {
        let mode = std::rc::Rc::clone(scene.mode());
        if let Some((state, gathered, indices)) = self.frame_inputs(&mode, output, open, order) {
            scene.retarget(t, &state, &gathered.items, &indices);
        }
    }

    /// What a frame of `mode` on `output` reads from the world now with the open mode's state
    /// `open`: the symbols' state, the source's items in `order`, and each item's INDEX.
    fn frame_inputs(
        &self,
        mode: &DeclaredMode,
        output: OutputId,
        open: &OpenState,
        order: &ItemOrder,
    ) -> Option<(FrameState, Gathered, Vec<f64>)> {
        let frame = self.output_frame(output)?;
        let physical = frame.physical_size();
        let (pw, ph) = (f64::from(physical.w()), f64::from(physical.h()));
        let logical = frame.logical_rect().to_f64();
        let scale = frame.scale().as_f64();
        let gathered = self.gather(mode.properties.source, output, logical, scale, order);
        let state = FrameState {
            open: open.open,
            choice: open.choice,
            choice_motion: open.choice_motion,
            drag_x: open.drag_x,
            drag_y: open.drag_y,
            wheel: open.wheel,
            output_width: pw,
            output_height: ph,
            output_rect: [0.0, 0.0, logical.width(), logical.height()],
            rows: gathered.rows,
            columns: gathered.columns,
        };
        let columns = gathered.columns as i64;
        let indices = (gathered.places.iter())
            .map(|&place| index(place, columns))
            .collect();
        Some((state, gathered, indices))
    }

    /// The items of `source` on `output` (whose global logical rectangle is `logical`, at
    /// `scale`), in `order` (the module's documentation), bounded.
    fn gather(
        &self,
        source: Source,
        output: OutputId,
        logical: Rect<f64, koke_geom::GlobalLogical>,
        scale: f64,
        order: &ItemOrder,
    ) -> Gathered {
        let whole = [0.0, 0.0, logical.width(), logical.height()];
        let screen = Size::new(logical.width() * scale, logical.height() * scale)
            .ok()
            .map(Rect::from_size);
        let group = |id: GroupId| {
            screen.map(|content| Item {
                id: ItemId::Group(id),
                edges: whole,
                content,
            })
        };
        let window = |id: crate::wm::WindowId| {
            let rect = self.windows.rect(id)?;
            let (x, y) = (rect.left() - logical.left(), rect.top() - logical.top());
            let content = Rect::new(
                Point::new(x * scale, y * scale),
                Size::new(rect.width() * scale, rect.height() * scale).ok()?,
            )
            .ok()?;
            Some(Item {
                id: ItemId::Window(policy_window(id)),
                edges: [x, y, x + rect.width(), y + rect.height()],
                content,
            })
        };
        let gathered = match source {
            Source::GroupGrid => {
                let mut cells = self.windows.group_cells(output);
                cells.sort_by_key(|&(_, (col, row))| (row, col));
                cells.dedup_by_key(|&mut (_, cell)| cell);
                let columns = cells.iter().map(|(_, (c, _))| c + 1).max().unwrap_or(0);
                let rows = cells.iter().map(|(_, (_, r))| r + 1).max().unwrap_or(0);
                let (items, places) = cells
                    .into_iter()
                    .filter_map(|(id, (c, r))| Some((group(id)?, (i64::from(c), i64::from(r)))))
                    .unzip();
                Gathered {
                    items,
                    places,
                    rows: f64::from(rows),
                    columns: f64::from(columns),
                }
            }
            Source::GroupRow => {
                let (row, shown) = self.windows.group_row(output).unwrap_or_default();
                let anchor = match order {
                    ItemOrder::RowFrom(g) => Some(*g),
                    ItemOrder::Source | ItemOrder::Kept(_) => None,
                };
                let shown = anchor
                    .and_then(|g| row.iter().position(|&r| r == g))
                    .unwrap_or(shown);
                let n = row.len();
                let items: Vec<Item> = (0..n).filter_map(|k| group(row[(shown + k) % n])).collect();
                Gathered::row(items)
            }
            Source::OutputWindows => Gathered::row(
                (self.windows.on_output(output).into_iter())
                    .filter_map(window)
                    .collect(),
            ),
            Source::ShownOutputWindows => Gathered::row(
                (self.windows.stacked())
                    .filter(|&(id, _, _, shown)| {
                        shown && self.windows.output_of(id) == Some(output)
                    })
                    .filter_map(|(id, ..)| window(id))
                    .collect(),
            ),
        };
        gathered.in_order(order, source)
    }
}

impl Gathered {
    /// Its items in `order` (a kept order's as one row), then its first [`MAX_ITEMS`] alone
    /// ([`Self::bounded`]): a kept order applies before the bound, so that a window raised
    /// from past it pushes no kept item out (the module's documentation).
    fn in_order(self, order: &ItemOrder, source: Source) -> Self {
        match order {
            ItemOrder::Kept(kept) => Self::row(kept_order(self.items, kept)),
            ItemOrder::Source | ItemOrder::RowFrom(_) => self,
        }
        .bounded(source)
    }

    /// Its first [`MAX_ITEMS`] items alone, the most a `for_each` draws (the freeze's chapter
    /// 7): the items a mode opens on, chooses among, pages by and evaluates are the ones it
    /// draws (CX11-3). A row's COLUMNS is its count; a grid keeps its extent.
    fn bounded(mut self, source: Source) -> Self {
        self.items.truncate(MAX_ITEMS);
        self.places.truncate(MAX_ITEMS);
        if source != Source::GroupGrid {
            self.columns = self.items.len() as f64;
        }
        self
    }

    /// `items` as one row.
    fn row(items: Vec<Item>) -> Self {
        Self {
            rows: 1.0,
            columns: items.len() as f64,
            places: row(items.len()),
            items,
        }
    }
}

/// The `gathered` items in the order of `kept`: those of `kept` that were gathered, each
/// once; the ones gone are left out and the gathered ones not in `kept` are not added.
fn kept_order(mut gathered: Vec<Item>, kept: &[ItemId]) -> Vec<Item> {
    (kept.iter())
        .filter_map(|id| {
            let at = gathered.iter().position(|item| item.id == *id)?;
            Some(gathered.swap_remove(at))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use koke_geom::{Point, Rect, Size};
    use koke_policy::contract::PolicyWindowId;

    use super::super::super::declared::check::MAX_ITEMS;
    use super::super::super::declared::mode::{ItemId, Source};
    use super::super::super::declared::scene::Item;
    use super::{Gathered, ItemOrder, kept_order};

    /// Window `n`'s id.
    fn id(n: u32) -> ItemId {
        ItemId::Window(PolicyWindowId {
            index: n,
            generation: 0,
        })
    }

    /// Window `n`'s item, its rectangle at `n` px.
    fn item(n: u32) -> Item {
        let at = f64::from(n);
        Item {
            id: id(n),
            edges: [at, at, at + 10.0, at + 10.0],
            content: Rect::new(Point::new(at, at), Size::new(10.0, 10.0).expect("a size"))
                .expect("a rectangle"),
        }
    }

    fn ids(items: &[Item]) -> Vec<u32> {
        (items.iter())
            .map(|item| match item.id {
                ItemId::Window(w) => w.index,
                ItemId::Group(g) => panic!("a group: {g:?}"),
            })
            .collect()
    }

    fn kept(ns: &[u32]) -> Vec<ItemId> {
        ns.iter().map(|&n| id(n)).collect()
    }

    /// T2.1 (judgment-log 142, K2): the gathered items in the kept order, each with its own
    /// rectangle as gathered now; a gone one is left out and a new one is not added.
    #[test]
    fn kept_order_lists_the_items_as_kept_without_the_gone_or_the_new() {
        let raised = vec![item(3), item(2), item(1)];
        let ordered = kept_order(raised, &kept(&[1, 2, 3]));
        assert_eq!(ids(&ordered), [1, 2, 3]);
        assert_eq!(ordered[0].edges, item(1).edges, "its rectangle as gathered");
        let gone = kept_order(vec![item(3), item(1)], &kept(&[1, 2, 3]));
        assert_eq!(ids(&gone), [1, 3]);
        let new = kept_order(vec![item(4), item(3), item(2), item(1)], &kept(&[1, 2, 3]));
        assert_eq!(ids(&new), [1, 2, 3]);
    }

    /// T2.1 (m10): a kept order applies before the bound of 64: with 65 windows, the one
    /// raised to the front from past the 64 kept pushes none of them out, and the row is
    /// remade (COLUMNS the count).
    #[test]
    fn a_kept_order_applies_before_the_bound() {
        let n = u32::try_from(MAX_ITEMS).expect("64");
        let kept_ids: Vec<u32> = (1..=n).collect();
        let mut gathered = vec![item(n + 1)];
        gathered.extend(kept_ids.iter().map(|&k| item(k)));
        let row = Gathered::row(gathered)
            .in_order(&ItemOrder::Kept(kept(&kept_ids)), Source::OutputWindows);
        assert_eq!(ids(&row.items), kept_ids, "the 64 kept, in their order");
        assert_eq!(row.places.len(), MAX_ITEMS);
        assert_eq!(row.columns, MAX_ITEMS as f64);
        let source = Gathered::row((1..=n + 1).map(item).collect())
            .in_order(&ItemOrder::Source, Source::OutputWindows);
        assert_eq!(
            ids(&source.items),
            kept_ids,
            "the source's order: its first 64"
        );
    }
}
