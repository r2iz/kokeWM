// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan U10's row): the last good copy written and read back, broken copies, another
//! format or stage, an unwritable directory, stages past the cap, the default stage's
//! condition, the writes' coalescing and order, and the lifetime stages through the policy's
//! declarations and every window's decoration.

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_policy::contract::ui::{
    UiContent, UiDecoration, UiFill, UiNode, UiNodeId, UiOp, UiRole, UiSetStyle, UiShaderFill,
    UiSlotKind, UiStyle, UiStyleState,
};
use koke_policy::contract::{DeclareImage, UiDeclare, UiSlotId, WindowMatch};
use koke_policy::ui::{UiChange, UiDeclarations};
use koke_resource::census::Census;
use koke_time::{Clock as _, ManualClock, MonoTime};
use koke_ui::{FixedAdvance, WindowSize};

use super::default_stage::{self, NotDefault};
use super::file::{CopyFile, FsOp};
use super::format::{self, FORMAT, HEADER, STAGE};
use super::set::{StageSet, StageSlot};
use super::writer::{Done, Job, Writer, Writes};
use super::{CopySource, Declared, LAST_GOOD_BYTES, LastGood, Limits, Restored};
use crate::app::policy::bindings::PolicyBindings;
use crate::app::policy::declarations::Declarations;
use crate::app::policy::images::{ImageBudget, ImageKey, ImageStore};
use crate::app::ui::emergency::tests::default_package;
use crate::app::ui::entity::Shown;
use crate::app::ui::layouts::{EntityKey, LayoutRunner};
use crate::app::ui::test_support::{apply, bar, declare, node, patch, window};
use crate::app::ui::windows::{Mapped, UiWindows};

#[test]
fn window_app_icons_are_written_as_a_stage_three_decoration() {
    use koke_policy::contract::ui::{UiAtom, UiLength, UiStateAtom};

    let mut decoration = captured_bar();
    decoration.default_package = true;
    decoration.space.as_mut().expect("a space").atoms[1] = UiAtom::State(UiStateAtom::HasIcon);
    let bar = &mut decoration.root.children[0];
    let style = Some(UiStyle {
        width: Some(UiLength::Px(16.0)),
        height: Some(UiLength::Px(16.0)),
        ..UiStyle::default()
    });
    bar.children[1].content = UiContent::WindowAppIcon;
    bar.children[1].style = style.clone();
    bar.children.swap(0, 1);

    let mut expected = captured_bar_fixed_false();
    expected.default_package = true;
    let bar = &mut expected.root.children[0];
    bar.children[1].content = UiContent::Box;
    bar.children[1].style = style;
    bar.children.swap(0, 1);

    koke_policy::ui::check::decoration(decoration.clone()).expect("a valid stage-five decoration");
    let slot = StageSlot::from(UiDeclare {
        slot: UiSlotId(1),
        revision: 1,
        kind: Some(UiSlotKind::Decoration(decoration)),
    });
    assert_eq!(slot.declare().version(), 5);
    let frames = format::encode_stage(&StageSet {
        images: Vec::new(),
        slots: vec![slot],
    })
    .expect("a stage");
    let copy = format::file(Some(&frames), None);
    let read = format::stages(&copy).expect("a copy");
    let restored = format::decode_stage(read.now.expect("now stage")).expect("a stage");
    let declare = restored.slots[0].declare();
    assert_eq!(declare.version(), STAGE);
    let Some(UiSlotKind::Decoration(decoration)) = declare.kind else {
        panic!("a decoration");
    };
    assert_eq!(decoration, expected);
    koke_policy::ui::check::decoration(decoration).expect("a valid stage-three decoration");
}

#[test]
fn icon_rebuild_inputs_are_removed_from_the_copy() {
    use koke_policy::contract::ui::{UiAtom, UiRebuildInputs, UiStateAtom};

    for rebuild in [
        UiRebuildInputs {
            atoms: vec![UiAtom::State(UiStateAtom::Focused)],
            ..UiRebuildInputs::default()
        },
        UiRebuildInputs {
            title: true,
            ..UiRebuildInputs::default()
        },
        UiRebuildInputs {
            app_id: true,
            ..UiRebuildInputs::default()
        },
        UiRebuildInputs::default(),
    ] {
        let mut decoration = bar(20);
        let mut inputs = rebuild.clone();
        inputs.atoms.insert(0, UiAtom::State(UiStateAtom::HasIcon));
        decoration.rebuild_on = Some(inputs);
        koke_policy::ui::check::decoration(decoration.clone())
            .expect("a valid stage-five decoration");
        let slot = StageSlot::from(UiDeclare {
            slot: UiSlotId(1),
            revision: 1,
            kind: Some(UiSlotKind::Decoration(decoration)),
        });
        assert_eq!(slot.declare().version(), 5);
        let frames = format::encode_stage(&StageSet {
            images: Vec::new(),
            slots: vec![slot],
        })
        .expect("a stage");
        let restored = format::decode_stage(&frames).expect("a stage");
        let declare = restored.slots[0].declare();
        assert_eq!(declare.version(), STAGE);
        let Some(UiSlotKind::Decoration(decoration)) = declare.kind else {
            panic!("a decoration");
        };
        assert_eq!(
            decoration.rebuild_on,
            (rebuild != UiRebuildInputs::default()).then_some(rebuild)
        );
    }
}

// --- What the tests share. ---

/// The policy's declarations and the images it declared.
#[derive(Default)]
struct Source {
    ui: UiDeclarations,
    images: Vec<DeclareImage>,
    /// How many images were asked for (each a copy of its pixels).
    asked: std::cell::Cell<usize>,
}

impl CopySource for Source {
    fn declarations(&self) -> &UiDeclarations {
        &self.ui
    }

    fn image(&self, key: &[u8]) -> Option<DeclareImage> {
        self.asked.set(self.asked.get() + 1);
        self.images.iter().find(|i| i.key == key).cloned()
    }
}

impl Source {
    fn batch(&mut self, changes: &[UiChange]) {
        self.ui = apply(&self.ui, changes, &[]);
    }
}

/// A `side` by `side` image whose pixels are all `seed`, with its key.
fn image(side: u32, seed: u8) -> DeclareImage {
    let rgba = vec![seed; (side * side * 4) as usize];
    DeclareImage {
        key: ImageKey::of(side, side, 120, &rgba).as_bytes().to_vec(),
        width: side,
        height: side,
        scale120: 120,
        rgba,
    }
}

/// [`bar`] of `top` with an image node of `key` in its bar.
fn bar_with_image(top: u32, key: &[u8]) -> UiDecoration {
    let mut d = bar(top);
    d.root.children[0]
        .children
        .push(node(9, UiContent::ImageKey(key.to_vec())));
    d
}

/// The default package's decoration.
fn default_decoration() -> UiDecoration {
    default_package()
}

/// The user's slot 1 (a bar of 20) and the default package's slot 2.
fn user_and_default() -> Vec<UiChange> {
    vec![
        declare(1, 1, Some(bar(20))),
        declare(2, 1, Some(default_decoration())),
    ]
}

/// The writes, run when the test tells them to.
#[derive(Default)]
struct Manual {
    writer: Option<Writer>,
    jobs: Vec<Job>,
    done: Vec<Done>,
}

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Manual>>);

impl Writes for Shared {
    fn send(&mut self, job: Job) -> bool {
        self.0.borrow_mut().jobs.push(job);
        true
    }

    fn done(&mut self) -> Option<Done> {
        let mut manual = self.0.borrow_mut();
        (!manual.done.is_empty()).then(|| manual.done.remove(0))
    }
}

impl Shared {
    /// Runs the jobs sent so far, in order; returns how many.
    fn run(&self) -> usize {
        let mut manual = self.0.borrow_mut();
        let jobs = std::mem::take(&mut manual.jobs);
        let n = jobs.len();
        for job in jobs {
            let done = manual.writer.as_mut().expect("a writer").write(job);
            manual.done.push(done);
        }
        n
    }

    fn numbers(&self) -> Vec<u64> {
        self.0.borrow().jobs.iter().map(|j| j.number).collect()
    }
}

struct Copy {
    last_good: LastGood,
    restored: Restored,
    writes: Shared,
    clock: ManualClock,
}

const PLAN: Limits = Limits::PLAN;

fn state_dir() -> tempfile::TempDir {
    tempfile::tempdir().expect("a directory for the test")
}

fn open_with(state: Option<&Path>, limits: Limits) -> Copy {
    let writes = Shared::default();
    let handle = writes.clone();
    let (last_good, restored) = LastGood::open_with(state, &Census::default(), limits, move |w| {
        handle.0.borrow_mut().writer = Some(w);
        Box::new(handle)
    });
    Copy {
        last_good,
        restored,
        writes,
        clock: ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(10))),
    }
}

fn open(state: &Path) -> Copy {
    open_with(Some(state), PLAN)
}

impl Copy {
    fn now(&self) -> MonoTime {
        self.clock.now()
    }

    fn advance(&self, by: Duration) {
        self.clock.advance(by);
    }

