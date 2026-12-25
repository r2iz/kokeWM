// SPDX-License-Identifier: GPL-3.0-or-later
//! A pen, a mouse and a touchpad that press and release across each other. In whatever order
//! and wherever they do, with an agent in control, a lock that comes and goes or the policy's
//! answer awaited: once all are up nothing is held, and the next click and tap work.

use super::*;
use crate::app::input::release_held;
use crate::testkit::client::ShmContents;
use crate::testkit::input_codes::BTN_LEFT;

/// Where a press or release is made.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Place {
    /// The user's window.
    Own,
    /// The window an agent has.
    Agents,
    /// The badge that window is moved by.
    Badge,
}
use Place::{Agents, Badge, Own};

#[derive(Copy, Clone, Debug, PartialEq)]
enum Step {
    Pen(bool, Place),
    /// The pen goes away instead of lifting its tip.
    PenGoes,
    Mouse(bool, Place),
    /// The touchpad's button, wherever the pointer is.
    Pad(bool),
    Lock,
    Unlock,
    /// The policy's answer is awaited from here on.
    Await,
    Answer,
}

const PAD: [Step; 2] = [Step::Pad(true), Step::Pad(false)];

fn pen(down: Place, up: Place) -> [Step; 2] {
    [Step::Pen(true, down), Step::Pen(false, up)]
}

fn mouse(down: Place, up: Place) -> [Step; 2] {
    [Step::Mouse(true, down), Step::Mouse(false, up)]
}

/// Every order of the steps of `hands`, each hand's own in its order.
fn orders(hands: &[[Step; 2]]) -> Vec<Vec<Step>> {
    let mut all = vec![(Vec::new(), vec![0; hands.len()])];
    for _ in 0..hands.len() * 2 {
        let mut longer = Vec::new();
        for (steps, done) in &all {
            for (hand, own) in hands.iter().enumerate().filter(|&(i, _)| done[i] < 2) {
                let (mut steps, mut done): (Vec<Step>, Vec<usize>) = (steps.clone(), done.clone());
                steps.push(own[done[hand]]);
                done[hand] += 1;
                longer.push((steps, done));
            }
        }
        all = longer;
    }
    all.into_iter().map(|(steps, _)| steps).collect()
}

/// `steps` with `first` and `last` put in at every pair of places, in that order.
fn around(steps: &[Step], first: Step, last: Step) -> Vec<Vec<Step>> {
    let pairs = (0..=steps.len()).flat_map(|i| (i..=steps.len()).map(move |j| (i, j)));
    pairs
        .map(|(i, j)| [&steps[..i], &[first], &steps[i..j], &[last], &steps[j..]].concat())
        .collect()
}

/// A user's window at the origin, another that an agent has if `agent`, and the devices.
struct Desk {
    f: Fixture,
    own: TestClient,
    others: TestClient,
    agents: WindowId,
    /// The agent's connection, and where the badge of its window is.
    agent: Option<(u64, Point<f64, GlobalLogical>)>,
    pen: Hand,
    locker: Option<TestClient>,
    awaited: Option<crate::app::policy::RequestId>,
}

impl Desk {
    fn new(takes_tablets: bool, agent: bool) -> Self {
        let (mut f, own, _) = if takes_tablets {
            with_tablet()
        } else {
            without_support()
        };
        let mut others = f.connect().expect("a client");
        // Large enough for its badge.
        let contents = ShmContents::SizedPattern {
            width: 480,
            height: 320,
        };
        f.map_toplevel_with(&mut others, contents, |_, _| Ok(()))
            .expect("a window");
        let ids = window_ids(&f);
        place_window(&mut f, ids[0], 0.0, 0.0);
        place_window(&mut f, ids[1], 500.0, 400.0);
        let agent = agent.then(|| {
            let peer = delegate(&mut f, Scope::Window(ids[1]));
            let badge = find(|at| {
                f.state().agent_badge_at(at) == Some(ids[1])
                    && f.state().agent_button_at(at).is_none()
            });
            (peer, badge)
        });
        Self {
            f,
            own,
            others,
            agents: ids[1],
            agent,
            pen: Hand::pen(),
            locker: None,
            awaited: None,
        }
    }

