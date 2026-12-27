// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's expo (m4-plan E9; ADR-027 decision 9): the groups of an output side by side on
//! their grid, from Wayfire's values (`duration = 300ms circle`, `offset = 10`,
//! `inactive_brightness = 0.7`, `transition_length = 200`, `background = #1A1A1AFF`, keys
//! 1–9, `keyboard_interaction = true`).
//!
//! The grid holds the output's groups that have a cell (`wm::Windows::group_cells`); each
//! cell is a tile of the output's shape, `offset` apart and from the output's edges, the
//! grid in the middle of the output. Opening zooms out from the tile of the group the output
//! shows (filling the output) to the whole grid; closing zooms into the tile chosen (or back
//! into the one shown, when nothing was chosen or the policy refused). The tile selected
//! (the one shown at first, then the one the pointer is over or the keys moved to) is at
//! full brightness, the others at `inactive_brightness`, each change over
//! `transition_length`.
//!
//! Pure: the view of the grid ([`View`]) and the map from the output to a tile
//! ([`Mapping`]); the app draws the windows of each tile through them (`app::overview`).

use std::collections::BTreeMap;
use std::time::Duration;

use koke_anim::{Anim, Curve};
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::{Clock as _, MonoTime};

use smithay::input::keyboard::Keysym;

use super::{Choice, Mode, ModeKey, Picked};
use crate::app::State;
use crate::app::effects::Effect as HeavyEffect;
use crate::elements::scene::SceneOverview;
use crate::input::OutputId;
use crate::input::binding::Action;
use crate::wm::WindowId;
use crate::wm::groups::GroupId;

/// Wayfire's `duration`: the zoom out of an opening and the zoom in of a closing (circle).
pub(super) const ZOOM: Duration = Duration::from_millis(300);
/// Wayfire's `offset`: logical pixels between the tiles, and between them and the output's
/// edges at least.
pub(super) const OFFSET: f64 = 10.0;
/// Wayfire's `inactive_brightness`: the tiles not selected.
pub(super) const INACTIVE_BRIGHTNESS: f64 = 0.7;
/// Wayfire's `transition_length`: a tile's change of brightness (circle).
pub(super) const TRANSITION: Duration = Duration::from_millis(200);
/// Wayfire's `background` (`#1A1A1AFF`), behind the tiles.
pub(super) const BACKGROUND: [f32; 4] = [26.0 / 255.0, 26.0 / 255.0, 26.0 / 255.0, 1.0];

/// A cell of the grid of groups: (column, row) from the top left.
pub(crate) type Cell = (u32, u32);

/// A map of the desktop's logical space onto itself: a point `p` goes to
/// `p · scale + offset` (a uniform scale and a move).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Mapping {
    pub(crate) scale: f64,
    pub(crate) offset: Point<f64, GlobalLogical>,
}

impl Mapping {
    /// Where `p` goes.
    pub(crate) fn apply(&self, p: Point<f64, GlobalLogical>) -> Point<f64, GlobalLogical> {
        Point::new(
            p.x() * self.scale + self.offset.x(),
            p.y() * self.scale + self.offset.y(),
        )
    }

    /// Where `rect` goes; `None` if it does not map to a rectangle (a scale of 0).
    #[cfg(test)]
    pub(crate) fn apply_rect(
        &self,
        rect: Rect<f64, GlobalLogical>,
    ) -> Option<Rect<f64, GlobalLogical>> {
        let size = Size::new(rect.width() * self.scale, rect.height() * self.scale).ok()?;
        Rect::new(self.apply(rect.origin()), size).ok()
    }

    /// The point that goes to `p`; `None` for a scale of 0.
    pub(crate) fn invert(&self, p: Point<f64, GlobalLogical>) -> Option<Point<f64, GlobalLogical>> {
        (self.scale != 0.0).then(|| {
            Point::new(
                (p.x() - self.offset.x()) / self.scale,
                (p.y() - self.offset.y()) / self.scale,
            )
        })
    }

    /// This map, then `next`.
    pub(crate) fn then(&self, next: &Mapping) -> Mapping {
        Mapping {
            scale: self.scale * next.scale,
            offset: next.apply(self.offset),
        }
    }
}

/// Where the tiles of an output's grid of groups go: tiles of the output's shape, as large
/// as `offset` between them and around them allows, the grid in the middle of the output.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) struct Layout {
    area: Rect<f64, GlobalLogical>,
    cols: u32,
    rows: u32,
    /// A tile's size over the output's.
    shrink: f64,
    /// The top-left corner of the tile (0, 0).
    origin: Point<f64, GlobalLogical>,
}

