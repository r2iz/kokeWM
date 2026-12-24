// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: both protocols on the wire against the headless fixture, whose configuration switches
//! the blur.

use std::sync::Arc;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{get_children, with_states};
use tracing::Level;
use wayland_client::backend::WaylandError;

use super::region::CopiedRegion;
use super::{Asked, BackgroundEffectHandler as _, BlurRegion, asks_for_blur, blur_region};
use crate::config::Config;
use crate::testkit::client::{BlurRect, ClientError, ClientToplevel, TestClient};
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::testkit::log_capture::{CapturedLog, capture};

const EXT: &str = "ext_background_effect_manager_v1";
const KDE: &str = "org_kde_kwin_blur_manager";
/// `ext_background_effect_manager_v1.capability.blur`.
const BLUR: u32 = 1;

const A: BlurRect = (0, 0, 10, 10);
const B: BlurRect = (20, 0, 5, 7);

/// One rectangle more than a region may have.
fn too_many() -> Vec<BlurRect> {
    (0..1025).map(|i| (i * 2, 0, 1, 1)).collect()
}

/// A client's mapped window.
struct World {
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    surface: WlSurface,
}

impl World {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        let (_, record) = fixture.state().windows().iter().next().expect("a window");
        let surface = record.window().toplevel().expect("a toplevel").wl_surface();
        let surface = surface.clone();
        Self {
            fixture,
            client,
            toplevel,
            surface,
        }
    }

    fn roundtrip(&mut self) {
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    /// The window's blur once its requests so far are read.
    fn blur(&mut self) -> Option<BlurRegion> {
        self.roundtrip();
        blur_of(&self.surface)
    }

    /// The window's blur once it committed too.
    fn committed_blur(&mut self) -> Option<BlurRegion> {
        self.client.commit(self.toplevel).expect("a commit");
        self.blur()
    }

    fn switch(&mut self, enabled: bool) {
        switch(&mut self.fixture, enabled);
    }
}

fn switch(fixture: &mut Fixture, enabled: bool) {
    let mut config = Config::default();
    config.effects.client_blur.enabled = enabled;
    fixture.state_mut().use_config(config);
}

fn blur_of(surface: &WlSurface) -> Option<BlurRegion> {
    with_states(surface, blur_region)
}

fn blur_rects(rects: &[BlurRect]) -> Option<BlurRegion> {
    use smithay::utils::Rectangle;
    let rects = rects
        .iter()
        .map(|&(x, y, w, h)| Rectangle::new((x, y).into(), (w, h).into()))
        .collect();
    Some(BlurRegion::Rects(rects))
}

/// The interface and the code of the protocol error that ended the client.
fn protocol_error(world: &mut World) -> (String, u32) {
    match world.fixture.roundtrip(&mut world.client) {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
            (e.object_interface, e.code)
        }
        other => panic!("no protocol error: {other:?}"),
    }
}

#[test]
fn a_manager_is_told_the_capabilities_as_it_is_bound() {
    let mut world = World::new();
    assert_eq!(world.client.global_version(EXT), Some(1));
    let on = world.client.bind_background_effects().expect("a manager");
    world.roundtrip();
    assert_eq!(world.client.blur_capabilities(on), [BLUR]);

    world.switch(false);
    let off = world.client.bind_background_effects().expect("a manager");
    world.roundtrip();
    assert_eq!(world.client.blur_capabilities(off), [0]);
    let mut late = world.fixture.connect().expect("a client");
    assert_eq!(late.global_version(EXT), Some(1), "the global stays");
    let manager = late.bind_background_effects().expect("a manager");
    world.fixture.roundtrip(&mut late).expect("a roundtrip");
    assert_eq!(late.blur_capabilities(manager), [0]);
}

#[test]
fn every_manager_is_told_each_change_of_the_switch_and_one_gone_is_forgotten() {
    let mut world = World::new();
    let mut other = world.fixture.connect().expect("a client");
    let mut gone = world.fixture.connect().expect("a client");
    let first = world.client.bind_background_effects().expect("a manager");
    let second = world.client.bind_background_effects().expect("a manager");
    let destroyed = world.client.bind_background_effects().expect("a manager");
    let others = other.bind_background_effects().expect("a manager");
    gone.bind_background_effects().expect("a manager");
    world.roundtrip();
    world.fixture.roundtrip(&mut other).expect("a roundtrip");
    world.fixture.roundtrip(&mut gone).expect("a roundtrip");
    let held = |world: &mut World| {
        let effects = world.fixture.state_mut().background_effects();
        effects.managers.len()
    };
    assert_eq!(held(&mut world), 5);

    world.client.destroy_background_effects(destroyed);
    world.roundtrip();
    world.fixture.disconnect(gone).expect("disconnected");
    assert_eq!(held(&mut world), 3);

    for enabled in [false, false, true] {
        world.switch(enabled);
    }
    world.roundtrip();
    world.fixture.roundtrip(&mut other).expect("a roundtrip");
    let told = [BLUR, 0, BLUR];
    assert_eq!(world.client.blur_capabilities(first), told);
    assert_eq!(world.client.blur_capabilities(second), told);
    assert_eq!(world.client.blur_capabilities(destroyed), [BLUR]);
    assert_eq!(other.blur_capabilities(others), told);
}