    /// The policy's batch changed the UI: written a second later, the write run.
    fn write(&mut self, source: &Source) -> Option<Arc<super::DefaultStage>> {
        let now = self.now();
        self.last_good.changed(now);
        self.advance(Duration::from_secs(1));
        let now = self.now();
        assert_eq!(self.last_good.poll(now, source).map(|_| ()), None);
        assert_eq!(self.writes.run(), 1, "one write");
        self.last_good.poll(now, source)
    }
}

fn after(t: MonoTime, by: Duration) -> MonoTime {
    t.checked_add(by).expect("in range")
}

fn file_of(state: &Path) -> PathBuf {
    state.join("ui").join("last-good.bin")
}

fn slots(ui: &UiDeclarations) -> Vec<(UiSlotId, u32, UiDecoration)> {
    ui.slots().map(|(s, r, d)| (s, r, d.clone())).collect()
}

// --- Written and read back. ---

#[test]
fn a_copy_written_reads_back_as_it_was_declared() {
    let state = state_dir();
    let mut copy = open(state.path());
    assert!(copy.restored.now.is_none() && copy.restored.default.is_none());
    let picture = image(2, 7);
    let mut source = Source {
        images: vec![picture.clone(), image(2, 8)],
        ..Source::default()
    };
    source.batch(&[
        declare(1, 3, Some(bar_with_image(20, &picture.key))),
        declare(2, 1, Some(default_decoration())),
    ]);
    let taken = copy.write(&source).expect("the default stage taken");
    assert_eq!(
        taken.tree.insets(koke_ui::Combination(0)).top,
        28,
        "the default package's"
    );
    assert_eq!(copy.last_good.counts().writes, 1);
    let bytes = std::fs::metadata(file_of(state.path()))
        .expect("a file")
        .len();
    assert_eq!(copy.last_good.counts().bytes, bytes);
    drop(copy);

    let again = open(state.path());
    let now = again.restored.now.as_ref().expect("the now stage");
    assert_eq!(
        slots(&now.declarations),
        slots(&source.ui),
        "every slot, in order"
    );
    assert_eq!(
        now.images,
        [picture],
        "the images the slots name, and no other"
    );
    let default = again.restored.default.as_ref().expect("the default stage");
    assert_eq!(
        slots(&default.checked.declarations),
        [(UiSlotId(2), 1, default_decoration())]
    );
    assert_eq!(
        *default.tree,
        crate::app::ui::convert::tree(&default_decoration()).expect("a tree")
    );
    assert_eq!(
        again.last_good.default_stage().map(|d| Arc::clone(&d.tree)),
        Some(Arc::clone(&default.tree))
    );
}

/// J-7416 (CP-M7-5; m7-plan 4.8's coexistence with the M6 copy, CX3-4): a stage whose UI has a
/// part of the fourth stage (a shader fill) never updates the M6 file: the copy keeps its stage
/// before, which an M6 build reads after a rollback; a stage of the third stage alone is
/// written as before.
#[test]
fn a_stage_with_a_shader_fill_keeps_the_m6_files_stage_before() {
    let state = state_dir();
    let mut copy = open(state.path());
    let mut source = Source::default();
    source.batch(&[declare(1, 1, Some(bar(20)))]);
    copy.write(&source);
    let before = std::fs::read(file_of(state.path())).expect("a file");
    let mut filled = bar(30);
    filled.root.children[0].style = Some(UiStyle {
        fill: Some(UiFill::Shader(UiShaderFill {
            key: vec![1; 32],
            params: Vec::new(),
            animated: false,
        })),
        ..UiStyle::default()
    });
    source.batch(&[declare(1, 2, Some(filled))]);
    copy.write(&source);
    assert_eq!(
        std::fs::read(file_of(state.path())).expect("a file"),
        before,
        "the stage before is kept"
    );
    source.batch(&[declare(1, 3, Some(bar(24)))]);
    copy.write(&source);
    drop(copy);
    let again = open(state.path());
    assert_eq!(
        slots(
            &again
                .restored
                .now
                .as_ref()
                .expect("the now stage")
                .declarations
        ),
        [(UiSlotId(1), 3, bar(24))],
        "a stage of the third stage alone is written again"
    );
}

/// J-8452 (m8-stage5-freeze 3): a stage whose UI has text shadows is written with them (M6's
/// and M7's builds skip the field and draw the same tree without them) and without the text
/// shadows' animation and mix, whose enum values those builds refuse a whole stage for: it is
/// written (not held at the stage before) and reads back so, its other animations and bindings
/// kept.
#[test]
fn a_stage_with_text_shadows_is_written_with_them_and_without_their_motion() {
    use koke_policy::contract::ui::{
        UiAnimation, UiBindTarget, UiBinding, UiInputComponent, UiInteraction, UiProperty,
        UiPropertyAnimation, UiTextShadow,
    };
    let animation = |property| UiPropertyAnimation {
        property,
        animation: UiAnimation::None,
    };
    let binding = |target| UiBinding {
        target,
        source: UiInteraction::Pointer,
        component: UiInputComponent::X,
        stages: Vec::new(),
        mix_to: 0xffff_ffff,
        chase: None,
        spin_back: None,
        spin_back_ms_per_degree: 0.0,
    };
    let mut shadowed = bar(20);
    let title = &mut shadowed.root.children[0];
    if let Some(style) = title.style.as_mut() {
        style.text_shadows = Some(vec![UiTextShadow {
            color: 0x0000_0066,
            radius: 3.0,
            offset_x: 0.0,
            offset_y: 1.0,
            spread: 0.0,
            blend: None,
        }]);
    }
    title.animations = vec![
        animation(UiProperty::TextShadows),
        animation(UiProperty::Opacity),
    ];
    title.bindings = vec![
        binding(UiBindTarget::TextShadowMix),
        binding(UiBindTarget::OffsetX),
    ];
    let mut written = shadowed.clone();
    written.root.children[0].animations = vec![animation(UiProperty::Opacity)];
    written.root.children[0].bindings = vec![binding(UiBindTarget::OffsetX)];

    let state = state_dir();
    let mut copy = open(state.path());
    let mut source = Source::default();
    source.batch(&[declare(1, 1, Some(bar(24)))]);
    copy.write(&source);
    source.batch(&[declare(1, 2, Some(shadowed))]);
    copy.write(&source);
    drop(copy);
    let again = open(state.path());
    assert_eq!(
        slots(
            &again
                .restored
                .now
                .as_ref()
                .expect("the now stage")
                .declarations
        ),
        [(UiSlotId(1), 2, written)]
    );
}

/// [`bar`] over the space [maximized, captured, focused] (combination bits 0, 1 and 2): its
/// bar present unless maximized, a badge (node 5) in it present only while captured, the
/// title's cases on focused and on focused and captured, the insets' case on maximized.
fn captured_bar() -> UiDecoration {
    use koke_policy::contract::ui::{
        UiAtom, UiCase, UiInsets, UiInsetsCase, UiMask, UiStateAtom, UiStateSpace, UiText,
    };
    let mut d = bar(20);
    d.space = Some(UiStateSpace {
        atoms: [
            UiStateAtom::Maximized,
            UiStateAtom::Captured,
            UiStateAtom::Focused,
        ]
        .map(UiAtom::State)
        .to_vec(),
    });
    let bar = &mut d.root.children[0];
    bar.present = Some(UiMask::of([0, 2, 4, 6]));
    bar.children.push(UiNode {
        present: Some(UiMask::of([2, 3, 6, 7])),
        ..node(5, UiContent::Text(UiText::Literal("shared".into())))
    });
    let colored = |color| UiStyle {
        color: Some(color),
        ..UiStyle::default()
    };
    bar.children[0].cases = vec![
        UiCase {
            when: UiMask::of([4, 5, 6, 7]),
            style: colored(0xFFFF_FFFF),
        },
        UiCase {
            when: UiMask::of([6, 7]),
            style: colored(0xFF00_00FF),
        },
    ];
    d.insets_cases = vec![UiInsetsCase {
        when: UiMask::of([1, 3, 5, 7]),
        insets: UiInsets::default(),
    }];
    d
}

/// [`captured_bar`] with the captured state fixed false: the space [maximized, focused]
/// (bits 0 and 1), each mask holding its combinations of the old space with captured false.
fn captured_bar_fixed_false() -> UiDecoration {
    use koke_policy::contract::ui::{UiAtom, UiMask, UiStateAtom, UiStateSpace};
    let mut d = captured_bar();
    d.space = Some(UiStateSpace {
        atoms: vec![
            UiAtom::State(UiStateAtom::Maximized),
            UiAtom::State(UiStateAtom::Focused),
        ],
    });
    let bar = &mut d.root.children[0];
    bar.present = Some(UiMask::of([0, 2]));
    bar.children[1].present = Some(UiMask::of([]));
    bar.children[0].cases[0].when = UiMask::of([2, 3]);
    bar.children[0].cases[1].when = UiMask::of([]);
    d.insets_cases[0].when = UiMask::of([1, 3]);
    d
}

