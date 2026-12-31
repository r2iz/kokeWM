// SPDX-License-Identifier: GPL-3.0-or-later
//! The outputs that show windows, in one table (m2-plan 3.25, 4.4): each output's id, its
//! Smithay `Output`, the frame the backend shows it in, its head and that head's monitor,
//! and the part of it windows may use. The only place that maps an [`OutputId`] to a
//! [`HeadId`] and a [`HeadIdentity`]. An output is staged first (in the table for its first
//! frame), then published or discarded (W9#2).

use std::collections::{BTreeMap, BTreeSet};

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect};
use smithay::output::Output;

use crate::input::OutputId;
use crate::output::configure::{HeadId, HeadIdentity};
use crate::wm::Desk;

/// One output that shows windows.
#[derive(Debug)]
pub(crate) struct OutputEntry {
    pub(crate) output: Output,
    /// As the backend last handed it over.
    pub(crate) frame: OutputFrame,
    pub(crate) head: HeadId,
    /// The monitor, as the backend shows it on `output` (its make, model, serial and name).
    pub(crate) identity: HeadIdentity,
    /// The part of the output windows may use: what the layer surfaces' exclusive zones
    /// leave of it (`app::layers`).
    pub(crate) usable: Rect<i32, GlobalLogical>,
    /// The backend shows it: its session is active and it is powered (an output that is not
    /// lit shows nothing, which the session lock and the idle inhibitors count on).
    pub(crate) lit: bool,
    /// The backend powered it on (DPMS), whether its session is active or not.
    pub(crate) powered: bool,
    /// It has no monitor (`app::virtual_outputs`): nothing goes to it by itself.
    pub(crate) is_virtual: bool,
}

/// What a mirror (ADR-041), which is no output of the table, shows of one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MirrorView {
    /// The mirror's connector.
    pub(crate) connector: String,
    /// The output it shows.
    pub(crate) source: OutputId,
    /// The mirror's own mode and transform.
    pub(crate) frame: OutputFrame,
    /// The frame the output was shown in as the image on the mirror's screen was made of it: none
    /// while that is dark, or black until one comes.
    pub(crate) pictured: Option<OutputFrame>,
}

/// The first id (and head) of a virtual output: after every monitor's.
const VIRTUAL: u32 = 1 << 31;

/// The outputs that show windows, by id: the monitors', in the order they were added, then the
/// virtual ones'. Ids are never reused.
#[derive(Debug, Default)]
pub(crate) struct Outputs {
    entries: BTreeMap<OutputId, OutputEntry>,
    /// The id the next output gets.
    next: u32,
    /// While no monitor is left: the area of the last one that went, where the windows wait
    /// for the next one (m2-plan 3.25).
    place: Option<Rect<i32, GlobalLogical>>,
    /// The outputs staged and not yet published or discarded.
    staged: BTreeSet<OutputId>,
    /// The mirrors, by their [reserved](Self::reserve_id) ids.
    mirrors: BTreeMap<OutputId, MirrorView>,
    /// Bumped on every mutation to the table so per-iteration publishers can fast-path.
    generation: u64,
}

impl Outputs {
    /// Monotonic generation bumped on every mutation to the outputs table.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
    /// Adds `output` of `head`, shown in `frame`, and returns its new id: the windows' place
    /// goes (a staged output, published at once).
    #[cfg(test)]
    pub(crate) fn add(&mut self, output: Output, frame: OutputFrame, head: HeadId) -> OutputId {
        let id = self.stage(output, frame, head);
        self.publish(id);
        id
    }

    /// An id for a head the backend drives without an output in the table (a mirror).
    ///
    /// # Panics
    ///
    /// If `u32::MAX` ids were given before.
    pub(crate) fn reserve_id(&mut self) -> OutputId {
        let id = OutputId(self.next);
        self.next = self.next.checked_add(1).expect("output ids exhausted");
        id
    }

    /// The mirror `id` shows `view` from now on, or no output.
    pub(crate) fn set_mirror(&mut self, id: OutputId, view: Option<MirrorView>) {
        match view {
            Some(view) => self.mirrors.insert(id, view),
            None => self.mirrors.remove(&id),
        };
    }

    /// The screen of the mirror `id` shows nothing until [`Self::set_mirror`] says so.
    pub(crate) fn mirror_went_dark(&mut self, id: OutputId) {
        if let Some(view) = self.mirrors.get_mut(&id) {
            view.pictured = None;
        }
    }