#[test]
fn a_region_is_copied_and_applies_with_the_surfaces_commit() {
    let mut world = World::new();
    assert_eq!(world.committed_blur(), None);

    let set = |world: &mut World, rects: Option<&[BlurRect]>| {
        world
            .client
            .set_blur_region(world.toplevel, rects)
            .expect("asked");
    };
    set(&mut world, Some(&[A, B]));
    assert_eq!(world.blur(), None, "not committed");
    assert_eq!(world.committed_blur(), blur_rects(&[A, B]));
    assert_eq!(world.committed_blur(), blur_rects(&[A, B]), "it stays");

    set(&mut world, Some(&[B]));
    assert_eq!(world.blur(), blur_rects(&[A, B]), "not committed");
    assert_eq!(world.committed_blur(), blur_rects(&[B]));

    set(&mut world, None);
    assert_eq!(world.blur(), blur_rects(&[B]), "not committed");
    assert_eq!(world.committed_blur(), None, "a NULL region");

    set(&mut world, Some(&[A]));
    assert_eq!(world.committed_blur(), blur_rects(&[A]));
    set(&mut world, Some(&[]));
    assert_eq!(world.committed_blur(), None, "an empty region");
}

#[test]
fn an_effect_object_destroyed_takes_its_region_with_the_next_commit() {
    let mut world = World::new();
    let manager = world.client.bind_background_effects().expect("a manager");
    let effect = world
        .client
        .background_effect(manager, world.toplevel)
        .expect("an effect");
    world
        .client
        .set_effect_blur(effect, Some(&[A]))
        .expect("asked");
    world.client.destroy_background_effects(manager);
    assert_eq!(
        world.committed_blur(),
        blur_rects(&[A]),
        "the manager may go"
    );

    world.client.destroy_background_effect(effect);
    assert_eq!(world.blur(), blur_rects(&[A]), "not committed");
    assert_eq!(world.committed_blur(), None);
}

#[test]
fn a_surface_has_one_effect_object_at_a_time() {
    let mut world = World::new();
    let manager = world.client.bind_background_effects().expect("a manager");
    let make = |world: &mut World| {
        world
            .client
            .background_effect(manager, world.toplevel)
            .expect("an effect")
    };
    let first = make(&mut world);
    world.client.destroy_background_effect(first);
    let second = make(&mut world);
    world
        .client
        .set_effect_blur(second, Some(&[B]))
        .expect("asked");
    assert_eq!(world.committed_blur(), blur_rects(&[B]));

    make(&mut world);
    assert_eq!(
        protocol_error(&mut world),
        (EXT.to_owned(), 0),
        "background_effect_exists"
    );
}

#[test]
fn an_effect_object_whose_surface_is_gone_may_only_be_destroyed() {
    let mut world = World::new();
    let manager = world.client.bind_background_effects().expect("a manager");
    let mut effects = Vec::new();
    for _ in 0..2 {
        let toplevel = world.client.create_toplevel().expect("a toplevel");
        let effect = world.client.background_effect(manager, toplevel);
        effects.push(effect.expect("an effect"));
        world.client.destroy_toplevel(toplevel).expect("destroyed");
    }
    world.client.destroy_background_effect(effects[0]);
    world.roundtrip();

    world
        .client
        .set_effect_blur(effects[1], None)
        .expect("asked");
    assert_eq!(
        protocol_error(&mut world),
        ("ext_background_effect_surface_v1".to_owned(), 0),
        "surface_destroyed"
    );
}

