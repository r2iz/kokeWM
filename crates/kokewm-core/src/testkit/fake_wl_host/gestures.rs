// SPDX-License-Identifier: GPL-3.0-or-later
//! Gesture objects requested by the nested compositor on its host pointer.

use wayland_protocols::wp::pointer_gestures::zv1::server::{
    zwp_pointer_gesture_hold_v1::ZwpPointerGestureHoldV1,
    zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1,
    zwp_pointer_gesture_swipe_v1::ZwpPointerGestureSwipeV1,
    zwp_pointer_gestures_v1::{Request, ZwpPointerGesturesV1},
};

use super::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, Host, New, ReceivedGesture,
    Resource, WlSurface,
};

pub(super) fn advertise(dh: &DisplayHandle, version: u32) {
    dh.create_global::<Host, ZwpPointerGesturesV1, ()>(version, ());
}

#[derive(Default)]
pub(super) struct GestureObjects {
    swipe: Option<ZwpPointerGestureSwipeV1>,
    pinch: Option<ZwpPointerGesturePinchV1>,
    hold: Option<ZwpPointerGestureHoldV1>,
}

impl GestureObjects {
    pub(super) fn send(&self, surface: &WlSurface, serial: u32, time: u32, step: ReceivedGesture) {
        use ReceivedGesture as Step;
        let swipe = self.swipe.as_ref().filter(|g| g.is_alive());
        let pinch = self.pinch.as_ref().filter(|g| g.is_alive());
        let hold = self.hold.as_ref().filter(|g| g.is_alive());
        match (step, swipe, pinch, hold) {
            (Step::SwipeBegin { fingers }, Some(g), _, _) => {
                g.begin(serial, time, surface, fingers)
            }
            (Step::SwipeUpdate { dx, dy }, Some(g), _, _) => g.update(time, dx, dy),
            (Step::SwipeEnd { cancelled }, Some(g), _, _) => g.end(serial, time, cancelled.into()),
            (Step::PinchBegin { fingers }, _, Some(g), _) => {
                g.begin(serial, time, surface, fingers)
            }
            (
                Step::PinchUpdate {
                    dx,
                    dy,
                    scale,
                    rotation,
                },
                _,
                Some(g),
                _,
            ) => g.update(time, dx, dy, scale, rotation),
            (Step::PinchEnd { cancelled }, _, Some(g), _) => g.end(serial, time, cancelled.into()),
            (Step::HoldBegin { fingers }, _, _, Some(g)) => g.begin(serial, time, surface, fingers),
            (Step::HoldEnd { cancelled }, _, _, Some(g)) => g.end(serial, time, cancelled.into()),
            _ => {}
        }
    }
}

impl GlobalDispatch<ZwpPointerGesturesV1, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZwpPointerGesturesV1>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        state.requests.push("bind zwp_pointer_gestures_v1".into());
        init.init(resource, ());
    }
}

impl Dispatch<ZwpPointerGesturesV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpPointerGesturesV1,
        request: Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        state.log::<ZwpPointerGesturesV1>(request.opcode());
        let gestures = &mut state.seat.gestures;
        match request {
            Request::GetSwipeGesture { id, .. } => gestures.swipe = Some(init.init(id, ())),
            Request::GetPinchGesture { id, .. } => gestures.pinch = Some(init.init(id, ())),
            Request::GetHoldGesture { id, .. } => gestures.hold = Some(init.init(id, ())),
            _ => {}
        }
    }
}

macro_rules! record_destroy {
    ($object:ty) => {
        impl Dispatch<$object, ()> for Host {
            fn request(
                state: &mut Self,
                _: &Client,
                _: &$object,
                request: <$object as Resource>::Request,
                _: &(),
                _: &DisplayHandle,
                _: &mut DataInit<'_, Self>,
            ) {
                state.log::<$object>(request.opcode());
            }
        }
    };
}

record_destroy!(ZwpPointerGestureSwipeV1);
record_destroy!(ZwpPointerGesturePinchV1);
record_destroy!(ZwpPointerGestureHoldV1);