impl Layout {
    /// The layout of a `cols`x`rows` grid on the output's logical `area`; `None` for an empty
    /// grid or one that `offset` leaves no room for.
    pub(super) fn new(
        area: Rect<f64, GlobalLogical>,
        cols: u32,
        rows: u32,
        offset: f64,
    ) -> Option<Self> {
        if cols == 0 || rows == 0 {
            return None;
        }
        let (c, r) = (f64::from(cols), f64::from(rows));
        let across = (area.width() - offset * (c + 1.0)) / (c * area.width());
        let down = (area.height() - offset * (r + 1.0)) / (r * area.height());
        let shrink = across.min(down);
        if !(shrink > 0.0 && shrink.is_finite()) {
            return None;
        }
        let tile = (area.width() * shrink, area.height() * shrink);
        let grid = (
            c * tile.0 + (c - 1.0) * offset,
            r * tile.1 + (r - 1.0) * offset,
        );
        let origin = Point::new(
            area.left() + (area.width() - grid.0) / 2.0,
            area.top() + (area.height() - grid.1) / 2.0,
        );
        Some(Self {
            area,
            cols,
            rows,
            shrink,
            origin,
        })
    }

    /// The tile of `cell` (on the grid or not).
    pub(super) fn tile(&self, (col, row): Cell) -> Rect<f64, GlobalLogical> {
        let (w, h) = (
            self.area.width() * self.shrink,
            self.area.height() * self.shrink,
        );
        let at = Point::new(
            self.origin.x() + f64::from(col) * (w + OFFSET),
            self.origin.y() + f64::from(row) * (h + OFFSET),
        );
        Rect::new(at, Size::new(w, h).expect("a tile is not empty")).expect("a tile")
    }

    /// The map of the output onto the tile of `cell`.
    pub(super) fn onto_tile(&self, cell: Cell) -> Mapping {
        let tile = self.tile(cell);
        Mapping {
            scale: self.shrink,
            offset: Point::new(
                tile.left() - self.area.left() * self.shrink,
                tile.top() - self.area.top() * self.shrink,
            ),
        }
    }

    /// The cell whose tile holds `p`, if one does (not a gap between tiles).
    pub(super) fn cell_at(&self, p: Point<f64, GlobalLogical>) -> Option<Cell> {
        (0..self.rows)
            .flat_map(|row| (0..self.cols).map(move |col| (col, row)))
            .find(|&cell| self.tile(cell).contains_point(p))
    }

    /// How the grid is seen: `zoom` 1 shows it whole, as laid out on the output; `zoom` 0
    /// shows the tile whose middle is `focus` filling the output; between, both in
    /// proportion.
    pub(super) fn view(&self, zoom: f64, focus: Point<f64, GlobalLogical>) -> Mapping {
        let lerp = |a: f64, b: f64| a + (b - a) * zoom;
        let width = lerp(self.area.width() * self.shrink, self.area.width());
        let height = lerp(self.area.height() * self.shrink, self.area.height());
        let middle = Point::<f64, GlobalLogical>::new(
            lerp(focus.x(), self.area.left() + self.area.width() / 2.0),
            lerp(focus.y(), self.area.top() + self.area.height() / 2.0),
        );
        let scale = self.area.width() / width;
        let corner =
            Point::<f64, GlobalLogical>::new(middle.x() - width / 2.0, middle.y() - height / 2.0);
        Mapping {
            scale,
            offset: Point::new(
                self.area.left() - corner.x() * scale,
                self.area.top() - corner.y() * scale,
            ),
        }
    }

    /// The middle of the tile of `cell`.
    fn middle(&self, cell: Cell) -> Point<f64, GlobalLogical> {
        let tile = self.tile(cell);
        Point::new(
            tile.left() + tile.width() / 2.0,
            tile.top() + tile.height() / 2.0,
        )
    }
}

/// The grid of an output's groups: each group with a cell, and the cells' extent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Grid {
    cells: Vec<(GroupId, Cell)>,
    cols: u32,
    rows: u32,
}

impl Grid {
    /// The grid of `cells` (groups and their cells, in the order declared; the first group
    /// of a cell holds it); `None` without a cell.
    pub(super) fn new(cells: Vec<(GroupId, Cell)>) -> Option<Self> {
        let cols = cells.iter().map(|&(_, (c, _))| c).max()?.checked_add(1)?;
        let rows = cells.iter().map(|&(_, (_, r))| r).max()?.checked_add(1)?;
        Some(Self { cells, cols, rows })
    }

    /// Its extent: columns and rows.
    pub(super) fn extent(&self) -> (u32, u32) {
        (self.cols, self.rows)
    }