#[test]
fn a_synchronized_subsurfaces_blur_applies_with_its_parents_commit() {
    let mut world = World::new();
    let child = world
        .client
        .create_subsurface(world.toplevel, (0, 0))
        .expect("a subsurface");
    world
        .client
        .set_subsurface_sync(child, true)
        .expect("synchronized");
    world
        .client
        .set_blur_region(child, Some(&[A]))
        .expect("asked");
    world.client.commit_subsurface(child).expect("a commit");
    world.roundtrip();
    let surface = get_children(&world.surface)[0].clone();
    assert_eq!(blur_of(&surface), None, "the parent did not commit");
    world.committed_blur();
    assert_eq!(blur_of(&surface), blur_rects(&[A]));

    world.client.kde_blur(world.toplevel, None).expect("asked");
    world.client.set_blur_region(child, None).expect("asked");
    world.client.kde_blur(child, Some(&[B])).expect("asked");
    world.client.commit_subsurface(child).expect("a commit");
    world.roundtrip();
    assert_eq!(blur_of(&surface), blur_rects(&[A]));
    world.committed_blur();
    assert_eq!(blur_of(&surface), blur_rects(&[B]));
}

#[test]
fn a_region_too_complex_blurs_nothing_and_warns_once() {
    let mut world = World::new();
    let set = |world: &mut World, rects: &[BlurRect]| {
        world
            .client
            .set_blur_region(world.toplevel, Some(rects))
            .expect("asked");
    };
    set(&mut world, &[A]);
    assert_eq!(world.committed_blur(), blur_rects(&[A]));
    let ((), log) = capture(|| {
        set(&mut world, &too_many());
        assert_eq!(world.committed_blur(), None);
        world.client.kde_blur(world.toplevel, None).expect("asked");
        assert_eq!(world.committed_blur(), None, "refused is not unset");
        set(&mut world, &[]);
        assert_eq!(world.committed_blur(), Some(BlurRegion::Whole));
        let blur = world.client.kde_blur(world.toplevel, Some(&too_many()));
        let blur = blur.expect("asked");
        assert_eq!(world.committed_blur(), None, "nor is KDE's the whole");
        world
            .client
            .set_kde_blur_region(blur, Some(&[B]))
            .expect("asked");
        world.client.commit_kde_blur(blur);
        assert_eq!(world.committed_blur(), blur_rects(&[B]));
    });
    let refused: Vec<Level> = log
        .lines("a client's blur region is refused: nothing is blurred")
        .iter()
        .map(|line| line.level)
        .collect();
    assert_eq!(refused, [Level::WARN, Level::DEBUG]);
}

#[test]
fn a_region_of_few_operations_and_too_many_rectangles_is_refused_as_it_applies() {
    let mut world = World::new();
    let columns = (0..40).map(|i| (i * 2, 0, 1, 100));
    let lattice: Vec<BlurRect> = columns.chain((0..40).map(|i| (0, i * 2, 100, 1))).collect();
    world.client.kde_blur(world.toplevel, None).expect("asked");
    let refusals = |log: &CapturedLog| -> Vec<Level> {
        let lines = log.lines("a client's blur region is refused: nothing is blurred");
        lines.iter().map(|line| line.level).collect()
    };
    let ((), log) = capture(|| {
        world
            .client
            .set_blur_region(world.toplevel, Some(&lattice))
            .expect("asked");
        assert_eq!(world.blur(), None, "not committed");
    });
    assert!(refusals(&log).is_empty());
    let ((), log) = capture(|| {
        assert_eq!(world.committed_blur(), None, "nor is KDE's the one");
        assert_eq!(world.committed_blur(), None);
    });
    assert_eq!(refusals(&log), [Level::DEBUG]);
}

/// What the surface's next commit applies.
fn pending(surface: &WlSurface) -> Asked {
    with_states(surface, |states| {
        states.cached_state.get::<Asked>().pending().clone()
    })
}

/// A frame asks it of every surface it shows.
#[test]
fn whether_a_surface_asks_is_told_without_making_its_rectangles() {
    let mut world = World::new();
    let asks = |world: &World| with_states(&world.surface, asks_for_blur);
    let applied = |world: &World| -> Asked {
        with_states(&world.surface, |states| {
            states.cached_state.get::<Asked>().current().clone()
        })
    };
    assert!(!asks(&world));
    for (region, expected) in [(Some(&[A][..]), true), (Some(&[]), false), (None, false)] {
        world
            .client
            .set_blur_region(world.toplevel, region)
            .expect("asked");
        world.client.commit(world.toplevel).expect("a commit");
        world.roundtrip();
        assert_eq!(asks(&world), expected, "{region:?}");
        let made = applied(&world).ext.is_some_and(|r| r.is_computed());
        assert!(!made, "{region:?}");
    }
    world.client.kde_blur(world.toplevel, None).expect("asked");
    assert!(!asks(&world), "not committed");
    world.client.commit(world.toplevel).expect("a commit");
    world.roundtrip();
    assert!(asks(&world), "the whole surface");
}