/// Judgment-log 144.4 (verify-feasibility A-3 (b)): an atom fixed false leaves the space, and
/// each mask over the space keeps the combinations in which it was false, as the space left
/// numbers them (the atoms after it a bit lower); an atom the space does not hold changes
/// nothing, and one alone in the space leaves no space.
#[test]
fn a_mask_without_an_atom_keeps_the_combinations_where_it_is_false() {
    use koke_policy::contract::ui::{UiAtom, UiMask, UiStateAtom, UiStateSpace};
    let captured = UiAtom::State(UiStateAtom::Captured);
    let mut d = captured_bar();
    format::without_atom(&mut d, &captured);
    assert_eq!(d, captured_bar_fixed_false());
    let mut without = captured_bar_fixed_false();
    format::without_atom(&mut without, &captured);
    assert_eq!(without, captured_bar_fixed_false(), "not in the space");

    let mut last = bar(20);
    last.space = Some(UiStateSpace {
        atoms: vec![UiAtom::State(UiStateAtom::Maximized), captured.clone()],
    });
    last.root.children[0].present = Some(UiMask::of([0, 3]));
    format::without_atom(&mut last, &captured);
    let mut want = bar(20);
    want.root.children[0].present = Some(UiMask::of([0]));
    assert_eq!(last, want, "the last atom");

    let mut alone = bar(20);
    alone.space = Some(UiStateSpace {
        atoms: vec![captured.clone()],
    });
    alone.root.children[0].present = Some(UiMask::of([1]));
    alone.insets_cases.clear();
    format::without_atom(&mut alone, &captured);
    assert_eq!(alone.space, None, "no atom left");
    assert_eq!(alone.root.children[0].present, Some(UiMask::of([])));
}

/// Judgment-log 144.4 (verify-feasibility A-3 (b), m8-stage5-freeze 3): a stage whose space
/// holds the captured state (version 5's atom 14, for which M6's and M7's builds refuse a whole
/// stage) is written with it fixed false (the copy's format and stage unchanged), not held at
/// the stage before: M8 reads back the decoration without the atom, a node present only while
/// captured never present, the cases and the insets' case over the other atoms on their
/// combinations.
#[test]
fn a_stage_whose_space_holds_captured_is_written_with_captured_fixed_false() {
    let state = state_dir();
    let mut copy = open(state.path());
    let mut source = Source::default();
    source.batch(&[declare(1, 1, Some(bar(24)))]);
    copy.write(&source);
    source.batch(&[declare(1, 2, Some(captured_bar()))]);
    copy.write(&source);
    drop(copy);
    let again = open(state.path());
    assert_eq!(
        slots(
            &again
                .restored
                .now
                .as_ref()
                .expect("the now stage")
                .declarations
        ),
        [(UiSlotId(1), 2, captured_bar_fixed_false())]
    );
}

#[test]
fn the_app_s_source_is_the_policy_s_declarations_and_image_store() {
    let census = Census::default();
    let mut store = ImageStore::<()>::new(&census, ImageBudget::PLAN);
    let picture = image(2, 9);
    store.declare(picture.clone()).expect("held");
    let mut source = Source::default();
    source.batch(&[declare(1, 1, Some(bar_with_image(20, &picture.key)))]);
    let declared = Declared {
        ui: &source.ui,
        images: &store,
    };
    assert_eq!(declared.image(&picture.key), Some(picture.clone()));
    assert_eq!(declared.image(&[0; 32]), None);
    let set = StageSet::now_of(declared.declarations(), &declared).expect("whole");
    assert_eq!(set.images, [picture]);
    assert_eq!(set.slots.len(), 1);
    let bare = Declared {
        ui: &source.ui,
        images: &ImageStore::<()>::new(&census, ImageBudget::PLAN),
    };
    assert!(
        StageSet::now_of(bare.declarations(), &bare).is_err(),
        "not whole"
    );
}

#[test]
fn a_copy_s_ledger_counts_its_file() {
    let state = state_dir();
    let census = Census::default();
    let writes = Shared::default();
    let handle = writes.clone();
    let (mut last_good, _) = LastGood::open_with(Some(state.path()), &census, PLAN, move |w| {
        handle.0.borrow_mut().writer = Some(w);
        Box::new(handle)
    });
    let mut source = Source::default();
    source.batch(&user_and_default());
    let t = MonoTime::from_since_origin(Duration::from_secs(5));
    last_good.changed(t);
    let later = after(t, Duration::from_secs(1));
    last_good.poll(later, &source);
    writes.run();
    last_good.poll(later, &source);
    let bytes = std::fs::metadata(file_of(state.path()))
        .expect("a file")
        .len();
    assert_eq!(census.snapshot().bytes(LAST_GOOD_BYTES), bytes);
}

#[test]
fn a_write_replaces_the_file_durably() {
    let state = state_dir();
    let file = CopyFile::open(state.path()).expect("a writable directory");
    assert_eq!(
        file.take_ops(),
        [FsOp::SyncParent("ui".into())],
        "the directory made, durably"
    );
    file.write(b"one").expect("written");
    assert_eq!(
        file.take_ops(),
        [FsOp::Write, FsOp::SyncFile, FsOp::Rename, FsOp::SyncDir]
    );
    file.write(b"two").expect("written");
    assert_eq!(file.read(1 << 20).expect("read"), Some(b"two".to_vec()));
    let names: Vec<String> = std::fs::read_dir(state.path().join("ui"))
        .expect("the directory")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .into_string()
                .expect("UTF-8")
        })
        .collect();
    assert_eq!(names, ["last-good.bin"], "no temporary file is left");
}

#[test]
fn a_temporary_file_a_crash_left_is_removed() {
    let state = state_dir();
    let ui = state.path().join("ui");
    std::fs::create_dir_all(&ui).expect("made");
    // A process that is gone (pid 0 is never one).
    std::fs::write(ui.join(".last-good.bin.0.tmp"), b"half").expect("written");
    let _file = CopyFile::open(state.path()).expect("a writable directory");
    assert!(!ui.join(".last-good.bin.0.tmp").exists());
}

/// A write stopped between its temporary file and its rename (kokeWM gone in the middle of
/// it; I3-2) leaves the copy before it, which the next open reads, and that open removes the
/// temporary file.
#[test]
fn a_write_stopped_before_its_rename_leaves_the_copy_before_it() {
    let state = state_dir();
    let ui = state.path().join("ui");
    let file = CopyFile::open(state.path()).expect("a writable directory");
    file.write(b"one").expect("written");
    file.before_the_next_rename(|| panic!("kokeWM is gone"));
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| file.write(b"two")));
    assert!(stopped.is_err(), "the write is stopped before its rename");
    let temporary = ui.join(format!(".last-good.bin.{}.tmp", std::process::id()));
    assert_eq!(
        std::fs::read(&temporary).expect("the stopped write's temporary file"),
        b"two"
    );
    assert_eq!(file.read(1 << 20).expect("read"), Some(b"one".to_vec()));
    drop(file);
    let next = CopyFile::open(state.path()).expect("a writable directory");
    assert_eq!(
        next.read(1 << 20).expect("read"),
        Some(b"one".to_vec()),
        "the next open reads the copy before"
    );
    assert!(!temporary.exists(), "and removes the temporary file");
}

// --- Copies kokeWM does not use. ---

/// The copy of [`user_and_default`] as written.
fn written_copy(state: &Path) -> Vec<u8> {
    let mut copy = open(state);
    let mut source = Source::default();
    source.batch(&user_and_default());
    copy.write(&source).expect("the default stage taken");
    std::fs::read(file_of(state)).expect("a file")
}

fn reads_nothing(state: &Path, bytes: &[u8], what: &str) {
    std::fs::write(file_of(state), bytes).expect("written");
    let copy = open(state);
    assert!(copy.restored.now.is_none(), "{what}: no now stage");
    assert!(copy.restored.default.is_none(), "{what}: no default stage");
    assert!(copy.last_good.default_stage().is_none(), "{what}");
    assert_eq!(copy.last_good.counts().unusable, 1, "{what}: told once");
}

#[test]
fn a_broken_copy_is_not_used() {
    let state = state_dir();
    let good = written_copy(state.path());
    let mut flipped = good.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    reads_nothing(state.path(), &flipped, "a sha256 that does not match");
    reads_nothing(state.path(), &good[..good.len() - 7], "cut short");
    reads_nothing(state.path(), &good[..HEADER - 1], "cut in its header");
    let mut magic = good.clone();
    magic[0] ^= 1;
    reads_nothing(state.path(), &magic, "another file");
    reads_nothing(state.path(), &[], "empty");
    std::fs::write(file_of(state.path()), &good).expect("written");
    assert!(
        open(state.path()).restored.default.is_some(),
        "the good one is"
    );
}

#[test]
fn a_copy_of_another_format_or_stage_is_not_used() {
    let state = state_dir();
    let good = written_copy(state.path());
    assert_eq!(good[8..12], FORMAT.to_le_bytes());
    assert_eq!(good[12..16], STAGE.to_le_bytes());
    let mut format = good.clone();
    format[8..12].copy_from_slice(&(FORMAT + 1).to_le_bytes());
    reads_nothing(state.path(), &format, "another format");
    let mut stage = good.clone();
    stage[12..16].copy_from_slice(&(STAGE + 1).to_le_bytes());
    reads_nothing(state.path(), &stage, "another stage of the contract");
}