    fn at(&self, place: Place) -> (f64, f64) {
        match place {
            Own => (10.0, 20.0),
            Agents => (700.0, 650.0),
            Badge => {
                let (_, at) = self.agent.expect("an agent");
                (at.x(), at.y())
            }
        }
    }

    fn does(&mut self, step: Step) {
        match step {
            Step::Pen(down, place) => {
                let (x, y) = self.at(place);
                self.pen.aims(x, y).tip(&mut self.f, down);
            }
            Step::PenGoes => self.pen.goes(&mut self.f),
            Step::Mouse(down, place) => {
                let (x, y) = self.at(place);
                self.f.pointer_at(x, y);
                self.f.button(BTN_LEFT, down);
            }
            Step::Pad(down) => self.f.button(BTN_LEFT, down),
            Step::Lock => self.locker = Some(lock(&mut self.f)),
            Step::Unlock => {
                if let Some(mut locker) = self.locker.take() {
                    unlock(&mut self.f, &mut locker);
                    self.f.disconnect(locker).expect("gone");
                }
            }
            Step::Await => self.awaited = Some(self.f.state_mut().policy.pretend_awaiting()),
            Step::Answer => {
                if let Some(awaited) = self.awaited.take() {
                    self.f.state_mut().policy.pretend_answered(awaited);
                    release_held(self.f.state_mut());
                }
            }
        }
    }

    /// Does `steps`, then sees that nothing is held and that a click and a tap work, on the
    /// lock if the session stays locked (until the end).
    fn plays(&mut self, steps: &[Step]) {
        self.sets_out();
        let badge = steps
            .iter()
            .find(|step| {
                matches!(
                    step,
                    Step::Pen(true, _) | Step::Mouse(true, _) | Step::Pad(true)
                )
            })
            .is_some_and(|step| matches!(step, Step::Pen(_, Badge) | Step::Mouse(_, Badge)));
        let mut dragged = false;
        for &step in steps {
            self.does(step);
            dragged |= self.f.state().input.control.moving.is_some();
        }
        // The first press that meets nothing in its way takes the window along.
        if badge
            && !steps
                .iter()
                .any(|step| matches!(step, Step::Lock | Step::Await))
        {
            assert!(dragged, "no drag in {steps:?}");
        }
        self.rests(steps);
        // The badge may have taken it over the user's.
        place_window(&mut self.f, self.agents, 500.0, 400.0);
        let (x, y) = self.at(Own);
        let clicked = [true, false].map(|pressed| SeatEvent::Button {
            button: BTN_LEFT,
            pressed,
        });
        self.hears();
        self.f.click(x, y);
        let (_, pointer) = self.hears();
        assert!(
            pointer.ends_with(&clicked),
            "a click after {steps:?}: {pointer:?}"
        );
        self.pen.aims(x, y).tip(&mut self.f, true);
        self.pen.tip(&mut self.f, false);
        let (said, pointer) = self.hears();
        let tapped = said.contains(&ToolSaid::Down) && said.contains(&ToolSaid::Up);
        assert!(
            tapped || pointer.ends_with(&clicked),
            "a tap after {steps:?}: {said:?} {pointer:?}"
        );
        self.rests(steps);
        self.does(Step::Unlock);
        told(&mut self.f, &mut self.others);
    }

    /// The agent has its window, whose badge is on screen: a lock took both away.
    fn sets_out(&mut self) {
        let Some((peer, badge)) = &mut self.agent else {
            return;
        };
        if self.f.state().agent_blocked(self.agents) {
            show_controls(&mut self.f);
        } else {
            self.f.state_mut().agent_disconnect(*peer);
            *peer = delegate(&mut self.f, Scope::Window(self.agents));
        }
        assert_eq!(self.f.state().agent_badge_at(*badge), Some(self.agents));
    }