#[test]
fn only_an_applied_regions_rectangles_are_made_and_once() {
    let mut world = World::new();
    let blur = world
        .client
        .kde_blur_object(world.toplevel)
        .expect("an object");
    let mut copies: Vec<Arc<CopiedRegion>> = Vec::new();
    for rects in [[A], [B], [A], [B]] {
        world
            .client
            .set_kde_blur_region(blur, Some(&rects))
            .expect("a region");
        world.client.commit_kde_blur(blur);
        world.roundtrip();
        copies.extend(pending(&world.surface).kde);
    }
    let applied_by_kde = copies.len() - 1;
    let computed = |copies: &[Arc<CopiedRegion>]| -> Vec<usize> {
        let made = copies.iter().enumerate().filter(|(_, c)| c.is_computed());
        made.map(|(i, _)| i).collect()
    };
    assert_eq!(world.blur(), None, "not committed");
    assert!(computed(&copies).is_empty());
    assert_eq!(world.committed_blur(), blur_rects(&[B]));
    assert_eq!(computed(&copies), [applied_by_kde]);

    for rects in [[B], [A], [B], [A]] {
        world
            .client
            .set_blur_region(world.toplevel, Some(&rects))
            .expect("asked");
        world.roundtrip();
        copies.extend(pending(&world.surface).ext);
    }
    assert_eq!(copies.len(), 8);
    assert_eq!(world.blur(), blur_rects(&[B]), "not committed");
    assert_eq!(computed(&copies), [applied_by_kde]);
    let first = world.committed_blur();
    assert_eq!(first, blur_rects(&[A]));
    assert_eq!(computed(&copies), [applied_by_kde, 7]);

    let (Some(BlurRegion::Rects(first)), Some(BlurRegion::Rects(again))) =
        (first, world.committed_blur())
    else {
        panic!("rectangles");
    };
    assert!(Arc::ptr_eq(&first, &again), "a later commit keeps them");
}

#[test]
fn regions_are_followed_while_the_blur_is_off() {
    let mut world = World::new();
    let manager = world.client.bind_background_effects().expect("a manager");
    world.roundtrip();
    world.switch(false);
    world.roundtrip();
    assert_eq!(world.client.blur_capabilities(manager), [BLUR, 0]);
    world
        .client
        .set_blur_region(world.toplevel, Some(&[A]))
        .expect("asked");
    assert_eq!(world.committed_blur(), blur_rects(&[A]));
    world.switch(true);
    assert_eq!(world.blur(), blur_rects(&[A]));
}

#[test]
fn a_kde_blur_without_a_region_is_the_whole_surface() {
    let mut world = World::new();
    assert_eq!(world.client.global_version(KDE), Some(1));
    let blur = world
        .client
        .kde_blur_object(world.toplevel)
        .expect("an object");
    assert_eq!(world.blur(), None, "not committed");
    assert_eq!(
        world.committed_blur(),
        Some(BlurRegion::Whole),
        "making it asks"
    );

    for region in [None, Some(&[][..])] {
        world.client.kde_unset_blur(world.toplevel).expect("unset");
        assert_eq!(world.committed_blur(), None);
        world
            .client
            .set_kde_blur_region(blur, region)
            .expect("a region");
        assert_eq!(world.committed_blur(), None, "set_region alone");
        world.client.commit_kde_blur(blur);
        assert_eq!(world.blur(), None, "not committed");
        assert_eq!(world.committed_blur(), Some(BlurRegion::Whole));
    }
}

#[test]
fn a_kde_region_is_latched_by_its_objects_commit_and_applied_by_the_surfaces() {
    let mut world = World::new();
    let blur = world
        .client
        .kde_blur(world.toplevel, Some(&[A]))
        .expect("asked");
    assert_eq!(world.blur(), None, "not committed");
    assert_eq!(world.committed_blur(), blur_rects(&[A]));

    world
        .client
        .set_kde_blur_region(blur, Some(&[B]))
        .expect("a region");
    assert_eq!(world.committed_blur(), blur_rects(&[A]), "not latched");
    world.client.commit_kde_blur(blur);
    assert_eq!(world.blur(), blur_rects(&[A]), "not committed");
    assert_eq!(world.committed_blur(), blur_rects(&[B]));
}