#[test]
fn a_copy_is_read_through_the_host_s_checks() {
    let state = state_dir();
    let ui = state.path().join("ui");
    std::fs::create_dir_all(&ui).expect("made");
    let set = |slots: Vec<UiDeclare>, images: Vec<DeclareImage>| StageSet {
        slots: slots.into_iter().map(StageSlot::from).collect(),
        images,
    };
    let decl = |slot: u32, decoration: UiDecoration| UiDeclare {
        slot: UiSlotId(slot),
        kind: Some(UiSlotKind::Decoration(decoration)),
        revision: 1,
    };
    let default = format::encode_stage(&set(vec![decl(2, default_decoration())], Vec::new()))
        .expect("encoded");
    let picture = image(2, 3);
    let mut forged = picture.clone();
    forged.rgba[0] ^= 1;
    let mut two_defaults = default_decoration();
    two_defaults.root.id = UiNodeId(77);
    let cases: Vec<(&str, StageSet)> = vec![
        (
            "an image it does not hold",
            set(vec![decl(1, bar_with_image(20, &picture.key))], Vec::new()),
        ),
        (
            "an image whose key is not its hash",
            set(
                vec![decl(1, bar_with_image(20, &picture.key))],
                vec![forged],
            ),
        ),
        (
            "two slots of the default package",
            set(
                vec![decl(1, default_decoration()), decl(2, two_defaults)],
                Vec::new(),
            ),
        ),
        (
            "a revision of 0",
            set(
                vec![UiDeclare {
                    revision: 0,
                    ..decl(1, bar(20))
                }],
                Vec::new(),
            ),
        ),
        (
            "a slot forgotten",
            set(
                vec![UiDeclare {
                    kind: None,
                    ..decl(1, bar(20))
                }],
                Vec::new(),
            ),
        ),
    ];
    for (what, now) in cases {
        let now = format::encode_stage(&now).expect("encoded");
        std::fs::write(
            file_of(state.path()),
            format::file(Some(&now), Some(&default)),
        )
        .expect("written");
        let copy = open(state.path());
        assert!(
            copy.restored.now.is_none(),
            "{what}: the now stage is not used"
        );
        assert!(
            copy.restored.default.is_some(),
            "{what}: the default stage is checked alone"
        );
        assert_eq!(copy.last_good.counts().unusable, 1, "{what}");
    }
    let not_marked = UiDecoration {
        default_package: false,
        ..default_decoration()
    };
    let now = format::encode_stage(&set(vec![decl(1, bar(20))], Vec::new())).expect("encoded");
    let default = format::encode_stage(&set(vec![decl(2, not_marked)], Vec::new())).expect("e");
    std::fs::write(
        file_of(state.path()),
        format::file(Some(&now), Some(&default)),
    )
    .expect("written");
    let copy = open(state.path());
    assert!(copy.restored.now.is_some());
    assert!(
        copy.restored.default.is_none(),
        "a default stage must hold its condition when read too"
    );
}