    /// The mirror on `connector`, and the output it shows.
    pub(crate) fn mirrored_on(&self, connector: &str) -> Option<(&MirrorView, &OutputEntry)> {
        let mirror = self.mirrors.values().find(|m| m.connector == connector)?;
        Some((mirror, self.get(mirror.source)?))
    }

    /// Adds `output` of `head`, shown in `frame`, and returns its new id; the windows' place
    /// stays until the output is [published](Self::publish) (or it is
    /// [discarded](Self::discard)).
    ///
    /// # Panics
    ///
    /// If `u32::MAX` outputs were added before.
    pub(crate) fn stage(&mut self, output: Output, frame: OutputFrame, head: HeadId) -> OutputId {
        let id = self.reserve_id();
        let entry = OutputEntry {
            identity: identity_of(&output),
            usable: frame.logical_rect(),
            lit: true,
            powered: true,
            is_virtual: false,
            output,
            frame,
            head,
        };
        self.entries.insert(id, entry);
        self.staged.insert(id);
        self.bump();
        id
    }

    /// Adds the virtual output `output`, the `number`th there ever was, shown in `frame`, and
    /// returns its new id: the windows' place stays (it waits for a monitor).
    pub(crate) fn add_virtual(
        &mut self,
        number: u32,
        output: Output,
        frame: OutputFrame,
    ) -> OutputId {
        let id = OutputId(VIRTUAL + number);
        let entry = OutputEntry {
            identity: identity_of(&output),
            usable: frame.logical_rect(),
            lit: true,
            powered: true,
            is_virtual: true,
            output,
            frame,
            head: HeadId(id.0),
        };
        self.entries.insert(id, entry);
        self.bump();
        id
    }

    /// The virtual output added as the `number`th, while it is there.
    pub(crate) fn virtual_output(&self, number: u32) -> Option<(OutputId, &OutputEntry)> {
        let id = OutputId(VIRTUAL + number);
        Some((id, self.entries.get(&id)?))
    }

    /// The staged output `id` stays: the windows' place goes, and is returned if there was
    /// one (the windows that wait there go onto the output). `None` if `id` is not in the
    /// table.
    pub(crate) fn publish(&mut self, id: OutputId) -> Option<Rect<i32, GlobalLogical>> {
        let was_staged = self.staged.remove(&id);
        if self.entries.contains_key(&id) {
            let taken = self.place.take();
            if was_staged || taken.is_some() {
                self.bump();
            }
            taken
        } else {
            None
        }
    }

    /// Takes the staged output `id` out of the table and returns it, or `None` if it is not
    /// in the table: the windows' place stays as it was.
    pub(crate) fn discard(&mut self, id: OutputId) -> Option<OutputEntry> {
        self.staged.remove(&id);
        let removed = self.entries.remove(&id);
        if removed.is_some() {
            self.bump();
        }
        removed
    }

    /// Removes output `id` and returns it, or `None` if it is not in the table. The last
    /// monitor leaves its area as the windows' place.
    pub(crate) fn remove(&mut self, id: OutputId) -> Option<OutputEntry> {
        self.staged.remove(&id);
        let entry = self.entries.remove(&id)?;
        if !entry.is_virtual && self.monitors().next().is_none() {
            self.place = Some(entry.frame.logical_rect());
        }
        self.bump();
        Some(entry)
    }

    /// Where the windows wait while no monitor is left: the area of the last one that went,
    /// until one is published (`publish` hands it over). `None` while there are monitors other
    /// than a staged one (or never were).
    pub(crate) fn place(&self) -> Option<Rect<i32, GlobalLogical>> {
        self.place
    }

    /// Whether output `id` is staged: in the table for its first frame, not yet published.
    pub(crate) fn is_staged(&self, id: OutputId) -> bool {
        self.staged.contains(&id)
    }

    /// Output `id`, if it is in the table.
    pub(crate) fn get(&self, id: OutputId) -> Option<&OutputEntry> {
        self.entries.get(&id)
    }

    /// Shows output `id` in `frame` from now on (its usable part with it). False if it is
    /// not in the table.
    pub(crate) fn set_frame(&mut self, id: OutputId, frame: OutputFrame) -> bool {
        let Some(entry) = self.entries.get_mut(&id) else {
            return false;
        };
        let usable = frame.logical_rect();
        if entry.frame != frame || entry.usable != usable {
            entry.frame = frame;
            entry.usable = usable;
            self.bump();
        }
        true
    }