    /// The group of `cell`, if one has it.
    pub(super) fn group_at(&self, cell: Cell) -> Option<GroupId> {
        self.cells
            .iter()
            .find(|&&(_, c)| c == cell)
            .map(|&(g, _)| g)
    }

    /// The cell of `group`, if it has one on the grid.
    pub(super) fn cell_of(&self, group: GroupId) -> Option<Cell> {
        self.cells
            .iter()
            .find(|&&(g, _)| g == group)
            .map(|&(_, c)| c)
    }

    /// The cells with a group, row by row.
    pub(super) fn cells(&self) -> impl Iterator<Item = (Cell, GroupId)> + '_ {
        (0..self.rows)
            .flat_map(|row| (0..self.cols).map(move |col| (col, row)))
            .filter_map(|cell| Some((cell, self.group_at(cell)?)))
    }

    /// The cell of key `n` (1–9): the `n`-th cell, row by row, as Wayfire numbers its
    /// workspaces; `None` past the grid.
    pub(super) fn numbered(&self, n: u32) -> Option<Cell> {
        let index = n.checked_sub(1)?;
        (index < self.cols * self.rows).then(|| (index % self.cols, index / self.cols))
    }

    /// The cell next to `cell` by `(dx, dy)`, if it is on the grid (no wrapping).
    pub(super) fn step(&self, (col, row): Cell, (dx, dy): (i32, i32)) -> Option<Cell> {
        let col = col.checked_add_signed(dx).filter(|&c| c < self.cols)?;
        let row = row.checked_add_signed(dy).filter(|&r| r < self.rows)?;
        Some((col, row))
    }
}

/// One expo on an output: its grid and layout, the cell shown when it opened, the cell
/// selected, and its motions (see the module documentation).
#[derive(Debug)]
pub(super) struct Expo {
    output: OutputId,
    grid: Grid,
    layout: Layout,
    /// The cell of the group the output showed when the expo opened.
    shown: Cell,
    selected: Cell,
    zoom: Anim<f64>,
    pad_zoom: Option<f64>,
    focus: Anim<Point<f64, GlobalLogical>>,
    /// When the zoom (out or in) is over.
    zoom_end: Option<MonoTime>,
    lights: BTreeMap<Cell, Anim<f64>>,
}

/// What an expo looks like at a time.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ExpoLook {
    /// The map of the grid's layout onto the output.
    pub(super) view: Mapping,
    /// The brightness of each cell's tile.
    pub(super) lights: BTreeMap<Cell, f64>,
}

impl Expo {
    /// An expo of `grid` on `output` (whose logical area is `area`) opening at `now` from
    /// the tile of `shown`, the group it shows (the grid's first cell if it has none there);
    /// `None` if the grid does not fit on the output.
    pub(super) fn open(
        output: OutputId,
        area: Rect<f64, GlobalLogical>,
        grid: Grid,
        shown: Option<GroupId>,
        now: MonoTime,
    ) -> Option<Self> {
        let (cols, rows) = grid.extent();
        let layout = Layout::new(area, cols, rows, OFFSET)?;
        let shown = shown
            .and_then(|g| grid.cell_of(g))
            .or_else(|| grid.cells().next().map(|(cell, _)| cell))?;
        let middle = layout.middle(shown);
        let lights = (0..rows)
            .flat_map(|row| (0..cols).map(move |col| (col, row)))
            .map(|cell| {
                let b = if cell == shown {
                    1.0
                } else {
                    INACTIVE_BRIGHTNESS
                };
                (cell, Anim::new(b, b, now, TRANSITION, Curve::wf_circle()))
            })
            .collect();
        Some(Self {
            output,
            grid,
            layout,
            shown,
            selected: shown,
            zoom: Anim::new(0.0, 1.0, now, ZOOM, Curve::wf_circle()),
            pad_zoom: None,
            focus: Anim::new(middle, middle, now, ZOOM, Curve::wf_circle()),
            zoom_end: now.checked_add(ZOOM),
            lights,
        })
    }

    /// Its output.
    pub(super) fn output(&self) -> OutputId {
        self.output
    }

    /// Its grid.
    pub(super) fn grid(&self) -> &Grid {
        &self.grid
    }

    /// Its layout.
    #[cfg(test)]
    pub(super) fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The cell shown when it opened.
    pub(super) fn shown(&self) -> Cell {
        self.shown
    }

    /// The cell selected.
    pub(super) fn selected(&self) -> Cell {
        self.selected
    }