#[test]
fn an_unwritable_directory_holds_no_copy() {
    let state = state_dir();
    let good = written_copy(state.path());
    let ui = state.path().join("ui");
    std::fs::write(file_of(state.path()), &good).expect("written");
    std::fs::set_permissions(&ui, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    let mut copy = open(state.path());
    std::fs::set_permissions(&ui, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    assert!(copy.restored.now.is_none() && copy.restored.default.is_none());
    assert!(copy.writes.0.borrow().writer.is_none(), "no writer");
    let mut source = Source::default();
    source.batch(&user_and_default());
    let now = copy.now();
    copy.last_good.changed(now);
    assert_eq!(copy.last_good.deadline(), None, "nothing to write to");
    copy.advance(Duration::from_secs(2));
    let now = copy.now();
    assert!(copy.last_good.poll(now, &source).is_none());
    assert!(copy.last_good.counts().disabled);
    assert_eq!(std::fs::read(file_of(state.path())).expect("kept"), good);

    let none = open_with(None, PLAN);
    assert!(
        none.last_good.counts().disabled,
        "no state directory at all"
    );
}

// --- Stages past the cap, and the default stage's condition. ---

#[test]
fn a_stage_past_the_cap_keeps_the_copy_before() {
    let state = state_dir();
    let limits = Limits {
        file_bytes: 64 * 1024,
        ..PLAN
    };
    let mut copy = open_with(Some(state.path()), limits);
    let mut source = Source::default();
    source.batch(&user_and_default());
    copy.write(&source).expect("taken");
    let before_now = slots(
        &open_with(Some(state.path()), limits)
            .restored
            .now
            .expect("written")
            .declarations,
    );

    let big = image(130, 1);
    assert!(
        big.rgba.len() as u64 > limits.file_bytes,
        "an image past the cap"
    );
    source.images.push(big.clone());
    let mut heavy = default_decoration();
    heavy
        .root
        .children
        .push(node(99, UiContent::ImageKey(big.key.clone())));
    source.batch(&[
        declare(1, 2, Some(bar_with_image(30, &big.key))),
        declare(2, 2, Some(heavy)),
    ]);
    assert!(copy.write(&source).is_none(), "the default stage kept");
    assert_eq!(copy.last_good.counts().too_large, 2, "both stages");
    let after = open_with(Some(state.path()), limits);
    assert_eq!(
        slots(&after.restored.now.expect("kept").declarations),
        before_now,
        "the now stage before"
    );
    assert_eq!(
        slots(&after.restored.default.expect("kept").checked.declarations),
        [(UiSlotId(2), 1, default_decoration())]
    );

    // One stage that fits is written though the other does not.
    source.batch(&[declare(2, 3, Some(default_decoration()))]);
    assert!(copy.write(&source).is_some(), "the default stage taken");
    assert_eq!(
        copy.last_good.counts().too_large,
        3,
        "the now stage still past it"
    );
    let after = open_with(Some(state.path()), limits);
    assert_eq!(
        slots(&after.restored.now.expect("kept").declarations),
        before_now
    );
    assert_eq!(
        slots(
            &after
                .restored
                .default
                .expect("written")
                .checked
                .declarations
        ),
        [(UiSlotId(2), 3, default_decoration())]
    );

    // Then the now stage fits again.
    source.batch(&[declare(1, 4, Some(bar(40)))]);
    copy.write(&source);
    let after = open_with(Some(state.path()), limits);
    assert_eq!(
        slots(&after.restored.now.expect("written").declarations)[0].2,
        bar(40)
    );
}

#[test]
fn images_past_sixteen_mib_do_not_fit_the_plan_s_cap() {
    // 65 images of 256 by 256 are over 16 MiB, under the store's 64 MiB.
    let images: Vec<DeclareImage> = (0..65).map(|i| image(256, i)).collect();
    let mut d = bar(20);
    for (i, picture) in images.iter().enumerate() {
        d.root.children[0].children.push(node(
            100 + u32::try_from(i).expect("few"),
            UiContent::ImageKey(picture.key.clone()),
        ));
    }
    let mut source = Source {
        images,
        ..Source::default()
    };
    source.batch(&[declare(1, 1, Some(d))]);
    let set = StageSet::now_of(&source.ui, &source).expect("every image held");
    let bytes = format::encode_stage(&set).expect("encoded");
    assert!(bytes.len() as u64 > Limits::PLAN.file_bytes);
    assert!(!format::fits(Some(&bytes), None, Limits::PLAN.file_bytes));
    assert!(format::fits(
        None,
        Some(&[0; 1024]),
        Limits::PLAN.file_bytes
    ));
}

fn without_role(decoration: &mut UiDecoration, role: UiRole) {
    fn strip(node: &mut UiNode, role: UiRole) {
        if node.role == Some(role) {
            node.role = None;
        }
        node.children.iter_mut().for_each(|c| strip(c, role));
    }
    strip(&mut decoration.root, role);
}

#[test]
fn only_a_default_package_that_holds_its_condition_is_the_default_stage() {
    let tree = default_stage::check(&default_decoration()).expect("the default package holds");
    assert_eq!(tree.len(), 8);

    let unmarked = UiDecoration {
        default_package: false,
        ..default_decoration()
    };
    assert_eq!(
        default_stage::check(&unmarked).err(),
        Some(NotDefault::NotMarked)
    );
    let matched = UiDecoration {
        window_match: Some(WindowMatch {
            app_id: "foot".into(),
            roles: Vec::new(),
        }),
        ..default_decoration()
    };
    assert_eq!(
        default_stage::check(&matched).err(),
        Some(NotDefault::Matched)
    );
    for role in [UiRole::Close, UiRole::ResizeEdge, UiRole::Title] {
        let mut d = default_decoration();
        without_role(&mut d, role);
        assert!(
            matches!(default_stage::check(&d), Err(NotDefault::NoRole(_))),
            "without {role:?}"
        );
    }
    // Move instead of the title's role still moves.
    let mut moved = default_decoration();
    moved.root.children[0].role = Some(UiRole::Move);
    default_stage::check(&moved).expect("a move role is a move");
    // A close button only some combinations have.
    let mut sometimes = default_decoration();
    let close = sometimes.root.children[0]
        .children
        .iter_mut()
        .find(|n| n.role == Some(UiRole::Close))
        .expect("the close button");
    close.present = Some(koke_policy::contract::ui::UiMask::of([0, 1]));
    assert!(matches!(
        default_stage::check(&sometimes),
        Err(NotDefault::NotAlways(_))
    ));
    // A close button of no size is never hit.
    let mut hidden = default_decoration();
    let close = hidden.root.children[0]
        .children
        .iter_mut()
        .find(|n| n.role == Some(UiRole::Close))
        .expect("the close button");
    close.style = Some(UiStyle {
        width: Some(koke_policy::contract::ui::UiLength::Px(0.0)),
        ..close.style.clone().unwrap_or_default()
    });
    assert!(matches!(
        default_stage::check(&hidden),
        Err(NotDefault::NoHit { .. })
    ));
}

#[test]
fn a_default_package_that_does_not_hold_keeps_the_default_stage_before() {
    let state = state_dir();
    let mut copy = open(state.path());
    let mut source = Source::default();
    source.batch(&user_and_default());
    let first = copy.write(&source).expect("taken");
    let mut broken = default_decoration();
    without_role(&mut broken, UiRole::Close);
    source.batch(&[declare(2, 2, Some(broken))]);
    assert!(copy.write(&source).is_none(), "not taken");
    assert_eq!(copy.last_good.counts().not_default, 1);
    assert!(Arc::ptr_eq(
        &copy.last_good.default_stage().expect("kept").tree,
        &first.tree
    ));
    let again = open(state.path());
    assert_eq!(
        slots(&again.restored.default.expect("kept").checked.declarations),
        [(UiSlotId(2), 1, default_decoration())]
    );
    assert_eq!(
        slots(&again.restored.now.expect("written").declarations)[1].1,
        2,
        "the now stage has the slot as the policy declared it"
    );
}

// --- The writes: a second's coalescing, one at a time, in order. ---

#[test]
fn writes_wait_a_second_go_one_at_a_time_and_in_order() {
    let state = state_dir();
    let mut copy = open(state.path());
    let mut source = Source::default();
    source.batch(&user_and_default());
    let t0 = copy.now();
    assert_eq!(copy.last_good.deadline(), None, "nothing changed");
    copy.last_good.changed(t0);
    assert_eq!(
        copy.last_good.deadline(),
        Some(after(t0, Duration::from_secs(1)))
    );
    copy.advance(Duration::from_millis(600));
    let now = copy.now();
    copy.last_good.changed(now);
    copy.last_good.poll(now, &source);
    assert_eq!(
        copy.writes.numbers(),
        Vec::<u64>::new(),
        "a second after the first change"
    );
    assert_eq!(
        copy.last_good.deadline(),
        Some(after(t0, Duration::from_secs(1)))
    );

    copy.advance(Duration::from_millis(400));
    let now = copy.now();
    copy.last_good.poll(now, &source);
    assert_eq!(
        copy.writes.numbers(),
        [1],
        "the changes of the second, in one write"
    );

    // While it is in flight, a newer change waits for it, and only the latest set goes.
    source.batch(&[declare(1, 2, Some(bar(21)))]);
    copy.last_good.changed(now);
    source.batch(&[declare(1, 3, Some(bar(22)))]);
    copy.last_good.changed(now);
    copy.advance(Duration::from_secs(2));
    let now = copy.now();
    copy.last_good.poll(now, &source);
    assert_eq!(copy.writes.numbers(), [1], "one write in flight");
    assert_eq!(copy.writes.run(), 1);
    copy.last_good.poll(now, &source);
    assert_eq!(
        copy.writes.numbers(),
        [2],
        "the next, after the first is done"
    );
    copy.writes.run();
    copy.last_good.poll(now, &source);
    assert_eq!(copy.last_good.counts().writes, 2);
    let again = open(state.path());
    assert_eq!(
        slots(&again.restored.now.expect("written").declarations)[0].2,
        bar(22),
        "the latest set"
    );

    // A change that leaves the copy as it is writes nothing.
    copy.last_good.changed(now);
    copy.advance(Duration::from_secs(1));
    let now = copy.now();
    copy.last_good.poll(now, &source);
    assert_eq!(copy.writes.numbers(), Vec::<u64>::new());
    assert_eq!(copy.last_good.deadline(), None);
}

/// While a write is in flight, the loop looks for its end a second after it last looked:
/// never at a deadline already past (the loop would wake at once, again and again, while a
/// slow write lasts), and not only when something else wakes it (the default stage taken).
#[test]
fn a_write_in_flight_is_looked_for_a_second_later() {
    let state = state_dir();
    let mut copy = open(state.path());
    let mut source = Source::default();
    source.batch(&user_and_default());
    copy.last_good.changed(copy.now());
    copy.advance(Duration::from_secs(1));
    let sent = copy.now();
    copy.last_good.poll(sent, &source);
    assert_eq!(copy.writes.numbers(), [1]);
    assert_eq!(
        copy.last_good.deadline(),
        Some(after(sent, Duration::from_secs(1))),
        "nothing waits, yet the write's end is looked for"
    );

    source.batch(&[declare(1, 2, Some(bar(21)))]);
    copy.last_good.changed(sent);
    copy.advance(Duration::from_secs(3));
    let now = copy.now();
    assert_eq!(copy.last_good.poll(now, &source).map(|_| ()), None);
    assert_eq!(copy.writes.numbers(), [1], "still in flight");
    assert_eq!(
        copy.last_good.deadline(),
        Some(after(now, Duration::from_secs(1))),
        "past its due, the change waits for the next look"
    );

    copy.writes.run();
    copy.advance(Duration::from_secs(1));
    let now = copy.now();
    assert!(
        copy.last_good.poll(now, &source).is_some(),
        "the default stage taken"
    );
    assert_eq!(
        copy.writes.numbers(),
        [2],
        "the waiting change goes at once"
    );
}

/// The now stage of `job`'s set, as its slots.
fn job_slots(job: &Job) -> Vec<(UiSlotId, u32)> {
    job.now
        .as_ref()
        .expect("a whole now stage")
        .slots
        .iter()
        .map(|d| (d.slot, d.revision))
        .collect()
}

/// CP-M6-3 G2-01 (J-4366): the policy's UI becomes kokeWM's own without a batch of the
/// host's (a handover, GiveUp, a welcome of a host without one empty it) within the second
/// after a change: the write due takes the host's sets of the moment before, also when it
/// waits for one in flight, not the empty ones of the moment it goes.
#[test]
fn a_due_write_keeps_the_host_s_sets_from_before_kokewm_s_own_ui() {
    let state = state_dir();
    let mut copy = open(state.path());
    let mut source = Source::default();
    source.batch(&user_and_default());
    copy.last_good.changed(copy.now());
    copy.advance(Duration::from_millis(500));
    copy.last_good.freeze(&source);
    let declared = std::mem::take(&mut source.ui);
    copy.advance(Duration::from_millis(500));
    copy.last_good.poll(copy.now(), &source);
    {
        let manual = copy.writes.0.borrow();
        let [job] = manual.jobs.as_slice() else {
            panic!("one write, not {}", manual.jobs.len());
        };
        assert_eq!(
            job_slots(job),
            [(UiSlotId(1), 1), (UiSlotId(2), 1)],
            "the host's last sets, not kokeWM's own (none)"
        );
        assert!(job.default.is_some(), "the default package's slot too");
    }
    copy.writes.run();
    copy.last_good.poll(copy.now(), &source);

    // A write in flight: the change after it waits, and the freeze keeps its sets too.
    source.ui = declared;
    source.batch(&[declare(1, 2, Some(bar(21)))]);
    copy.last_good.changed(copy.now());
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    assert_eq!(copy.writes.numbers(), [2]);
    source.batch(&[declare(1, 3, Some(bar(22)))]);
    copy.last_good.changed(copy.now());
    copy.last_good.freeze(&source);
    let declared = std::mem::take(&mut source.ui);
    copy.last_good.freeze(&source);
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    copy.writes.run();
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    assert_eq!(
        copy.writes
            .0
            .borrow()
            .jobs
            .iter()
            .map(job_slots)
            .collect::<Vec<_>>(),
        [vec![(UiSlotId(1), 3), (UiSlotId(2), 1)]],
        "the sets before the first freeze; a second one (GiveUp after a handover) keeps them"
    );
    copy.writes.run();
    copy.last_good.poll(copy.now(), &source);

    // A batch of the host's after the freeze is the newest: the due write takes it.
    source.ui = declared;
    source.batch(&[declare(1, 4, Some(bar(23)))]);
    copy.last_good.changed(copy.now());
    copy.last_good.freeze(&source);
    source.ui = UiDeclarations::default();
    source.batch(&[declare(3, 1, Some(bar(24)))]);
    copy.last_good.changed(copy.now());
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    assert_eq!(
        copy.writes
            .0
            .borrow()
            .jobs
            .iter()
            .map(job_slots)
            .collect::<Vec<_>>(),
        [vec![(UiSlotId(3), 1)]],
        "the next host's batch"
    );

    // Nothing due: a freeze keeps nothing, and the next write is the source's of its moment.
    copy.writes.run();
    copy.last_good.poll(copy.now(), &source);
    copy.last_good.freeze(&source);
    source.batch(&[declare(3, 2, Some(bar(25)))]);
    copy.last_good.changed(copy.now());
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    assert_eq!(
        copy.writes
            .0
            .borrow()
            .jobs
            .iter()
            .map(job_slots)
            .collect::<Vec<_>>(),
        [vec![(UiSlotId(3), 2)]]
    );
}

#[test]
fn the_writer_thread_writes_off_the_loop() {
    let state = state_dir();
    let (mut last_good, _) = LastGood::open(Some(state.path()), &Census::default(), PLAN);
    let mut source = Source::default();
    source.batch(&user_and_default());
    let t = MonoTime::from_since_origin(Duration::from_secs(3));
    last_good.changed(t);
    let mut now = after(t, Duration::from_secs(1));
    let mut taken = None;
    for _ in 0..500 {
        if let Some(stage) = last_good.poll(now, &source) {
            taken = Some(stage);
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        now = after(now, Duration::from_millis(10));
    }
    assert!(
        taken.is_some(),
        "the thread wrote the copy and took the default stage"
    );
    assert!(file_of(state.path()).exists());
}

// --- The lifetime stages (m6-plan 4.3a's row; ADR-031 decision 11's note). ---

/// A layout worker never used: every tree here lays out in the frame.
struct InFrame;

impl LayoutRunner for InFrame {
    fn request(
        &self,
        _: EntityKey,
        _: u64,
        _: crate::app::ui::layouts::job::RevisionJob,
    ) -> Result<(), koke_ui::LayoutWorkerError> {
        panic!("the trees here lay out in the frame")
    }

    fn release(&self, _: &EntityKey) {}

    fn cancel(&self, _: &EntityKey) {}

    fn poll(
        &self,
    ) -> Vec<koke_ui::LayoutDone<EntityKey, crate::app::ui::layouts::job::BuiltRevision>> {
        Vec::new()
    }
}

/// kokeWM's decorations as the app composes them: the policy's declarations, the windows'
/// decorations and the copy's stages.
struct App {
    declarations: Declarations,
    ui: UiWindows<u32>,
    clock: ManualClock,
}

impl App {
    /// kokeWM starts with what the copy restored (`Restored`'s table).
    fn start(restored: Restored) -> Self {
        let mut app = Self {
            declarations: Declarations::new(PolicyBindings::new(
                crate::input::table::BindingTable::new(crate::input::binding::ModKey::Super),
            )),
            ui: UiWindows::default(),
            clock: ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(1))),
        };
        if let Some(ui) = restored.start() {
            app.declarations.declare_ui(ui);
        }
        app.ui
            .set_own(restored.default.as_ref().map(|d| Arc::clone(&d.tree)));
        app.follow();
        app
    }

    /// The windows follow the declarations; every configure they ask for is acked and
    /// committed at once.
    fn follow(&mut self) {
        let now = self.clock.now();
        self.ui.declarations(self.declarations.ui(), now);
        for serial in 1.. {
            let ran = self.ui.run(&self.clock, &InFrame, &FixedAdvance::default());
            if ran.configures.is_empty() {
                break;
            }
            assert!(serial < 8, "the configures settle");
            for w in ran.configures {
                self.ui.configured(w, serial, now);
                self.ui.committed(w, serial);
            }
        }
    }

    fn map(&mut self, n: u32, insets: koke_ui::Insets) {
        self.ui.map(
            window(n),
            &Mapped {
                app_id: "foot",
                title: "t",
                dialog: false,
                xwayland: false,
                decorated: true,
                size: WindowSize {
                    width: 300,
                    height: 200,
                },
                states: crate::app::ui::atoms::WindowStates::default(),
                insets,
            },
        );
        self.follow();
    }

    /// What window `n` shows: its slot, kokeWM's own (the default stage) or the emergency
    /// frame.
    fn shows(&self, n: u32) -> &'static str {
        match self.ui.shown(window(n)) {
            Some(Shown::Decorated {
                declared: Some(_), ..
            }) => "the policy's slot",
            Some(Shown::Decorated { declared: None, .. }) => "the default stage",
            Some(Shown::Emergency) => "the emergency frame",
            other => panic!("{other:?}"),
        }
    }

    fn top(&self, n: u32) -> u32 {
        self.ui.insets(window(n)).top
    }
}

