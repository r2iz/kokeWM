// SPDX-License-Identifier: GPL-3.0-or-later
//! The gesture objects of the current host pointer. Events queued for an old pointer
//! must not enter the new pointer's gesture stream.

use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::pointer_gestures::zv1::client::{
    zwp_pointer_gesture_hold_v1::{Event as Hold, ZwpPointerGestureHoldV1},
    zwp_pointer_gesture_pinch_v1::{Event as Pinch, ZwpPointerGesturePinchV1},
    zwp_pointer_gesture_swipe_v1::{Event as Swipe, ZwpPointerGestureSwipeV1},
};

use super::{HostState, WlPointer, ZwpPointerGesturesV1};
use crate::backend::nested::host_input::HostGesture;

#[derive(Debug)]
pub(super) struct PointerGestures {
    swipe: ZwpPointerGestureSwipeV1,
    pinch: ZwpPointerGesturePinchV1,
    hold: Option<ZwpPointerGestureHoldV1>,
}

impl PointerGestures {
    pub(super) fn new(
        manager: &ZwpPointerGesturesV1,
        pointer: &WlPointer,
        qh: &QueueHandle<HostState>,
    ) -> Self {
        Self {
            swipe: manager.get_swipe_gesture(pointer, qh, ()),
            pinch: manager.get_pinch_gesture(pointer, qh, ()),
            hold: (manager.version() >= 3).then(|| manager.get_hold_gesture(pointer, qh, ())),
        }
    }

    pub(super) fn destroy(self) {
        self.swipe.destroy();
        self.pinch.destroy();
        if let Some(hold) = self.hold {
            hold.destroy();
        }
    }
}

impl Dispatch<ZwpPointerGestureSwipeV1, ()> for HostState {
    fn event(
        state: &mut Self,
        swipe: &ZwpPointerGestureSwipeV1,
        event: Swipe,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.gestures.as_ref().map(|g| &g.swipe) != Some(swipe) {
            return;
        }
        let input = &mut state.input;
        match event {
            Swipe::Begin { time, fingers, .. } => {
                input.gesture_begin(HostGesture::Swipe, time, fingers)
            }
            Swipe::Update { time, dx, dy } => input.swipe_update(time, dx, dy),
            Swipe::End {
                time, cancelled, ..
            } => input.gesture_end(HostGesture::Swipe, time, cancelled != 0),
            _ => {}
        }
    }
}

impl Dispatch<ZwpPointerGesturePinchV1, ()> for HostState {
    fn event(
        state: &mut Self,
        pinch: &ZwpPointerGesturePinchV1,
        event: Pinch,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.gestures.as_ref().map(|g| &g.pinch) != Some(pinch) {
            return;
        }
        let input = &mut state.input;
        match event {
            Pinch::Begin { time, fingers, .. } => {
                input.gesture_begin(HostGesture::Pinch, time, fingers)
            }
            Pinch::Update {
                time,
                dx,
                dy,
                scale,
                rotation,
            } => input.pinch_update(time, dx, dy, scale, rotation),
            Pinch::End {
                time, cancelled, ..
            } => input.gesture_end(HostGesture::Pinch, time, cancelled != 0),
            _ => {}
        }
    }
}

impl Dispatch<ZwpPointerGestureHoldV1, ()> for HostState {
    fn event(
        state: &mut Self,
        hold: &ZwpPointerGestureHoldV1,
        event: Hold,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.gestures.as_ref().and_then(|g| g.hold.as_ref()) != Some(hold) {
            return;
        }
        let input = &mut state.input;
        match event {
            Hold::Begin { time, fingers, .. } => {
                input.gesture_begin(HostGesture::Hold, time, fingers)
            }
            Hold::End {
                time, cancelled, ..
            } => input.gesture_end(HostGesture::Hold, time, cancelled != 0),
            _ => {}
        }
    }
}