    /// Selects `cell` at `now`: it lights up, the cell selected before dims.
    pub(super) fn select(&mut self, cell: Cell, now: MonoTime) {
        if cell == self.selected {
            return;
        }
        for (at, to) in [(self.selected, INACTIVE_BRIGHTNESS), (cell, 1.0)] {
            if let Some(light) = self.lights.get_mut(&at) {
                light.retarget(to, now);
            }
        }
        self.selected = cell;
    }

    /// Closes at `now` into the tile of `cell`: it zooms in there.
    pub(super) fn close_into(&mut self, cell: Cell, now: MonoTime) {
        self.zoom_to(0.0, now);
        self.focus.retarget(self.layout.middle(cell), now);
    }

    fn zoom_to(&mut self, target: f64, now: MonoTime) {
        if let Some(progress) = self.pad_zoom.take() {
            self.zoom = Anim::new(progress, target, now, ZOOM, Curve::wf_circle());
        } else {
            self.zoom.retarget(target, now);
        }
        self.zoom_end = now.checked_add(ZOOM);
    }

    /// What it looks like at `t`.
    pub(super) fn look(&self, t: MonoTime) -> ExpoLook {
        let zoom = self.pad_zoom.unwrap_or_else(|| self.zoom.sample(t));
        ExpoLook {
            view: self.layout.view(zoom, self.focus.sample(t)),
            lights: self
                .lights
                .iter()
                .map(|(&cell, light)| (cell, light.sample(t)))
                .collect(),
        }
    }

    /// Whether its zoom (in or out) is over at `t`.
    pub(super) fn zoomed(&self, t: MonoTime) -> bool {
        self.pad_zoom.is_none() && self.zoom.is_done(t) && self.focus.is_done(t)
    }

    /// When its zoom is over (`None` while held or past the end of time).
    pub(super) fn zoom_end(&self) -> Option<MonoTime> {
        self.zoom_end.filter(|_| self.pad_zoom.is_none())
    }

    /// Whether anything of it moves at `t`.
    pub(super) fn moving(&self, t: MonoTime) -> bool {
        self.pad_zoom.is_none()
            && (!self.zoomed(t) || self.lights.values().any(|light| !light.is_done(t)))
    }

    /// The cell whose tile is at `p` on the output at `t`, if one is.
    pub(super) fn cell_at(&self, p: Point<f64, GlobalLogical>, t: MonoTime) -> Option<Cell> {
        let view = self.look(t).view;
        self.layout.cell_at(view.invert(p)?)
    }

    /// The map of the output onto `cell`'s tile as drawn at `t`.
    pub(super) fn tile_map(&self, cell: Cell, view: &Mapping) -> Mapping {
        self.layout.onto_tile(cell).then(view)
    }
}

impl State {
    /// Opens the policy's expo at zero zoom without toggling an existing mode.
    pub(crate) fn begin_pad_expo(&mut self) -> bool {
        if self.session_locked()
            || self.mode_owns_pointer()
            || !self.input.buttons().is_empty()
            || self.seat.pointer.is_grabbed()
        {
            return false;
        }
        if !self.open_declared_by_action("expo", super::open::Opening::default())
            && self.built_in_mode_opens("expo")
        {
            self.open_expo();
        }
        self.hold_pad_expo_at(0.0);
        self.pad_expo_held()
    }

    /// Whether [`Self::begin_pad_expo`] would open an expo on `output`, were the pointer free
    /// there.
    pub(crate) fn pad_expo_could_open(&mut self, output: OutputId) -> bool {
        self.follow_declared_overviews();
        match self.declared_for_action("expo") {
            Some(id) => self.declared_mode_could_open(id, output),
            None => {
                self.built_in_mode_opens("expo")
                    && self.effects.may_run(HeavyEffect::Expo)
                    && self.expo_of(output).is_some()
            }
        }
    }

    pub(super) fn pad_expo_held(&self) -> bool {
        self.overview
            .declared
            .as_ref()
            .is_some_and(|open| open.open_held())
            || self
                .overview
                .expo
                .as_ref()
                .is_some_and(|expo| expo.pad_zoom.is_some())
    }

    fn hold_pad_expo_at(&mut self, progress: f64) {
        if let Some(open) = &mut self.overview.declared {
            open.hold_open_at(progress);
        } else if let Some(expo) = &mut self.overview.expo {
            expo.pad_zoom = Some(progress);
        }
    }

    /// Tracks absolute progress until the gesture releases this opening.
    pub(crate) fn update_pad_expo(&mut self, progress: f64) {
        if !self.pad_expo_held() || !progress.is_finite() {
            return;
        }
        self.hold_pad_expo_at(progress.clamp(0.0, 1.0));
        self.redraw_moved();
    }