#[test]
fn the_newest_kde_blur_of_a_surface_is_the_one_that_counts() {
    let mut world = World::new();
    let old = world
        .client
        .kde_blur(world.toplevel, Some(&[A]))
        .expect("asked");
    let new = world
        .client
        .kde_blur(world.toplevel, Some(&[B]))
        .expect("asked");
    assert_eq!(world.committed_blur(), blur_rects(&[B]));
    world.client.commit_kde_blur(old);
    assert_eq!(world.committed_blur(), blur_rects(&[B]));
    world.client.release_kde_blur(old);
    assert_eq!(world.committed_blur(), blur_rects(&[B]));

    world.client.release_kde_blur(new);
    assert_eq!(world.blur(), blur_rects(&[B]), "not committed");
    assert_eq!(world.committed_blur(), None);
}

#[test]
fn a_kde_blur_whose_newest_object_went_does_not_come_back_with_an_older_one() {
    let mut world = World::new();
    let old = world.client.kde_blur(world.toplevel, None).expect("asked");
    let new = world.client.kde_blur(world.toplevel, None).expect("asked");
    world.client.release_kde_blur(new);
    world.client.commit_kde_blur(old);
    assert_eq!(world.committed_blur(), None);
}

#[test]
fn a_kde_blur_whose_surface_is_gone_is_inert() {
    let mut world = World::new();
    let toplevel = world.client.create_toplevel().expect("a toplevel");
    let blur = world.client.kde_blur(toplevel, Some(&[A])).expect("asked");
    world.client.destroy_toplevel(toplevel).expect("destroyed");
    world
        .client
        .set_kde_blur_region(blur, None)
        .expect("a region");
    world.client.commit_kde_blur(blur);
    world.client.release_kde_blur(blur);
    world.roundtrip();
}

#[test]
fn kdes_global_is_there_while_the_blur_is_on() {
    let mut world = World::new();
    let blur = world
        .client
        .kde_blur(world.toplevel, Some(&[A]))
        .expect("asked");
    for _ in 0..3 {
        world.switch(false);
        let client = world.fixture.connect().expect("a client");
        assert_eq!(client.global_version(KDE), None);
        world.switch(true);
        let client = world.fixture.connect().expect("a client");
        assert_eq!(client.announced_globals(KDE), 1);
    }
    world.roundtrip();
    assert_eq!(world.client.announced_globals(KDE), 4);

    // Its bind crosses kokeWM's word that the global went.
    let mut crossing = world.fixture.connect().expect("a client");
    world.switch(false);
    crossing.bind_kde_blur().expect("bound");
    world.fixture.roundtrip(&mut crossing).expect("not ended");

    // What was made before stays valid.
    assert_eq!(world.committed_blur(), blur_rects(&[A]));
    world
        .client
        .set_kde_blur_region(blur, Some(&[B]))
        .expect("a region");
    world.client.commit_kde_blur(blur);
    world.switch(true);
    assert_eq!(world.committed_blur(), blur_rects(&[B]));
}

#[test]
fn exts_region_goes_before_kdes() {
    let mut world = World::new();
    world.client.kde_blur(world.toplevel, None).expect("asked");
    world
        .client
        .set_blur_region(world.toplevel, Some(&[A]))
        .expect("asked");
    assert_eq!(world.committed_blur(), blur_rects(&[A]));
    world
        .client
        .kde_blur(world.toplevel, Some(&[B]))
        .expect("asked");
    assert_eq!(world.committed_blur(), blur_rects(&[A]));
    world
        .client
        .set_blur_region(world.toplevel, None)
        .expect("asked");
    assert_eq!(world.committed_blur(), blur_rects(&[B]));
}

#[test]
fn a_client_that_only_binds_or_unsets_asked_for_nothing() {
    let mut world = World::new();
    world
        .client
        .set_blur_region(world.toplevel, None)
        .expect("asked");
    world
        .client
        .set_blur_region(world.toplevel, Some(&[]))
        .expect("asked");
    world.client.kde_unset_blur(world.toplevel).expect("unset");
    world.committed_blur();
    let asked = |world: &mut World| world.fixture.state_mut().background_effects().asked();
    assert!(!asked(&mut world));
    world
        .client
        .set_blur_region(world.toplevel, Some(&[A]))
        .expect("asked");
    world.roundtrip();
    assert!(asked(&mut world));

    let mut world = World::new();
    world
        .client
        .kde_blur_object(world.toplevel)
        .expect("an object");
    world.roundtrip();
    assert!(asked(&mut world));
}