    /// Sets the usable part of output `id`. False if it is not in the table or already so.
    pub(crate) fn set_usable(&mut self, id: OutputId, usable: Rect<i32, GlobalLogical>) -> bool {
        let Some(entry) = self.entries.get_mut(&id) else {
            return false;
        };
        let changed = std::mem::replace(&mut entry.usable, usable) != usable;
        if changed {
            self.bump();
        }
        changed
    }

    /// Marks output `id` as lit or not. False if it is not in the table or already so.
    pub(crate) fn set_lit(&mut self, id: OutputId, lit: bool) -> bool {
        let Some(entry) = self.entries.get_mut(&id) else {
            return false;
        };
        let changed = std::mem::replace(&mut entry.lit, lit) != lit;
        if changed {
            self.bump();
        }
        changed
    }

    /// Marks output `id` as powered or not. False if it is not in the table or already so.
    pub(crate) fn set_powered(&mut self, id: OutputId, powered: bool) -> bool {
        let Some(entry) = self.entries.get_mut(&id) else {
            return false;
        };
        let changed = std::mem::replace(&mut entry.powered, powered) != powered;
        if changed {
            self.bump();
        }
        changed
    }

    /// The outputs that are lit, in the order they were added.
    pub(crate) fn lit(&self) -> impl Iterator<Item = (OutputId, &OutputEntry)> {
        self.iter().filter(|(_, entry)| entry.lit)
    }

    /// The output on `head`, if one is.
    pub(crate) fn by_head(&self, head: HeadId) -> Option<OutputId> {
        self.iter()
            .find_map(|(id, entry)| (entry.head == head).then_some(id))
    }

    /// The outputs, the monitors in the order they were added and then the virtual ones.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (OutputId, &OutputEntry)> {
        self.entries.iter().map(|(id, entry)| (*id, entry))
    }

    /// The outputs that have a monitor, in the order they were added: the desktop the user
    /// sees, and where what no one put anywhere goes.
    pub(crate) fn monitors(&self) -> impl Iterator<Item = (OutputId, &OutputEntry)> {
        self.iter().filter(|(_, entry)| !entry.is_virtual)
    }

    /// The desk output `id` is on: a virtual output is one of its own.
    pub(crate) fn desk_of(&self, id: OutputId) -> Desk {
        match self.get(id) {
            Some(entry) if entry.is_virtual => Desk::Virtual(id),
            _ => Desk::Monitors,
        }
    }

    /// The outputs of `desk`, in the order they were added.
    pub(crate) fn on_desk(&self, desk: Desk) -> impl Iterator<Item = (OutputId, &OutputEntry)> {
        self.iter().filter(move |&(id, _)| self.desk_of(id) == desk)
    }

    /// The desk whose windows are at `at`: the virtual output's there, else the monitors'.
    pub(crate) fn desk_at(&self, at: Point<f64, GlobalLogical>) -> Desk {
        let there = self.iter().find(|(_, entry)| {
            entry.is_virtual && entry.frame.logical_rect().to_f64().contains_point(at)
        });
        there.map_or(Desk::Monitors, |(id, _)| Desk::Virtual(id))
    }

    /// `desk`, or the monitors' once its output is gone.
    pub(crate) fn still(&self, desk: Desk) -> Desk {
        match desk {
            Desk::Virtual(id) => self.desk_of(id),
            Desk::Monitors => desk,
        }
    }

    /// The monitor added first: where new windows are placed while nothing places them (M2
    /// stage 2, B1 and B3).
    pub(crate) fn first(&self) -> Option<&OutputEntry> {
        self.monitors().next().map(|(_, entry)| entry)
    }
}