fn restored_of(changes: &[UiChange]) -> (tempfile::TempDir, Restored) {
    let state = state_dir();
    let mut copy = open(state.path());
    let mut source = Source::default();
    source.batch(changes);
    copy.write(&source);
    drop(copy);
    let again = open(state.path());
    (state, again.restored)
}

#[test]
fn kokewm_starts_on_the_now_stage_before_any_host() {
    let (_state, restored) = restored_of(&user_and_default());
    let mut app = App::start(restored);
    app.map(1, koke_ui::Insets::default());
    assert_eq!(app.shows(1), "the policy's slot");
    assert_eq!(app.top(1), 20, "the user's tree");
}

#[test]
fn reset_give_up_hand_over_and_the_second_stage_draw_the_default_stage() {
    let (_state, restored) = restored_of(&user_and_default());
    for scene in ["Reset", "GiveUp", "hand over", "a host of the second stage"] {
        let mut app = App::start(restored.clone());
        app.map(1, koke_ui::Insets::default());
        assert_eq!(app.shows(1), "the policy's slot");
        match scene {
            "Reset" => {
                let world = crate::app::ui::test_support::world(&[]);
                let taken = app.declarations.take_ui(
                    &[UiChange::Reset],
                    &world,
                    &|_: &[u8]| true,
                    &(),
                    koke_time::MonoTime::ORIGIN,
                );
                assert!(taken.changed);
            }
            "GiveUp" => app.declarations.give_up(),
            "hand over" => app.declarations.hand_over(),
            _ => assert!(app.declarations.builtin_ui()),
        }
        app.follow();
        assert_eq!(app.shows(1), "the default stage", "{scene}");
        assert_eq!(app.top(1), 28, "{scene}");
    }
}

#[test]
fn handing_the_policy_back_draws_the_host_s_tree_again() {
    let (_state, restored) = restored_of(&user_and_default());
    let mut app = App::start(restored);
    app.map(1, koke_ui::Insets::default());
    app.declarations.hand_over();
    app.follow();
    assert_eq!(app.shows(1), "the default stage");
    let held = app.declarations.hand_back().expect("handed over");
    app.declarations.declare_ui(held.ui);
    app.follow();
    assert_eq!(app.shows(1), "the policy's slot");
}

#[test]
fn with_no_stage_kokewm_draws_the_emergency_frame() {
    let state = state_dir();
    let copy = open(state.path());
    let mut app = App::start(copy.restored);
    app.map(1, crate::app::ui::emergency::INSETS);
    assert_eq!(app.shows(1), "the emergency frame");
    assert_eq!(app.top(1), 28);

    // A copy with a now stage and no default stage: the now stage, and the emergency frame
    // for what no slot matches (and after a GiveUp).
    let (_state, restored) = restored_of(&[declare(1, 1, Some(bar(20)))]);
    assert!(restored.default.is_none());
    let mut app = App::start(restored);
    app.map(1, koke_ui::Insets::default());
    assert_eq!(app.shows(1), "the policy's slot");
    app.declarations.give_up();
    app.follow();
    assert_eq!(app.shows(1), "the emergency frame");
}

// --- The main loop's share (J-4380). ---

/// J-4821 (J-4380 (1)): a due write whose sets are the ones sent last copies nothing of the
/// source's (no image's pixels) and writes nothing; one whose slots changed copies each image
/// once, and the job is the sets compared next.
#[test]
fn a_due_write_of_the_sets_sent_copies_no_image() {
    let picture = image(16, 7);
    let mut source = Source {
        images: vec![picture.clone()],
        ..Source::default()
    };
    source.batch(&[declare(1, 1, Some(bar_with_image(20, &picture.key)))]);
    let state = state_dir();
    let mut copy = open(state.path());
    assert_eq!(copy.write(&source).map(|_| ()), None);
    assert_eq!(
        source.asked.get(),
        1,
        "the first write copies the image once"
    );

    let now = copy.now();
    copy.last_good.changed(now);
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    assert_eq!(copy.writes.run(), 0, "the same sets are not written again");
    assert_eq!(source.asked.get(), 1, "nor are their images copied");

    source.batch(&[declare(1, 1, Some(bar_with_image(30, &picture.key)))]);
    assert_eq!(copy.write(&source).map(|_| ()), None);
    assert_eq!(source.asked.get(), 2, "new sets copy the image once");
    let copy = open(state.path());
    assert_eq!(
        copy.restored.now.as_ref().map(|r| slots(&r.declarations)),
        Some(slots(&source.ui))
    );
}

