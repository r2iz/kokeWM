// SPDX-License-Identifier: GPL-3.0-or-later
//! Pointers are independent of the panel revision, layout and consent hit regions.

use std::rc::Rc;

use koke_time::MonoTime;
use smithay::backend::renderer::element::Element;

use super::cursor::{self, Painted};
use super::typography::{Reader, SetLine, Typeset};
use super::{Location, OutputFrame, OutputId, Scope, State};
use crate::elements::scene::SceneSnapshot;
use crate::fx::VisualState;

fn displaces(v: &VisualState, at: Location) -> bool {
    // Meshes and rotation can extend beyond both rectangles.
    v.mesh.is_some()
        || v.rotation != 0.
        || !v.tilt.is_flat()
        || ((v.rest != v.drawn || v.squeeze.is_some())
            && (v.rest.contains_point(at) || v.drawn.contains_point(at)))
}

#[test]
fn a_rotated_corner_reaches_outside_the_windows_resting_rectangle() {
    let rect = super::Area::from_edges(0., 0., 100., 100.).unwrap();
    let mut visual = VisualState::identity(rect);
    let at = Location::new(110., 50.);
    assert!(!displaces(&visual, at));
    visual.rotation = std::f64::consts::FRAC_PI_4;
    assert!(displaces(&visual, at));
    visual.rotation = 0.;
    visual.tilt = visual.tilt.rotated(0.5, 0.);
    assert!(displaces(&visual, at));
}

#[derive(Debug)]
pub(super) struct Marker {
    frame: OutputFrame,
    at: Location,
    ring: u8,
    name: Option<Rc<SetLine>>,
    painted: Painted,
}

impl Marker {
    pub(super) fn lacks_name(&self) -> bool {
        (self.name.as_ref()).is_some_and(|line| line.texture.upload_failed())
    }

    fn is_of(
        &self,
        frame: OutputFrame,
        at: Location,
        ring: u8,
        name: Option<&Rc<SetLine>>,
    ) -> bool {
        (self.frame, self.at, self.ring) == (frame, at, ring)
            && self.name.as_ref().map(Rc::as_ptr) == name.map(Rc::as_ptr)
    }
}

impl State {
    /// Adds the agents' pointers to output `id`'s scene for `target`, after its panel.
    pub(in crate::app) fn add_agent_cursors(
        &mut self,
        id: OutputId,
        target: MonoTime,
        scene: &mut SceneSnapshot,
    ) {
        let Some(panel) = self.agent_ui.outputs.get(&id) else {
            return;
        };
        if panel.interim
            || !panel.is_drawn()
            || panel.view.panel.revision != self.agent_revision()
            || scene.post.as_ref().is_some_and(|post| post.warp.is_some())
        {
            return;
        }
        let frame = panel.view.frame;
        let user = self.pointer_location();
        let track_user = self.input.pointer_inside()
            && (scene.cursor.is_some() || scene.cursor_decoration.is_some())
            && !panel.layout.contains(user);
        let active = &panel.view.panel.active;
        self.agent_ui.typography.retain(|reader| match reader {
            Reader::Pointer(output, grant) => output != id || active.iter().any(|g| g.id == grant),
            Reader::Controls(_) => true,
        });
        let mut covered = false;
        let mut names = Vec::new();
        for grant in panel.view.panel.active.iter().filter(|g| g.controls()) {
            let Some((at, held)) = self.agent_cursor(grant) else {
                continue;
            };
            if !frame.logical_rect().to_f64().contains_point(at)
                || scene
                    .windows
                    .iter()
                    .filter_map(|w| w.visual.as_ref())
                    .any(|v| displaces(v, at))
            {
                continue;
            }
            // A grant id fixes the peer and scope for its lifetime.
            let key = (id, grant.id);
            let ring = self.agent_ui.rings.draw(id, grant.id, held, target);
            let agent = panel.view.panel.agents.get(&grant.peer);
            let name = agent
                .and_then(|agent| agent.name.as_ref())
                .filter(|_| panel.is_rich())
                .and_then(|name| {
                    let text = cursor::name_text(frame, name);
                    let reader = Reader::Pointer(id, grant.id);
                    match self.agent_ui.typography.typeset(reader, &text) {
                        Typeset::Fonts(lines) => lines.into_iter().next(),
                        Typeset::Bitmap(_) => None,
                    }
                })
                // Not tried again.
                .filter(|line| !line.texture.upload_failed());
            let cache = &mut self.agent_ui.markers;
            let painted = match cache.get(&key) {
                Some(m) if m.is_of(frame, at, ring, name.as_ref()) => m.painted.clone(),
                _ => {
                    let desktop = grant.scope == Scope::Desktop;
                    let line = name.as_deref();
                    let Some(painted) = cursor::paint(frame, at, grant.peer, desktop, ring, line)
                    else {
                        continue;
                    };
                    cache.insert(
                        key,
                        Marker {
                            frame,
                            at,
                            ring,
                            name,
                            painted: painted.clone(),
                        },
                    );
                    painted
                }
            };
            if track_user && let Ok(p) = frame.snap(user) {
                covered |= std::iter::once(&painted.pointer)
                    .chain(&painted.name)
                    .any(|e| e.geometry(1.0.into()).contains((p.x(), p.y())));
            }
            // Front to back: a pointer can never obscure consent or reclaim.
            scene.scanout_panels.push(painted.pointer);
            names.extend(painted.name);
        }
        // Nor a name another agent's number.
        scene.scanout_panels.extend(names);
        if covered && let Some(dot) = self.agent_ui.user_pointer(id, frame, user) {
            scene.scanout_panels.insert(0, dot);
        }
    }
}