/// The monitor that `output` shows, as its backend described it.
fn identity_of(output: &Output) -> HeadIdentity {
    let properties = output.physical_properties();
    HeadIdentity {
        make: properties.make,
        model: properties.model,
        serial: properties.serial_number,
        connector: output.name(),
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
    use smithay::output::{Output, PhysicalProperties, Subpixel};

    use super::Outputs;
    use crate::input::OutputId;
    use crate::output::configure::{HeadId, HeadIdentity};

    fn output(name: &str) -> Output {
        Output::new(
            name.into(),
            PhysicalProperties {
                size: (600, 340).into(),
                subpixel: Subpixel::Unknown,
                make: "Maker".into(),
                model: "27M2V".into(),
                serial_number: "S123".into(),
            },
        )
    }

    fn frame(x: i32, w: i32) -> OutputFrame {
        OutputFrame::new(
            Point::new(x, 0),
            Size::new(w, 1080).expect("a valid size"),
            Scale120::ONE,
            Transform::Normal,
        )
        .expect("a valid frame")
    }

    #[test]
    fn an_output_is_found_by_its_id_and_its_head() {
        let mut outputs = Outputs::default();
        let left = outputs.add(output("HDMI-A-2"), frame(0, 1920), HeadId(7));
        let right = outputs.add(output("DP-2"), frame(1920, 3840), HeadId(9));

        let entry = outputs.get(right).expect("the right output");
        assert_eq!(entry.output.name(), "DP-2");
        assert_eq!(entry.head, HeadId(9));
        assert_eq!(
            entry.identity,
            HeadIdentity {
                make: "Maker".into(),
                model: "27M2V".into(),
                serial: "S123".into(),
                connector: "DP-2".into(),
            }
        );
        assert_eq!(entry.usable, frame(1920, 3840).logical_rect());
        assert_eq!(outputs.by_head(HeadId(7)), Some(left));
        assert_eq!(outputs.by_head(HeadId(8)), None);
        let order: Vec<OutputId> = outputs.iter().map(|(id, _)| id).collect();
        assert_eq!(order, [left, right]);
        assert_eq!(
            outputs.first().map(|e| e.head),
            Some(HeadId(7)),
            "the first added"
        );
    }

    #[test]
    fn a_reserved_id_is_no_output_and_no_later_outputs_id() {
        let mut outputs = Outputs::default();
        let mirror = outputs.reserve_id();
        let id = outputs.add(output("DP-2"), frame(0, 1920), HeadId(1));

        assert_ne!(mirror, id);
        assert!(outputs.get(mirror).is_none());
        assert_eq!(outputs.iter().count(), 1);
    }

    /// A virtual output is one of the outputs, after every monitor, also one that comes later;
    /// but no monitor: it is not the first, and the last monitor that goes leaves its place
    /// for the next monitor.
    #[test]
    fn a_virtual_output_is_no_monitor() {
        let mut outputs = Outputs::default();
        let left = outputs.add(output("DP-2"), frame(0, 1920), HeadId(1));
        let made = outputs.add_virtual(0, output("VIRTUAL-1"), frame(9000, 1280));
        let right = outputs.add(output("DP-3"), frame(1920, 1920), HeadId(2));
        let all: Vec<OutputId> = outputs.iter().map(|(id, _)| id).collect();
        assert_eq!(all, [left, right, made]);
        let monitors: Vec<OutputId> = outputs.monitors().map(|(id, _)| id).collect();
        assert_eq!(monitors, [left, right]);
        let found = outputs.virtual_output(0);
        assert!(found.is_some_and(|(id, entry)| id == made && entry.is_virtual));

        outputs.remove(left);
        outputs.remove(right);
        assert!(outputs.first().is_none());
        assert_eq!(outputs.place(), Some(frame(1920, 1920).logical_rect()));
        let next = outputs.add_virtual(1, output("VIRTUAL-2"), frame(12000, 1280));
        assert_ne!(next, made);
        outputs.remove(next);
        outputs.remove(made);
        assert!(outputs.virtual_output(0).is_none());
        assert_eq!(outputs.place(), Some(frame(1920, 1920).logical_rect()));
        outputs.add(output("DP-2"), frame(0, 1920), HeadId(1));
        assert_eq!(outputs.place(), None);
    }

    #[test]
    fn a_new_frame_moves_the_usable_part_with_it() {
        let mut outputs = Outputs::default();
        let id = outputs.add(output("DP-2"), frame(0, 1920), HeadId(1));

        assert!(outputs.set_frame(id, frame(100, 1280)));

        let entry = outputs.get(id).expect("the output");
        assert_eq!(entry.frame, frame(100, 1280));
        assert_eq!(entry.usable, frame(100, 1280).logical_rect());
        assert!(!outputs.set_frame(OutputId(99), frame(0, 1920)));
    }

    #[test]
    fn generation_bumps_only_on_actual_mutations() {
        let mut outputs = Outputs::default();
        let g0 = outputs.generation();
        let id = outputs.stage(output("DP-2"), frame(0, 1920), HeadId(1));
        let g1 = outputs.generation();
        assert_ne!(g0, g1);

        outputs.publish(id);
        let g2 = outputs.generation();
        assert_ne!(g1, g2);

        // Setting the same frame / lit / powered state does not bump generation.
        assert!(outputs.set_frame(id, frame(0, 1920)));
        assert_eq!(outputs.generation(), g2);
        assert!(!outputs.set_lit(id, true));
        assert_eq!(outputs.generation(), g2);
        assert!(!outputs.set_powered(id, true));
        assert_eq!(outputs.generation(), g2);

        // Actual changes bump generation.
        assert!(outputs.set_lit(id, false));
        let g3 = outputs.generation();
        assert_ne!(g2, g3);
        assert!(outputs.set_frame(id, frame(100, 1280)));
        let g4 = outputs.generation();
        assert_ne!(g3, g4);
        assert!(outputs.remove(id).is_some());
        assert_ne!(outputs.generation(), g4);
    }

    #[test]
    fn an_output_is_lit_until_the_backend_says_otherwise() {
        let mut outputs = Outputs::default();
        let left = outputs.add(output("HDMI-A-2"), frame(0, 1920), HeadId(7));
        let right = outputs.add(output("DP-2"), frame(1920, 3840), HeadId(9));
        let lit = |outputs: &Outputs| outputs.lit().map(|(id, _)| id).collect::<Vec<_>>();
        assert_eq!(lit(&outputs), [left, right]);

        assert!(outputs.set_lit(left, false));
        assert!(!outputs.set_lit(left, false), "no change");
        assert_eq!(lit(&outputs), [right]);
        assert!(outputs.set_lit(left, true));
        assert_eq!(lit(&outputs), [left, right]);
        assert!(!outputs.set_lit(OutputId(99), false));
    }

    /// m2-plan 3.25: the last output to go leaves its area as the windows' place, until the
    /// next output comes.
    #[test]
    fn the_last_output_leaves_its_place_until_the_next_comes() {
        let mut outputs = Outputs::default();
        assert_eq!(outputs.place(), None, "no output ever");
        let left = outputs.add(output("HDMI-A-2"), frame(0, 1920), HeadId(7));
        let right = outputs.add(output("DP-2"), frame(1920, 3840), HeadId(9));

        outputs.remove(left);
        assert_eq!(outputs.place(), None, "an output is left");
        outputs.remove(right);
        assert_eq!(outputs.place(), Some(frame(1920, 3840).logical_rect()));
        assert!(outputs.remove(right).is_none());
        assert_eq!(outputs.place(), Some(frame(1920, 3840).logical_rect()));

        outputs.add(output("DP-4"), frame(0, 1280), HeadId(8));
        assert_eq!(outputs.place(), None);
    }

    /// W9#2: a staged output keeps the windows' place until it is published, which hands the
    /// place over; a discarded one leaves it as it was.
    #[test]
    fn a_staged_output_takes_the_place_once_published() {
        let mut outputs = Outputs::default();
        let gone = outputs.add(output("DP-2"), frame(1920, 3840), HeadId(9));
        outputs.remove(gone);
        let place = Some(frame(1920, 3840).logical_rect());

        let staged = outputs.stage(output("DP-2"), frame(0, 1920), HeadId(9));
        assert_eq!(outputs.place(), place, "staged");
        assert!(outputs.discard(staged).is_some());
        assert_eq!(outputs.place(), place, "discarded");
        assert!(outputs.get(staged).is_none());

        let staged = outputs.stage(output("DP-2"), frame(0, 1920), HeadId(9));
        assert_eq!(outputs.publish(OutputId(99)), None, "not in the table");
        assert_eq!(outputs.place(), place);
        assert_eq!(outputs.publish(staged), place);
        assert_eq!(outputs.place(), None, "published");
        assert!(outputs.get(staged).is_some());
    }

    #[test]
    fn an_output_is_powered_until_the_backend_says_otherwise() {
        let mut outputs = Outputs::default();
        let id = outputs.add(output("DP-2"), frame(0, 1920), HeadId(9));
        assert!(outputs.get(id).expect("the output").powered);

        assert!(outputs.set_powered(id, false));
        assert!(!outputs.set_powered(id, false), "no change");
        assert!(!outputs.get(id).expect("the output").powered);
        assert!(
            outputs.get(id).expect("the output").lit,
            "lit is the backend's"
        );
        assert!(!outputs.set_powered(OutputId(99), false));
    }

    #[test]
    fn ids_are_never_reused() {
        let mut outputs = Outputs::default();
        let first = outputs.add(output("DP-2"), frame(0, 1920), HeadId(1));
        assert!(outputs.remove(first).is_some());
        assert!(outputs.remove(first).is_none());

        let second = outputs.add(output("DP-2"), frame(0, 1920), HeadId(1));

        assert_ne!(second, first);
        assert!(outputs.get(first).is_none());
        assert_eq!(outputs.iter().count(), 1);
    }
}