    /// What the user's window, or the lock before it, was told since the last time.
    fn hears(&mut self) -> (Vec<ToolSaid>, Vec<SeatEvent>) {
        told(&mut self.f, self.locker.as_mut().unwrap_or(&mut self.own))
    }

    fn rests(&self, steps: &[Step]) {
        let state = self.f.state();
        assert!(state.input.buttons().is_empty(), "held after {steps:?}");
        assert!(state.input.button_sources.is_empty(), "after {steps:?}");
        assert!(state.input.control.moving.is_none(), "after {steps:?}");
        assert!(!state.seat.pointer.is_grabbed(), "a grab after {steps:?}");
        assert!(!state.agent_input_busy(), "busy after {steps:?}");
    }
}

#[test]
fn no_order_of_a_pen_a_mouse_and_a_touchpad_leaves_a_button_held() {
    for takes_tablets in [true, false] {
        let mut desk = Desk::new(takes_tablets, false);
        for steps in orders(&[pen(Own, Own), mouse(Own, Own), PAD]) {
            desk.plays(&steps);
        }
        for steps in orders(&[pen(Own, Agents), mouse(Agents, Own)]) {
            desk.plays(&steps);
        }
    }
}

#[test]
fn nor_does_one_while_an_agent_has_a_window() {
    let mut desk = Desk::new(true, true);
    for steps in orders(&[pen(Own, Agents), mouse(Agents, Agents), PAD]) {
        desk.plays(&steps);
    }
    for steps in orders(&[pen(Badge, Badge), mouse(Agents, Own), PAD]) {
        desk.plays(&steps);
    }
    for takes_tablets in [true, false] {
        let mut desk = Desk::new(takes_tablets, true);
        let ends = [Own, Agents];
        for down in [Own, Agents, Badge] {
            for (up, pressed, released) in ends
                .into_iter()
                .flat_map(|up| ends.map(|pressed| (up, pressed)))
                .flat_map(|(up, pressed)| ends.map(|released| (up, pressed, released)))
            {
                let mice = mouse(pressed, released);
                for steps in orders(&[pen(down, up), mice]) {
                    desk.plays(&steps);
                }
                for steps in orders(&[[Step::Pen(true, down), Step::PenGoes], mice]) {
                    desk.plays(&steps);
                }
            }
        }
        for steps in orders(&[pen(Own, Agents), mouse(Badge, Own)]) {
            desk.plays(&steps);
        }
    }
}

#[test]
fn nor_does_one_across_a_lock_or_on_it() {
    let plays = |agent: bool, hands: &[[Step; 2]], comes_and_goes: bool| {
        let mut desk = Desk::new(true, agent);
        for steps in orders(hands) {
            let locked = if comes_and_goes {
                around(&steps, Step::Lock, Step::Unlock)
            } else {
                (0..=steps.len())
                    .map(|i| [&steps[..i], &[Step::Lock], &steps[i..]].concat())
                    .collect()
            };
            for steps in locked {
                desk.plays(&steps);
            }
        }
    };
    for comes_and_goes in [true, false] {
        plays(false, &[pen(Own, Own), mouse(Own, Own)], comes_and_goes);
        plays(
            true,
            &[pen(Own, Agents), mouse(Agents, Own)],
            comes_and_goes,
        );
        plays(true, &[pen(Badge, Own), PAD], comes_and_goes);
    }
    plays(true, &[pen(Own, Own), mouse(Agents, Own), PAD], false);
}

#[test]
fn nor_does_one_while_the_policys_answer_is_awaited() {
    for (agent, down) in [(false, Own), (true, Own), (true, Agents), (true, Badge)] {
        let mut desk = Desk::new(true, agent);
        for hands in [
            [pen(down, Own), mouse(Agents, Own)],
            [pen(down, Agents), PAD],
        ] {
            for steps in orders(&hands) {
                for steps in around(&steps, Step::Await, Step::Answer) {
                    desk.plays(&steps);
                }
            }
        }
    }
}