/// J-5008: a hand-over's freeze while the host's sets are the ones sent last freezes those,
/// shared (no image's pixels copied), and the due write tells them by identity and writes
/// nothing; a freeze after a change makes the host's sets of its moment.
#[test]
fn a_hand_over_freezes_the_sets_sent_shared() {
    let picture = image(16, 7);
    let mut source = Source {
        images: vec![picture.clone()],
        ..Source::default()
    };
    source.batch(&[declare(1, 1, Some(bar_with_image(20, &picture.key)))]);
    let state = state_dir();
    let mut copy = open(state.path());
    assert_eq!(copy.write(&source).map(|_| ()), None);
    assert_eq!(source.asked.get(), 1);

    copy.last_good.changed(copy.now());
    copy.last_good.freeze(&source);
    assert_eq!(source.asked.get(), 1, "the frozen sets are the ones sent");
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    assert_eq!(copy.writes.run(), 0, "nothing is written");

    source.batch(&[declare(1, 2, Some(bar_with_image(30, &picture.key)))]);
    copy.last_good.changed(copy.now());
    copy.last_good.freeze(&source);
    assert_eq!(source.asked.get(), 2, "the host's new sets are made");
    source.ui = UiDeclarations::default();
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    assert_eq!(copy.writes.run(), 1, "and written");
    let copy = open(state.path());
    let restored = copy.restored.now.as_ref().expect("written");
    let revisions: Vec<(UiSlotId, u32)> = slots(&restored.declarations)
        .into_iter()
        .map(|(slot, revision, _)| (slot, revision))
        .collect();
    assert_eq!(revisions, [(UiSlotId(1), 2)]);
}

/// J-5008: sets and slots are told the same by identity before they are compared: a tree
/// that is not equal to itself (a number that is not one; never declared) is the same `Arc`.
#[test]
fn sets_and_slots_are_told_by_identity_first() {
    let mut d = bar(20);
    d.root.style = Some(UiStyle {
        opacity: Some(f32::NAN),
        ..UiStyle::default()
    });
    let tree = Arc::new(d);
    let slot = StageSlot {
        slot: UiSlotId(1),
        revision: 1,
        decoration: Some(Arc::clone(&tree)),
    };
    let apart = StageSlot {
        decoration: Some(Arc::new(UiDecoration::clone(&tree))),
        ..slot.clone()
    };
    assert_eq!(slot, slot.clone(), "the same tree");
    assert_ne!(slot, apart, "a copy is compared, and differs");
    let set = |slot: &StageSlot| {
        Arc::new(StageSet {
            slots: vec![slot.clone()],
            images: Vec::new(),
        })
    };
    let sent = (Some(set(&apart)), None);
    assert!(super::same(&sent, &sent.clone()), "the same set");
    assert!(
        super::same(&(Some(set(&slot)), None), &(Some(set(&slot)), None)),
        "sets apart of the same tree"
    );
    assert!(
        !super::same(&(Some(set(&slot)), None), &(Some(set(&apart)), None)),
        "a copy of the tree is compared"
    );
    assert!(!super::same(&sent, &(None, None)));
    assert!(super::same(&(None, None), &(None, None)));
}

/// J-4380 (I4-2's measure; judgment-log J-4997): a due write's sets share the slots' trees
/// with the policy's declarations (nothing of a tree is copied on the main loop), and a due
/// poll after a batch that left them is told they are the sets sent by the trees' identity.
#[test]
fn a_due_write_shares_the_slots_trees() {
    let mut source = Source::default();
    source.batch(&[declare(1, 1, Some(bar(20))), declare(2, 1, Some(bar(30)))]);
    let state = state_dir();
    let mut copy = open(state.path());
    let now = copy.now();
    copy.last_good.changed(now);
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    let job = copy.writes.0.borrow().jobs[0].now.clone().expect("whole");
    let shared: Vec<_> = source
        .ui
        .shared_slots()
        .map(|(_, _, t)| Arc::clone(t))
        .collect();
    assert_eq!(job.slots.len(), 2);
    for (slot, tree) in job.slots.iter().zip(&shared) {
        assert!(
            slot.decoration
                .as_ref()
                .is_some_and(|d| Arc::ptr_eq(d, tree)),
            "the job holds the declarations' tree"
        );
    }
    assert_eq!(copy.writes.run(), 1);
    copy.last_good.poll(copy.now(), &source);

    // A batch of the same trees again: new `Arc`s, the same sets, still not written.
    source.batch(&[declare(1, 1, Some(bar(20))), declare(2, 1, Some(bar(30)))]);
    let now = copy.now();
    copy.last_good.changed(now);
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    assert_eq!(copy.writes.run(), 0, "the same sets are not written again");

    // J-5005: the trees told the sets sent are held; the next due poll is told so by them,
    // and a patch's new tree is still a change.
    let now = copy.now();
    copy.last_good.changed(now);
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    assert_eq!(copy.writes.run(), 0, "nor after the next batch");
    source.batch(&[patch(
        2,
        1,
        None,
        None,
        vec![UiOp::SetStyle(UiSetStyle {
            id: UiNodeId(3),
            state: UiStyleState::Base,
            style: Some(UiStyle {
                opacity: Some(0.5),
                ..UiStyle::default()
            }),
        })],
    )]);
    let now = copy.now();
    copy.last_good.changed(now);
    copy.advance(Duration::from_secs(1));
    copy.last_good.poll(copy.now(), &source);
    assert_eq!(copy.writes.run(), 1, "a patched slot is written");
    copy.last_good.poll(copy.now(), &source);
    let restored = open(state.path()).restored.now.expect("written");
    assert_eq!(slots(&restored.declarations), slots(&source.ui));
}

/// J-4380 (1)'s measure (ignored: run by name with `--ignored --nocapture`, in a release
/// build): the loop's `poll` that sends the sets, for the two largest copies the plan's caps
/// let through: one slot of 4096 nodes, 63 of them naming images of 256 by 256 (15.75 MiB of
/// pixels), and eight slots of 4096 nodes each (32,768, the declarations' whole budget: I4-2,
/// J-4979), no image. Each is taken whole, its copy fits the file's 16 MiB and reads back,
/// and the sets made on the main loop (the slots' trees shared, each image's pixels copied)
/// are compared with the sets sent before (the job shares the sets; sets that are those sent
/// are told where they are, nothing copied: J-4821). Prints the thread's CPU time of the
/// first send, of the polls whose sets are those sent (compared, not sent) and of the send
/// after a patch of one slot (every other slot's tree the one sent before), and of the polls
/// after a batch that declares every slot again with the same trees and revisions (a host
/// that starts again: J-5005), and holds their lines: a poll that sends within one 144 Hz
/// frame (J-4821's), one that sends nothing within a loop's budget (J-4380's; ADR-031
/// decision 18), except the first after the trees are declared anew, which compares them once
/// and is held to the frame's line (J-5006).
#[test]
#[ignore = "a measurement (J-4380): run by name"]
fn the_poll_s_sets_cost_on_the_main_loop() {
    for (slot_count, images) in [(1, 63), (8, 0)] {
        let cost = poll_cost(slot_count, images);
        for (round, sent, took) in &cost.figures {
            eprintln!(
                "J-4380 poll, {slot_count} slots, {images} images, round {round}: {sent} \
                 written; the due poll took {took:?} of CPU"
            );
        }
        eprintln!(
            "J-4380 poll, {slot_count} slots, {images} images: the now stage is {} bytes",
            cost.bytes
        );
        assert_eq!(cost.figures[0].1, 1, "the first set is written");
        assert_eq!(cost.figures[1].1, 0, "the same sets are not written again");
        assert_eq!(cost.figures[3].1, 1, "the patched set is written");
        assert_eq!(
            cost.figures[4].1, 0,
            "the same trees declared anew are not written"
        );
        assert_eq!(cost.figures[5].1, 0, "nor are they after the next batch");
        assert_eq!(cost.figures[6].1, 0, "nor are they frozen for a hand-over");
        assert!(
            cost.bytes as u64 <= Limits::PLAN.file_bytes,
            "within the cap"
        );
        let frame = Duration::from_micros(6944);
        let budget = Duration::from_micros(868);
        for (round, sent, took) in &cost.figures {
            let line = if *sent == 0 && *round != 4 {
                budget
            } else {
                frame
            };
            assert!(
                *took <= line,
                "{slot_count} slots, {images} images, round {round}: {took:?} over {line:?}"
            );
        }
    }
}

/// How many images the last slot of [`poll_cost`]'s `slot_count` names (the first names `count`).
fn images_named(slot_count: u32, count: u8) -> usize {
    if slot_count == 1 {
        usize::from(count)
    } else {
        0
    }
}

/// What [`poll_cost`] measured.
struct PollCost {
    /// Each round's writes and the due poll's CPU time.
    figures: Vec<(u32, usize, Duration)>,
    /// The now stage's encoded size.
    bytes: usize,
}

