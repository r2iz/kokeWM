// SPDX-License-Identifier: GPL-3.0-or-later
//! The touchpad gestures a [`TestClient`] receives on its pointer (zwp_pointer_gestures_v1:
//! swipe, pinch and, from version 3, hold).

use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_hold_v1::{
    self, ZwpPointerGestureHoldV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::{
    self, ZwpPointerGesturePinchV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_swipe_v1::{
    self, ZwpPointerGestureSwipeV1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::ZwpPointerGesturesV1;

use super::{ClientError, Events, TestClient};

/// A step of a gesture, as the client received it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReceivedGesture {
    /// A swipe of `fingers` began.
    SwipeBegin {
        /// How many fingers.
        fingers: u32,
    },
    /// The swipe moved.
    SwipeUpdate {
        /// Across.
        dx: f64,
        /// Down.
        dy: f64,
    },
    /// The swipe ended.
    SwipeEnd {
        /// It was cancelled.
        cancelled: bool,
    },
    /// A pinch of `fingers` began.
    PinchBegin {
        /// How many fingers.
        fingers: u32,
    },
    /// The pinch moved, scaled or turned.
    PinchUpdate {
        /// Across.
        dx: f64,
        /// Down.
        dy: f64,
        /// The scale since its start.
        scale: f64,
        /// The rotation since its previous step, in degrees.
        rotation: f64,
    },
    /// The pinch ended.
    PinchEnd {
        /// It was cancelled.
        cancelled: bool,
    },
    /// A hold of `fingers` began.
    HoldBegin {
        /// How many fingers.
        fingers: u32,
    },
    /// The hold ended.
    HoldEnd {
        /// It was cancelled.
        cancelled: bool,
    },
}

/// The client's gesture objects and what they received.
#[derive(Default)]
pub(super) struct ClientGestures {
    pub(super) manager: Option<ZwpPointerGesturesV1>,
    objects: Option<GestureObjects>,
    received: Vec<ReceivedGesture>,
}

/// Held so that the compositor keeps sending to them.
struct GestureObjects {
    _swipe: ZwpPointerGestureSwipeV1,
    _pinch: ZwpPointerGesturePinchV1,
    _hold: Option<ZwpPointerGestureHoldV1>,
}

impl TestClient {
    /// Gets the swipe, pinch and (version 3) hold gestures of the seat's pointer, whose
    /// steps [`Self::gestures`] records.
    pub fn create_gestures(&mut self) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let pointer = self
            .events
            .seat_devices
            .pointer()
            .cloned()
            .ok_or(ClientError::MissingGlobal("a wl_pointer"))?;
        let gestures = &mut self.events.gestures;
        let manager = gestures
            .manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal("zwp_pointer_gestures_v1"))?;
        gestures.objects = Some(GestureObjects {
            _swipe: manager.get_swipe_gesture(&pointer, &qh, ()),
            _pinch: manager.get_pinch_gesture(&pointer, &qh, ()),
            _hold: (manager.version() >= 3).then(|| manager.get_hold_gesture(&pointer, &qh, ())),
        });
        Ok(())
    }

    /// The gesture steps received so far, in order.
    pub fn gestures(&self) -> &[ReceivedGesture] {
        &self.events.gestures.received
    }
}

impl Dispatch<ZwpPointerGestureSwipeV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpPointerGestureSwipeV1,
        event: zwp_pointer_gesture_swipe_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let received = match event {
            zwp_pointer_gesture_swipe_v1::Event::Begin { fingers, .. } => {
                ReceivedGesture::SwipeBegin { fingers }
            }
            zwp_pointer_gesture_swipe_v1::Event::Update { dx, dy, .. } => {
                ReceivedGesture::SwipeUpdate { dx, dy }
            }
            zwp_pointer_gesture_swipe_v1::Event::End { cancelled, .. } => {
                ReceivedGesture::SwipeEnd {
                    cancelled: cancelled != 0,
                }
            }
            _ => return,
        };
        events.gestures.received.push(received);
    }
}

impl Dispatch<ZwpPointerGesturePinchV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: zwp_pointer_gesture_pinch_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let received = match event {
            zwp_pointer_gesture_pinch_v1::Event::Begin { fingers, .. } => {
                ReceivedGesture::PinchBegin { fingers }
            }
            zwp_pointer_gesture_pinch_v1::Event::Update {
                dx,
                dy,
                scale,
                rotation,
                ..
            } => ReceivedGesture::PinchUpdate {
                dx,
                dy,
                scale,
                rotation,
            },
            zwp_pointer_gesture_pinch_v1::Event::End { cancelled, .. } => {
                ReceivedGesture::PinchEnd {
                    cancelled: cancelled != 0,
                }
            }
            _ => return,
        };
        events.gestures.received.push(received);
    }
}

impl Dispatch<ZwpPointerGestureHoldV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpPointerGestureHoldV1,
        event: zwp_pointer_gesture_hold_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let received = match event {
            zwp_pointer_gesture_hold_v1::Event::Begin { fingers, .. } => {
                ReceivedGesture::HoldBegin { fingers }
            }
            zwp_pointer_gesture_hold_v1::Event::End { cancelled, .. } => ReceivedGesture::HoldEnd {
                cancelled: cancelled != 0,
            },
            _ => return,
        };
        events.gestures.received.push(received);
    }
}

delegate_noop!(Events: ignore ZwpPointerGesturesV1);