    /// Finishes opening for normal interaction or closes without choosing a group.
    pub(crate) fn end_pad_expo(&mut self, commit: bool) {
        if !self.pad_expo_held() {
            return;
        }
        if !commit {
            self.cancel_overview();
            return;
        }
        let now = self.clock.now();
        if let Some(open) = &mut self.overview.declared {
            open.open_heads_for(1.0, now);
            self.declared_step(now);
        } else if let Some(expo) = &mut self.overview.expo {
            expo.zoom_to(1.0, now);
        }
        self.redraw_moved();
    }

    /// Wayfire's expo binding (Mod+E) was pressed: the expo opens on the output under the
    /// pointer (else the focused window's), from the group it shows, unless the output's
    /// groups have no cells on a grid (no policy declared them so) or do not fit on it.
    pub(crate) fn open_expo(&mut self) {
        let Some(output) = self.pointer_output().or_else(|| {
            self.windows
                .focus()
                .and_then(|id| self.windows.output_of(id))
        }) else {
            return;
        };
        let Some(expo) = self.expo_of(output) else {
            return;
        };
        if self.overview_shown().is_some() {
            // The mode's own key closes it, another mode's is swallowed.
            self.open_overview(Mode::Expo, output, None);
            return;
        }
        // Its trial lets it, or it does not open (ADR-027 decisions 12, 13).
        if !self.admit_heavy(HeavyEffect::Expo, self.clock.now()) {
            return;
        }
        self.open_overview(Mode::Expo, output, None);
        if self.overview_shown() == Some((Mode::Expo, output)) {
            self.overview.expo = Some(expo);
            self.redraw_moved();
        }
    }

    /// The expo that opens on `output` now, if its groups are on a grid that fits there.
    fn expo_of(&self, output: OutputId) -> Option<Expo> {
        let Some(grid) = Grid::new(self.windows.group_cells(output)) else {
            tracing::debug!(?output, "no expo: the output has no grid of groups");
            return None;
        };
        let area = self.output_frame(output)?.logical_rect().to_f64();
        let shown = self.windows.shown_group(output);
        let expo = Expo::open(output, area, grid, shown, self.clock.now());
        if expo.is_none() {
            tracing::debug!(?output, "no expo: the grid does not fit on the output");
        }
        expo
    }

    /// A key the expo owns (keyboard_interaction): the arrows move the selection (not past
    /// the grid's edges), Return (or Space) chooses it, 1–9 choose the n-th group of the
    /// grid, row by row; the expo's binding closes it.
    pub(super) fn expo_key(&mut self, key: &ModeKey) {
        let bound = self
            .config_bindings()
            .table
            .find(&key.input(), |_| true)
            .is_some_and(|binding| binding.action == Action::Expo);
        if bound {
            self.cancel_overview();
            return;
        }
        let Some(expo) = &self.overview.expo else {
            return;
        };
        let selected = expo.selected();
        let step = |dx, dy| expo.grid().step(selected, (dx, dy));
        let syms = &key.syms;
        let has = |sym: Keysym| syms.contains(&sym);
        let numbered = (1..=9).find(|&n| has(digit(n)) || has(keypad(n)));
        let choice = if let Some(n) = numbered {
            expo.grid().numbered(n)
        } else if has(Keysym::Return) || has(Keysym::KP_Enter) || has(Keysym::space) {
            Some(selected)
        } else {
            let to = if has(Keysym::Left) {
                step(-1, 0)
            } else if has(Keysym::Right) {
                step(1, 0)
            } else if has(Keysym::Up) {
                step(0, -1)
            } else if has(Keysym::Down) {
                step(0, 1)
            } else {
                None
            };
            if let Some(cell) = to {
                let now = self.clock.now();
                if let Some(expo) = &mut self.overview.expo {
                    expo.select(cell, now);
                }
                self.redraw_moved();
            }
            return;
        };
        if let Some(cell) = choice {
            self.expo_choose(cell, None);
        }
    }

    /// The pointer moved to `at`: the tile under it (as the output shows the expo) is
    /// selected.
    pub(super) fn expo_pointer_moved(&mut self, at: Point<f64, GlobalLogical>) {
        let (now, shown) = (self.clock.now(), self.overview_shown_at());
        let Some(expo) = &mut self.overview.expo else {
            return;
        };
        if let Some(cell) = expo.cell_at(at, shown)
            && cell != expo.selected()
        {
            expo.select(cell, now);
            self.redraw_moved();
        }
    }

    /// A button went down at `at`: the window there in a tile (as the output shows the
    /// expo) is chosen (activated from the overview, which shows its group), else the
    /// tile's group.
    pub(super) fn expo_clicked(&mut self, at: Point<f64, GlobalLogical>) {
        if let Some((cell, Some(_), window)) = self.expo_under(at) {
            self.expo_choose(cell, window);
        }
    }