/// Six due polls of [`the_poll_s_sets_cost_on_the_main_loop`]'s declarations: `slot_count`
/// slots of 4096 nodes each, the first naming `count` images; the fourth after a patch of the
/// last slot's last node (its revision kept: every other slot the same, the changed one told
/// only at its end); the fifth after a batch that declares every slot again as it is (new
/// trees, equal, of the same revisions), and the sixth after it with no batch of its own; the
/// seventh a hand-over's (frozen first: J-5008). Checks the declarations are taken whole and
/// the copy reads back as declared.
fn poll_cost(slot_count: u32, count: u8) -> PollCost {
    use rustix::time::{ClockId, clock_gettime};
    let cpu = || {
        let t = clock_gettime(ClockId::ThreadCPUTime);
        Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    };
    let images: Vec<DeclareImage> = (0..count).map(|i| image(256, i)).collect();
    let largest = |images: &[DeclareImage]| {
        let mut d = bar(20);
        for (i, picture) in images.iter().enumerate() {
            d.root.children[0].children.push(node(
                100 + u32::try_from(i).expect("few"),
                UiContent::ImageKey(picture.key.clone()),
            ));
        }
        let boxes = 4096 - 4 - images.len();
        for i in 0..boxes {
            d.root.children[0]
                .children
                .push(node(1000 + u32::try_from(i).expect("few"), UiContent::Box));
        }
        d
    };
    let changes: Vec<UiChange> = (1..=slot_count)
        .map(|slot| {
            let named = if slot == 1 { &images[..] } else { &[] };
            declare(slot, 1, Some(largest(named)))
        })
        .collect();
    let mut source = Source {
        images,
        ..Source::default()
    };
    source.batch(&changes);
    assert_eq!(
        slots(&source.ui).len(),
        slot_count as usize,
        "the declarations are taken"
    );
    let bytes = format::encode_stage(&StageSet::now_of(&source.ui, &source).expect("held"))
        .expect("encoded")
        .len();
    let state = state_dir();
    let mut copy = open(state.path());
    let mut figures = Vec::new();
    for round in 0..7 {
        if round == 4 {
            let again: Vec<UiChange> = source
                .ui
                .slots()
                .map(|(slot, revision, tree)| declare(slot.0, revision, Some(tree.clone())))
                .collect();
            source.batch(&again);
        }
        if round == 3 {
            let last =
                1000 + u32::try_from(4096 - 4 - images_named(slot_count, count)).expect("few") - 1;
            source.batch(&[patch(
                slot_count,
                1,
                None,
                None,
                vec![UiOp::SetStyle(UiSetStyle {
                    id: UiNodeId(last),
                    state: UiStyleState::Base,
                    style: Some(UiStyle {
                        opacity: Some(0.5),
                        ..UiStyle::default()
                    }),
                })],
            )]);
        }
        let now = copy.now();
        copy.last_good.changed(now);
        copy.advance(Duration::from_secs(1));
        let now = copy.now();
        let started = cpu();
        if round == 6 {
            copy.last_good.freeze(&source);
        }
        copy.last_good.poll(now, &source);
        let took = cpu() - started;
        let sent = copy.writes.run();
        copy.last_good.poll(now, &source);
        figures.push((round, sent, took));
    }
    let restored = open(state.path()).restored.now.expect("written");
    assert_eq!(
        slots(&restored.declarations),
        slots(&source.ui),
        "the copy reads back"
    );
    PollCost { figures, bytes }
}

// --- The stage kokeWM starts on, in its log (S11's s11-policy; m6-s11 2.1). ---

/// The copy read at kokeWM's start names, in kokewm's log, the stage its windows draw before
/// a host declares: the now stage, else the default stage, else the emergency frame; and
/// whether a default stage is kept (for GiveUp).
#[test]
fn the_stage_kokewm_starts_on_is_logged_as_the_copy_is_read() {
    use crate::testkit::log_capture::capture;
    const STARTS: &str = "kokeWM starts on a stage of its copy of the policy's UI";
    let stage_of = |state: &Path| {
        let (copy, log) = capture(|| open(state));
        drop(copy);
        let [line] = &log.lines(STARTS)[..] else {
            panic!("one line: {log:?}");
        };
        if line.field("stage") == Some("now") && line.field("default") == Some("true") {
            // The now stage's line, as S11's report reads it.
            crate::testkit::pinned_log::assert_pinned(line, &[]);
        }
        (
            line.field("stage").expect("a stage").to_owned(),
            line.field("default").expect("a default").to_owned(),
        )
    };
    let empty = state_dir();
    assert_eq!(stage_of(empty.path()), ("emergency".into(), "false".into()));
    let (both, _) = restored_of(&user_and_default());
    assert_eq!(stage_of(both.path()), ("now".into(), "true".into()));
    let (now_alone, _) = restored_of(&[declare(1, 1, Some(bar(20)))]);
    assert_eq!(stage_of(now_alone.path()), ("now".into(), "false".into()));
}

// --- M6's copy beside M7's declared copy (m7-plan 4.8: one state directory, two builds). ---

/// The declared copy's writes, run as they are sent.
struct Inline {
    writer: crate::app::declared_copy::writer::Writer,
    done: Vec<crate::app::declared_copy::writer::Done>,
}

impl crate::app::declared_copy::writer::Writes for Inline {
    fn send(&mut self, job: crate::app::declared_copy::writer::Job) -> bool {
        let done = self.writer.write(job);
        self.done.push(done);
        true
    }

    fn done(&mut self) -> Option<crate::app::declared_copy::writer::Done> {
        (!self.done.is_empty()).then(|| self.done.remove(0))
    }
}

/// An M7 run on `state`: kokeWM's declared copy written with a default package's effect.
fn m7_run(state: &Path) {
    use crate::app::declared_copy::tests::default_effect;
    use crate::app::declared_copy::tier::MarkAndSnapshot;
    use crate::app::declared_copy::{DeclaredCopy, DeclaredSource, Limits as CopyLimits};
    use crate::app::policy::declarations::effects::{EffectSet, ShapeOnly};
    let (mut copy, _) = DeclaredCopy::open_with(
        Some(state),
        CopyLimits::PLAN,
        &ShapeOnly,
        crate::app::declared_copy::Checks {
            simulations: &crate::app::policy::declarations::simulations::ShapeOnly,
            overviews: &crate::app::policy::declarations::overviews::ShapeOnly,
        },
        Box::new(MarkAndSnapshot),
        |writer| {
            Box::new(Inline {
                writer,
                done: Vec::new(),
            })
        },
    );
    let effects = EffectSet::of([default_effect(1, koke_policy::contract::Effect::Fade)]);
    let simulations = crate::app::policy::declarations::simulations::SimulationSet::default();
    let overviews = crate::app::policy::declarations::overviews::OverviewSet::default();
    let source = DeclaredSource {
        ui_shaders: &Vec::<[u8; 32]>::new(),
        rules: &[],
        effects: &effects,
        simulations: &simulations,
        overviews: &overviews,
        generation: 1,
        shaders: &[],
    };
    let start = MonoTime::from_since_origin(Duration::from_secs(1));
    copy.changed(start);
    let due = after(start, Duration::from_secs(1));
    assert!(copy.poll(due, source).is_none());
    assert!(copy.poll(due, source).is_some(), "the default tier written");
}

/// m7-plan 4.8: an M7 run writes its declared copy in a file of its own and leaves M6's copy
/// byte for byte as it was: an M6 build on the same state directory after it reads its own
/// copy unchanged (the frozen M6 tree, `target/session-m6`, shares one with M7's builds).
#[test]
fn an_m7_run_leaves_m6_s_copy_as_it_was() {
    let (state, before) = restored_of(&user_and_default());
    let bytes = std::fs::read(file_of(state.path())).expect("M6's copy");
    m7_run(state.path());
    assert!(
        state
            .path()
            .join(crate::app::declared_copy::PLACE.dir)
            .join(crate::app::declared_copy::PLACE.name)
            .exists(),
        "the declared copy written"
    );
    assert_eq!(
        std::fs::read(file_of(state.path())).expect("M6's copy"),
        bytes
    );
    let again = open(state.path());
    assert_eq!(again.restored.now, before.now);
    assert_eq!(
        again.restored.default.map(|d| d.checked.clone()),
        before.default.map(|d| d.checked.clone())
    );
    assert_eq!(again.last_good.counts().unusable, 0);
}

/// An M6 reader ignores an M7 copy safely: it never looks in the declared copy's directory,
/// and the declared copy's bytes where M6's copy is are not read (another magic: WARN, not
/// used), kokeWM starting on the emergency frame.
#[test]
fn m6_s_reader_ignores_an_m7_copy() {
    let state = state_dir();
    m7_run(state.path());
    let alone = open(state.path());
    assert!(alone.restored.now.is_none() && alone.restored.default.is_none());
    assert_eq!(alone.last_good.counts().unusable, 0, "not looked at");
    drop(alone);
    let declared = std::fs::read(
        state
            .path()
            .join(crate::app::declared_copy::PLACE.dir)
            .join(crate::app::declared_copy::PLACE.name),
    )
    .expect("the declared copy");
    std::fs::create_dir_all(state.path().join("ui")).expect("made");
    std::fs::write(file_of(state.path()), declared).expect("written");
    let m6 = open(state.path());
    assert!(m6.restored.now.is_none() && m6.restored.default.is_none());
    assert_eq!(m6.last_good.counts().unusable, 1);
    assert_eq!(m6.restored.stage(), "emergency");
}

mod stage3_reading;