    /// What the expo shows at `at` (as its output showed it last): the cell whose tile is
    /// there, the group of that cell, and the window of that group there.
    pub(super) fn expo_under(
        &self,
        at: Point<f64, GlobalLogical>,
    ) -> Option<(Cell, Option<GroupId>, Option<WindowId>)> {
        let shown = self.overview_shown_at();
        let expo = self.overview.expo.as_ref()?;
        let cell = expo.cell_at(at, shown)?;
        let Some(group) = expo.grid().group_at(cell) else {
            return Some((cell, None, None));
        };
        let view = expo.look(shown).view;
        let output = expo.output();
        let on_output = expo.tile_map(cell, &view).invert(at);
        let window = on_output.and_then(|p| {
            self.windows
                .shown_with(output, group)
                .into_iter()
                .map(|(id, _)| id)
                .find(|&id| {
                    self.window_input_point(id, p).is_some_and(|at| {
                        self.windows.rect(id).is_some_and(|r| r.contains_point(at))
                    })
                })
        });
        Some((cell, Some(group), window))
    }

    /// The user chose `cell` (its group, or `window` in it).
    fn expo_choose(&mut self, cell: Cell, window: Option<WindowId>) {
        let Some(expo) = &self.overview.expo else {
            return;
        };
        let output = expo.output();
        let choice = match (window, expo.grid().group_at(cell)) {
            (Some(window), _) => Choice::Window {
                window,
                picked: Picked::Overview,
            },
            (None, Some(group)) => Choice::Group { output, group },
            (None, None) => return,
        };
        let now = self.clock.now();
        if let Some(expo) = &mut self.overview.expo {
            expo.select(cell, now);
        }
        self.choose_overview(choice);
    }

    /// The expo closes into what `choice` chose.
    pub(super) fn expo_chose(&mut self, choice: Choice) {
        let now = self.clock.now();
        let cell = {
            let Some(expo) = &self.overview.expo else {
                return;
            };
            match choice {
                Choice::Group { group, .. } => expo.grid().cell_of(group),
                Choice::Window { window, .. } => {
                    let group = self.windows.group(window);
                    group
                        .and_then(|g| expo.grid().cell_of(g))
                        .or(Some(expo.selected()))
                }
            }
        };
        if let (Some(cell), Some(expo)) = (cell, &mut self.overview.expo) {
            expo.close_into(cell, now);
        }
        self.redraw_moved();
    }

    /// What the expo draws for the frame of `target`: its background, and the windows of
    /// each tile's group drawn small through the tile's map, at the tile's brightness.
    pub(super) fn expo_scene(&mut self, target: MonoTime) -> Option<SceneOverview> {
        let expo = self.overview.expo.as_ref()?;
        let output = expo.output();
        let look = expo.look(target);
        let tiles: Vec<(usize, Mapping, f32, GroupId)> = expo
            .grid()
            .cells()
            .enumerate()
            .map(|(part, (cell, group))| {
                let light = look.lights.get(&cell).copied().unwrap_or(1.0) as f32;
                (part, expo.tile_map(cell, &look.view), light, group)
            })
            .collect();
        let mut windows = Vec::new();
        for (part, map, light, group) in tiles {
            for (id, frame) in self.windows.shown_with(output, group) {
                let tint = [light, light, light, 1.0];
                windows.extend(self.miniature(id, frame, map, tint, part));
            }
        }
        Some(SceneOverview {
            backdrop: Some(self.overview_backdrop(BACKGROUND)),
            windows,
        })
    }
}

/// The keysym of digit `n` (0–9).
fn digit(n: u32) -> Keysym {
    Keysym::new(Keysym::_0.raw() + n)
}

/// The keysym of keypad digit `n` (0–9).
fn keypad(n: u32) -> Keysym {
    Keysym::new(Keysym::KP_0.raw() + n)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_geom::{GlobalLogical, Point, Rect, Size};
    use koke_time::MonoTime;

    use super::{Expo, Grid, INACTIVE_BRIGHTNESS, Layout, Mapping, OFFSET, ZOOM};
    use crate::input::OutputId;
    use crate::wm::groups::GroupId;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    fn at(ms: u64) -> MonoTime {
        MonoTime::ORIGIN
            .checked_add(Duration::from_millis(ms))
            .expect("a time")
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn near(a: Rect<f64, GlobalLogical>, b: Rect<f64, GlobalLogical>) -> bool {
        close(a.left(), b.left())
            && close(a.top(), b.top())
            && close(a.width(), b.width())
            && close(a.height(), b.height())
    }

    /// Wayfire's 4x3 grid, groups 1–12 row by row.
    fn wf_grid() -> Grid {
        Grid::new((0..12).map(|i| (GroupId(i + 1), (i % 4, i / 4))).collect()).expect("a grid")
    }

    /// m4-plan E9's layout: on a 2560x1440 output at (100, 0), a 4x3 grid's tiles keep the
    /// output's shape, `offset` (10) apart; the grid fits the width (2560 − 5·10 = 4·627.5),
    /// in the middle of the output's height.
    #[test]
    fn the_tiles_keep_the_outputs_shape_offset_apart() {
        let area = rect(100.0, 0.0, 2560.0, 1440.0);
        let layout = Layout::new(area, 4, 3, OFFSET).expect("a layout");
        let w = (2560.0 - 50.0) / 4.0;
        let h = w * 1440.0 / 2560.0;
        let top = (1440.0 - (3.0 * h + 20.0)) / 2.0;
        assert!(near(layout.tile((0, 0)), rect(110.0, top, w, h)));
        assert!(near(
            layout.tile((3, 2)),
            rect(110.0 + 3.0 * (w + 10.0), top + 2.0 * (h + 10.0), w, h)
        ));
        assert!(close(
            layout.tile((1, 0)).left() - layout.tile((0, 0)).right(),
            OFFSET
        ));
        assert_eq!(
            layout.cell_at(Point::new(110.0 + w + 5.0, top + 1.0)),
            None,
            "a gap"
        );
        assert_eq!(
            layout.cell_at(Point::new(125.0 + w, top + 1.0)),
            Some((1, 0))
        );
        // A low output: the height decides (3 tiles of 20 and 4 offsets of 10), the grid
        // in the middle of the width (4 tiles of 800 and 3 offsets).
        let low = Layout::new(rect(0.0, 0.0, 4000.0, 100.0), 4, 3, OFFSET).expect("a layout");
        assert!(near(low.tile((0, 0)), rect(385.0, 10.0, 800.0, 20.0)));
        assert!(Layout::new(rect(0.0, 0.0, 30.0, 30.0), 4, 3, OFFSET).is_none());
        assert!(Layout::new(rect(0.0, 0.0, 300.0, 300.0), 0, 3, OFFSET).is_none());
    }

    /// The output maps onto a tile as the tile lies in the output; the view at zoom 1 is the
    /// identity, at zoom 0 it maps the focused tile onto the whole output.
    #[test]
    fn the_view_zooms_from_a_tile_to_the_grid() {
        let area = rect(100.0, 50.0, 2560.0, 1440.0);
        let layout = Layout::new(area, 4, 3, OFFSET).expect("a layout");
        let tile = layout.tile((2, 1));
        assert!(near(
            layout.onto_tile((2, 1)).apply_rect(area).expect("a rect"),
            tile
        ));
        let whole = layout.view(1.0, layout.middle((2, 1)));
        assert!(close(whole.scale, 1.0) && near(whole.apply_rect(area).expect("a rect"), area));
        let zoomed = layout.view(0.0, layout.middle((2, 1)));
        assert!(near(zoomed.apply_rect(tile).expect("a rect"), area));
        let half = layout.view(0.5, layout.middle((2, 1)));
        let drawn = half.apply_rect(tile).expect("a rect");
        assert!(drawn.width() > tile.width() && drawn.width() < area.width());
        let p = Point::new(700.0, 300.0);
        let back = half.invert(half.apply(p)).expect("a point");
        assert!(close(back.x(), p.x()) && close(back.y(), p.y()));
        let both = Mapping {
            scale: 2.0,
            offset: Point::new(1.0, 0.0),
        }
        .then(&Mapping {
            scale: 3.0,
            offset: Point::new(0.0, 5.0),
        });
        assert_eq!(both.apply(Point::new(1.0, 1.0)), Point::new(9.0, 11.0));
    }

    /// The grid of groups: its extent, Wayfire's keys 1–9 row by row, steps that stop at
    /// its edges, and the cells that have groups.
    #[test]
    fn the_grid_numbers_its_cells_row_by_row_and_stops_at_its_edges() {
        let grid = wf_grid();
        assert_eq!(grid.extent(), (4, 3));
        assert_eq!(grid.numbered(1), Some((0, 0)));
        assert_eq!(grid.numbered(5), Some((0, 1)));
        assert_eq!(grid.numbered(9), Some((0, 2)));
        assert_eq!(grid.numbered(0), None);
        assert_eq!(grid.group_at((1, 2)), Some(GroupId(10)));
        assert_eq!(grid.cell_of(GroupId(7)), Some((2, 1)));
        assert_eq!(grid.step((0, 0), (-1, 0)), None);
        assert_eq!(grid.step((3, 2), (0, 1)), None);
        assert_eq!(grid.step((1, 1), (1, -1)), Some((2, 0)));
        let sparse = Grid::new(vec![(GroupId(1), (0, 0)), (GroupId(2), (2, 1))]).expect("a grid");
        assert_eq!(sparse.extent(), (3, 2));
        assert_eq!(
            sparse.cells().collect::<Vec<_>>(),
            [((0, 0), GroupId(1)), ((2, 1), GroupId(2))]
        );
        assert_eq!(sparse.numbered(7), None, "past 3x2");
        assert!(Grid::new(Vec::new()).is_none());
    }

    /// An expo opens zoomed into the tile shown, zooms out over `duration` (300 ms circle),
    /// and closes zooming into the tile chosen; the tile selected is at full brightness,
    /// the others at 0.7, a change of selection taking `transition_length` (200 ms).
    #[test]
    fn an_expo_zooms_out_and_into_the_tile_chosen() {
        let area = rect(0.0, 0.0, 1920.0, 1080.0);
        let mut expo =
            Expo::open(OutputId(1), area, wf_grid(), Some(GroupId(6)), at(0)).expect("an expo");
        assert_eq!((expo.shown(), expo.selected()), ((1, 1), (1, 1)));
        let first = expo.look(at(0));
        let tile = expo.layout().tile((1, 1));
        assert!(near(first.view.apply_rect(tile).expect("a rect"), area));
        assert!(expo.moving(at(100)));
        assert!(!expo.zoomed(at(299)));
        assert!(expo.zoomed(at(300)));
        assert!(close(expo.look(at(300)).view.scale, 1.0));
        assert_eq!(expo.look(at(300)).lights[&(1, 1)], 1.0);
        assert_eq!(expo.look(at(300)).lights[&(0, 0)], INACTIVE_BRIGHTNESS);
        assert!(!expo.moving(at(300)));

        expo.select((3, 0), at(400));
        assert_eq!(expo.selected(), (3, 0));
        let mid = expo.look(at(500));
        assert!(mid.lights[&(3, 0)] > INACTIVE_BRIGHTNESS && mid.lights[&(3, 0)] < 1.0);
        assert!(mid.lights[&(1, 1)] > INACTIVE_BRIGHTNESS && mid.lights[&(1, 1)] < 1.0);
        assert!(expo.moving(at(599)));
        assert_eq!(expo.look(at(600)).lights[&(3, 0)], 1.0);
        assert_eq!(expo.look(at(600)).lights[&(1, 1)], INACTIVE_BRIGHTNESS);
        assert_eq!(
            expo.cell_at(Point::new(5.0, 5.0), at(600)),
            None,
            "the edge"
        );
        let chosen = expo.layout().tile((3, 0));
        let middle = Point::new(
            chosen.left() + chosen.width() / 2.0,
            chosen.top() + chosen.height() / 2.0,
        );
        assert_eq!(expo.cell_at(middle, at(600)), Some((3, 0)));

        expo.close_into((3, 0), at(700));
        assert!(!expo.zoomed(at(900)));
        let end = at(700).checked_add(ZOOM).expect("a time");
        assert_eq!(expo.zoom_end(), Some(end));
        assert!(expo.zoomed(end));
        assert!(near(
            expo.look(end).view.apply_rect(chosen).expect("a rect"),
            area
        ));
    }

    /// A refusal while the expo closes turns its zoom to the tile it opened from, without a
    /// jump: the view moves on from where it is.
    #[test]
    fn a_refused_choice_closes_into_the_tile_shown() {
        let area = rect(0.0, 0.0, 1920.0, 1080.0);
        let mut expo =
            Expo::open(OutputId(1), area, wf_grid(), Some(GroupId(1)), at(0)).expect("an expo");
        expo.close_into((3, 2), at(400));
        let before = expo.look(at(500)).view;
        expo.close_into(expo.shown(), at(500));
        let after = expo.look(at(500)).view;
        assert!(close(before.scale, after.scale));
        assert!(close(before.offset.x(), after.offset.x()));
        let end = expo.zoom_end().expect("an end");
        let shown = expo.layout().tile((0, 0));
        assert!(near(
            expo.look(end).view.apply_rect(shown).expect("a rect"),
            area
        ));
        let none =
            Expo::open(OutputId(1), area, wf_grid(), Some(GroupId(99)), at(0)).expect("an expo");
        assert_eq!(none.shown(), (0, 0), "a group with no cell: the first cell");
    }
}
