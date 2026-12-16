// SPDX-License-Identifier: GPL-3.0-or-later
//! color-management-v1 as a [`TestClient`] uses it (m5b-plan Q1–Q3): a manager is bound only
//! when asked ([`TestClient::bind_color_manager`]), at the version asked, since the version
//! decides what the compositor tells it; the client may bind several. What each manager,
//! image description, information and surface feedback was told is kept in order.
//!
//! The requests whose arguments are enums can carry any number ([`ParamsRequest`],
//! [`TestClient::set_surface_description`]): a well-behaved client sends only the values the
//! enum has, and the tests send the others too, as raw wire messages.

use std::os::fd::RawFd;

use wayland_client::backend::ObjectId;
use wayland_client::backend::protocol::{Argument, Message};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::color_management::v1::client::{
    wp_color_management_output_v1::WpColorManagementOutputV1,
    wp_color_management_surface_feedback_v1::{self, WpColorManagementSurfaceFeedbackV1},
    wp_color_management_surface_v1::WpColorManagementSurfaceV1,
    wp_color_manager_v1::{self, Primaries, RenderIntent, TransferFunction, WpColorManagerV1},
    wp_image_description_creator_icc_v1::WpImageDescriptionCreatorIccV1,
    wp_image_description_creator_params_v1::WpImageDescriptionCreatorParamsV1,
    wp_image_description_info_v1::{self, WpImageDescriptionInfoV1},
    wp_image_description_v1::{self, WpImageDescriptionV1},
};

use super::color_output::ColorOutputKey;
use super::{ClientError, ClientSurface, Events, TestClient};

/// A `wp_color_manager_v1` a [`TestClient`] bound.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientColorManager(usize);

/// An image description a [`TestClient`] made.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientImageDescription(usize);

/// A `wp_color_management_surface_v1` a [`TestClient`] made.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientColorSurface(usize);

/// A `wp_color_management_surface_feedback_v1` a [`TestClient`] made.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientColorFeedback(usize);

/// A `wp_color_management_output_v1` a [`TestClient`] made.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientColorOutput(pub(super) usize);

/// A parametric creator a [`TestClient`] made, until its `create`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientParams(usize);

/// A `wp_image_description_info_v1` a [`TestClient`] asked for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientInformation(usize);

/// An event of a `wp_color_manager_v1`, with its value's number.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ColorManagerEvent {
    /// `supported_intent`.
    Intent(u32),
    /// `supported_feature`.
    Feature(u32),
    /// `supported_tf_named`.
    TfNamed(u32),
    /// `supported_primaries_named`.
    PrimariesNamed(u32),
    /// `done`.
    Done,
}

/// An event of a `wp_image_description_v1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageDescriptionEvent {
    /// `failed`, with its cause's number.
    Failed(u32),
    /// `ready`, of 32 bits.
    Ready(u32),
    /// `ready2`, of 64 bits.
    Ready2(u64),
}

/// An event of a `wp_color_management_surface_feedback_v1`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PreferredEvent {
    /// `preferred_changed`, of 32 bits.
    Changed(u32),
    /// `preferred_changed2`, of 64 bits.
    Changed2(u64),
}

/// An event of a `wp_image_description_info_v1`, with the wire's numbers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InformationEvent {
    /// `primaries`: r, g, b and white xy, each × 1M.
    Primaries([i32; 8]),
    /// `primaries_named`.
    PrimariesNamed(u32),
    /// `tf_power`.
    TfPower(u32),
    /// `tf_named`.
    TfNamed(u32),
    /// `luminances`: min × 10000, max, reference.
    Luminances([u32; 3]),
    /// `target_primaries`: r, g, b and white xy, each × 1M.
    TargetPrimaries([i32; 8]),
    /// `target_luminance`: min × 10000, max.
    TargetLuminance([u32; 2]),
    /// `target_max_cll`.
    TargetMaxCll(u32),
    /// `target_max_fall`.
    TargetMaxFall(u32),
    /// `done`.
    Done,
}

/// A request of `wp_image_description_creator_params_v1` but `create`, with the wire's
/// numbers (any value, also one its enum does not have).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ParamsRequest {
    /// `set_tf_named`.
    TfNamed(u32),
    /// `set_tf_power`, the exponent × 10000.
    TfPower(u32),
    /// `set_primaries_named`.
    PrimariesNamed(u32),
    /// `set_primaries`: r, g, b and white xy, each × 1M.
    Primaries([i32; 8]),
    /// `set_luminances`: min × 10000, max, reference.
    Luminances([u32; 3]),
    /// `set_mastering_display_primaries`: r, g, b and white xy, each × 1M.
    MasteringPrimaries([i32; 8]),
    /// `set_mastering_luminance`: min × 10000, max.
    MasteringLuminance([u32; 2]),
    /// `set_max_cll`.
    MaxCll(u32),
    /// `set_max_fall`.
    MaxFall(u32),
}

impl ParamsRequest {
    /// The request's opcode and arguments on the wire.
    fn wire(self) -> (u16, Vec<i64>) {
        let ints = |v: [i32; 8]| v.iter().map(|&x| i64::from(x)).collect();
        match self {
            Self::TfNamed(v) => (1, vec![i64::from(v)]),
            Self::TfPower(v) => (2, vec![i64::from(v)]),
            Self::PrimariesNamed(v) => (3, vec![i64::from(v)]),
            Self::Primaries(v) => (4, ints(v)),
            Self::Luminances(v) => (5, v.iter().map(|&x| i64::from(x)).collect()),
            Self::MasteringPrimaries(v) => (6, ints(v)),
            Self::MasteringLuminance(v) => (7, v.iter().map(|&x| i64::from(x)).collect()),
            Self::MaxCll(v) => (8, vec![i64::from(v)]),
            Self::MaxFall(v) => (9, vec![i64::from(v)]),
        }
    }

    /// Whether the request's arguments are signed (`int`) rather than `uint`.
    fn signed(self) -> bool {
        matches!(self, Self::Primaries(_) | Self::MasteringPrimaries(_))
    }
}

/// The manager's global, the bound managers, the objects made and what they were told.
#[derive(Default)]
pub(super) struct ColorObjects {
    /// The registry, the name and the version of the global, once announced.
    global: Option<(WlRegistry, u32, u32)>,
    managers: Vec<(WpColorManagerV1, Vec<ColorManagerEvent>)>,
    descriptions: Vec<(WpImageDescriptionV1, Vec<ImageDescriptionEvent>)>,
    surfaces: Vec<WpColorManagementSurfaceV1>,
    feedbacks: Vec<(WpColorManagementSurfaceFeedbackV1, Vec<PreferredEvent>)>,
    outputs: Vec<WpColorManagementOutputV1>,
    creators: Vec<WpImageDescriptionCreatorParamsV1>,
    information: Vec<Vec<InformationEvent>>,
}

impl ColorObjects {
    /// The registry announced the manager's global as `name`, at `version`.
    pub(super) fn announced(&mut self, registry: &WlRegistry, name: u32, version: u32) {
        self.global = Some((registry.clone(), name, version));
    }

    pub(super) fn manager(
        &self,
        manager: ClientColorManager,
    ) -> Result<&WpColorManagerV1, ClientError> {
        self.managers
            .get(manager.0)
            .map(|(m, _)| m)
            .ok_or(ClientError::MissingGlobal("wp_color_manager_v1"))
    }

    fn description(
        &self,
        description: ClientImageDescription,
    ) -> Result<&WpImageDescriptionV1, ClientError> {
        self.descriptions
            .get(description.0)
            .map(|(d, _)| d)
            .ok_or(ClientError::MissingGlobal("wp_image_description_v1"))
    }

    fn surface(
        &self,
        surface: ClientColorSurface,
    ) -> Result<&WpColorManagementSurfaceV1, ClientError> {
        self.surfaces
            .get(surface.0)
            .ok_or(ClientError::MissingGlobal("wp_color_management_surface_v1"))
    }

    fn feedback(
        &self,
        feedback: ClientColorFeedback,
    ) -> Result<&WpColorManagementSurfaceFeedbackV1, ClientError> {
        self.feedbacks
            .get(feedback.0)
            .map(|(f, _)| f)
            .ok_or(ClientError::MissingGlobal(
                "wp_color_management_surface_feedback_v1",
            ))
    }

    fn creator(
        &self,
        creator: ClientParams,
    ) -> Result<&WpImageDescriptionCreatorParamsV1, ClientError> {
        self.creators
            .get(creator.0)
            .ok_or(ClientError::MissingGlobal(
                "wp_image_description_creator_params_v1",
            ))
    }
}

/// The user data of a manager: its index.
struct ManagerKey(usize);

/// The user data of an image description: its index.
struct DescriptionKey(usize);

/// The user data of a feedback: its index.
struct FeedbackKey(usize);

/// The user data of an information object: its index.
struct InformationKey(usize);

/// Sends request `opcode` of `proxy` with `args` as they are, whatever the enums allow.
fn send_raw(proxy: &impl Proxy, opcode: u16, args: Vec<Argument<ObjectId, RawFd>>) {
    let message = Message {
        sender_id: proxy.id(),
        opcode,
        args: args.into(),
    };
    if let Some(backend) = proxy.backend().upgrade() {
        // An error here is a dead connection, which the next round trip reports.
        let _ = backend.send_request(message, None, None);
    }
}

impl TestClient {
    /// The version of the manager's global, if the compositor announced it.
    pub fn color_manager_global_version(&self) -> Option<u32> {
        self.events.color.global.as_ref().map(|&(_, _, v)| v)
    }

    /// Binds `wp_color_manager_v1` at `version` (above the global's, the compositor ends the
    /// client).
    pub fn bind_color_manager(&mut self, version: u32) -> Result<ClientColorManager, ClientError> {
        let (registry, name, _) = self
            .events
            .color
            .global
            .clone()
            .ok_or(ClientError::MissingGlobal("wp_color_manager_v1"))?;
        let key = self.events.color.managers.len();
        let manager = registry.bind(name, version, &self.queue.handle(), ManagerKey(key));
        self.events.color.managers.push((manager, Vec::new()));
        Ok(ClientColorManager(key))
    }

    /// What `manager` was told so far, in order.
    pub fn color_manager_events(&self, manager: ClientColorManager) -> &[ColorManagerEvent] {
        self.events
            .color
            .managers
            .get(manager.0)
            .map_or(&[], |(_, events)| events)
    }

    /// Asks `manager` for an ICC creator (`create_icc_creator`).
    pub fn create_icc_creator(&mut self, manager: ClientColorManager) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let creator: WpImageDescriptionCreatorIccV1 = self
            .events
            .color
            .manager(manager)?
            .create_icc_creator(&qh, ());
        drop(creator);
        Ok(())
    }

    /// Makes a parametric image description of `tf` and `primaries` with `manager`.
    pub fn create_parametric_description(
        &mut self,
        manager: ClientColorManager,
        tf: TransferFunction,
        primaries: Primaries,
    ) -> Result<ClientImageDescription, ClientError> {
        let creator = self.create_params(manager)?;
        self.params(creator, ParamsRequest::TfNamed(tf.into()))?;
        self.params(creator, ParamsRequest::PrimariesNamed(primaries.into()))?;
        self.create_from_params(creator)
    }

    /// Asks `manager` for a parametric creator (`create_parametric_creator`).
    pub fn create_params(
        &mut self,
        manager: ClientColorManager,
    ) -> Result<ClientParams, ClientError> {
        let qh = self.queue.handle();
        let creator = self
            .events
            .color
            .manager(manager)?
            .create_parametric_creator(&qh, ());
        let creators = &mut self.events.color.creators;
        creators.push(creator);
        Ok(ClientParams(creators.len() - 1))
    }

    /// Sends `request` on `creator`.
    pub fn params(
        &mut self,
        creator: ClientParams,
        request: ParamsRequest,
    ) -> Result<(), ClientError> {
        let creator = self.events.color.creator(creator)?;
        let (opcode, values) = request.wire();
        let args = values
            .into_iter()
            .map(|v| {
                if request.signed() {
                    Argument::Int(v as i32)
                } else {
                    Argument::Uint(v as u32)
                }
            })
            .collect();
        send_raw(creator, opcode, args);
        Ok(())
    }

    /// Makes the image description of `creator`'s parameters (`create`, which ends the
    /// creator).
    pub fn create_from_params(
        &mut self,
        creator: ClientParams,
    ) -> Result<ClientImageDescription, ClientError> {
        let qh = self.queue.handle();
        let key = self.events.color.descriptions.len();
        let description = self
            .events
            .color
            .creator(creator)?
            .create(&qh, DescriptionKey(key));
        Ok(self.add_description(description))
    }

    /// Makes the scRGB image description with `manager` (`create_windows_scrgb`).
    pub fn create_windows_scrgb(
        &mut self,
        manager: ClientColorManager,
    ) -> Result<ClientImageDescription, ClientError> {
        let qh = self.queue.handle();
        let key = self.events.color.descriptions.len();
        let description = self
            .events
            .color
            .manager(manager)?
            .create_windows_scrgb(&qh, DescriptionKey(key));
        Ok(self.add_description(description))
    }

    /// Makes the BT.2100 image description with `manager` (`create_windows_bt2100`, of
    /// version 3: below it, the compositor ends the client).
    pub fn create_windows_bt2100(
        &mut self,
        manager: ClientColorManager,
    ) -> Result<ClientImageDescription, ClientError> {
        let qh = self.queue.handle();
        let key = self.events.color.descriptions.len();
        let description = self
            .events
            .color
            .manager(manager)?
            .create_windows_bt2100(&qh, DescriptionKey(key));
        Ok(self.add_description(description))
    }

    /// Asks `manager` for the color object of the bound wl_output of index `output` (in the
    /// order bound). Its `image_description_changed` goes to
    /// [`output_color_log`](Self::output_color_log).
    pub fn get_color_output(
        &mut self,
        manager: ClientColorManager,
        output: usize,
    ) -> Result<ClientColorOutput, ClientError> {
        let qh = self.queue.handle();
        let output = self
            .events
            .outputs
            .get(output)
            .map(|b| b.output.clone())
            .ok_or(ClientError::MissingGlobal("wl_output"))?;
        let key = self.events.color.outputs.len();
        let color_output =
            self.events
                .color
                .manager(manager)?
                .get_output(&output, &qh, ColorOutputKey(key));
        self.events.color.outputs.push(color_output);
        Ok(ClientColorOutput(key))
    }

    /// Destroys `output` (its `destroy`).
    pub fn destroy_color_output(&mut self, output: ClientColorOutput) -> Result<(), ClientError> {
        self.events
            .color
            .outputs
            .get(output.0)
            .ok_or(ClientError::MissingGlobal("wp_color_management_output_v1"))?
            .destroy();
        Ok(())
    }

    /// Asks `output` for its image description.
    pub fn get_color_output_description(
        &mut self,
        output: ClientColorOutput,
    ) -> Result<ClientImageDescription, ClientError> {
        let qh = self.queue.handle();
        let key = self.events.color.descriptions.len();
        let description = self
            .events
            .color
            .outputs
            .get(output.0)
            .ok_or(ClientError::MissingGlobal("wp_color_management_output_v1"))?
            .get_image_description(&qh, DescriptionKey(key));
        Ok(self.add_description(description))
    }

    /// Asks `manager` for the color object of the first bound wl_output, and that for its
    /// image description.
    pub fn get_output_image_description(
        &mut self,
        manager: ClientColorManager,
    ) -> Result<ClientImageDescription, ClientError> {
        let output = self.get_color_output(manager, 0)?;
        self.get_color_output_description(output)
    }

    /// Asks `manager` for a feedback object of `surface`.
    pub fn get_color_feedback(
        &mut self,
        manager: ClientColorManager,
        surface: impl Into<ClientSurface>,
    ) -> Result<ClientColorFeedback, ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let key = self.events.color.feedbacks.len();
        let feedback = self.events.color.manager(manager)?.get_surface_feedback(
            &surface,
            &qh,
            FeedbackKey(key),
        );
        self.events.color.feedbacks.push((feedback, Vec::new()));
        Ok(ClientColorFeedback(key))
    }

    /// Asks `feedback` for the preferred image description (`get_preferred`, or
    /// `get_preferred_parametric` if `parametric`).
    pub fn get_preferred(
        &mut self,
        feedback: ClientColorFeedback,
        parametric: bool,
    ) -> Result<ClientImageDescription, ClientError> {
        let qh = self.queue.handle();
        let key = self.events.color.descriptions.len();
        let feedback = self.events.color.feedback(feedback)?;
        let description = if parametric {
            feedback.get_preferred_parametric(&qh, DescriptionKey(key))
        } else {
            feedback.get_preferred(&qh, DescriptionKey(key))
        };
        Ok(self.add_description(description))
    }

    /// What `feedback` was told so far, in order.
    pub fn preferred_events(&self, feedback: ClientColorFeedback) -> &[PreferredEvent] {
        self.events
            .color
            .feedbacks
            .get(feedback.0)
            .map_or(&[], |(_, events)| events)
    }

    /// Destroys `feedback`.
    pub fn destroy_color_feedback(
        &mut self,
        feedback: ClientColorFeedback,
    ) -> Result<(), ClientError> {
        self.events.color.feedback(feedback)?.destroy();
        Ok(())
    }

    /// Asks `manager` for `surface`'s feedback, and that for the preferred image
    /// description.
    pub fn get_preferred_image_description(
        &mut self,
        manager: ClientColorManager,
        surface: impl Into<ClientSurface>,
    ) -> Result<ClientImageDescription, ClientError> {
        let feedback = self.get_color_feedback(manager, surface)?;
        self.get_preferred(feedback, false)
    }

    /// Asks `manager` for `surface`'s color object (`get_surface`).
    pub fn get_color_surface(
        &mut self,
        manager: ClientColorManager,
        surface: impl Into<ClientSurface>,
    ) -> Result<ClientColorSurface, ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let color_surface = self
            .events
            .color
            .manager(manager)?
            .get_surface(&surface, &qh, ());
        let surfaces = &mut self.events.color.surfaces;
        surfaces.push(color_surface);
        Ok(ClientColorSurface(surfaces.len() - 1))
    }

    /// Sets `description` on `surface` with the render intent of number `intent` (any value,
    /// also one the enum does not have).
    pub fn set_surface_description(
        &mut self,
        surface: ClientColorSurface,
        description: ClientImageDescription,
        intent: u32,
    ) -> Result<(), ClientError> {
        let description = self.events.color.description(description)?.id();
        let surface = self.events.color.surface(surface)?;
        send_raw(
            surface,
            1,
            vec![Argument::Object(description), Argument::Uint(intent)],
        );
        Ok(())
    }

    /// Removes `surface`'s image description (`unset_image_description`).
    pub fn unset_surface_description(
        &mut self,
        surface: ClientColorSurface,
    ) -> Result<(), ClientError> {
        self.events
            .color
            .surface(surface)?
            .unset_image_description();
        Ok(())
    }

    /// Destroys `surface`'s color object.
    pub fn destroy_color_surface(
        &mut self,
        surface: ClientColorSurface,
    ) -> Result<(), ClientError> {
        self.events.color.surface(surface)?.destroy();
        Ok(())
    }

    /// Asks `manager` for `surface`'s color object, and sets `description` on it (perceptual).
    pub fn set_image_description(
        &mut self,
        manager: ClientColorManager,
        surface: impl Into<ClientSurface>,
        description: ClientImageDescription,
    ) -> Result<(), ClientError> {
        let color_surface = self.get_color_surface(manager, surface)?;
        self.set_surface_description(color_surface, description, RenderIntent::Perceptual.into())
    }

    /// What `description` was told so far, in order.
    pub fn image_description_events(
        &self,
        description: ClientImageDescription,
    ) -> &[ImageDescriptionEvent] {
        self.events
            .color
            .descriptions
            .get(description.0)
            .map_or(&[], |(_, events)| events)
    }

    /// Destroys `description`.
    pub fn destroy_image_description(
        &mut self,
        description: ClientImageDescription,
    ) -> Result<(), ClientError> {
        self.events.color.description(description)?.destroy();
        Ok(())
    }

    /// Asks `description` for its information (`get_information`).
    pub fn get_information(
        &mut self,
        description: ClientImageDescription,
    ) -> Result<ClientInformation, ClientError> {
        let qh = self.queue.handle();
        let key = self.events.color.information.len();
        let info: WpImageDescriptionInfoV1 = self
            .events
            .color
            .description(description)?
            .get_information(&qh, InformationKey(key));
        drop(info);
        self.events.color.information.push(Vec::new());
        Ok(ClientInformation(key))
    }

    /// What `information` was told so far, in order.
    pub fn information_events(&self, information: ClientInformation) -> &[InformationEvent] {
        self.events
            .color
            .information
            .get(information.0)
            .map_or(&[], Vec::as_slice)
    }

    /// Commits `surface` without attaching anything (a commit of what is pending, the color
    /// state included).
    pub fn commit_surface(&mut self, surface: impl Into<ClientSurface>) -> Result<(), ClientError> {
        self.events.wl_surface(surface.into())?.commit();
        Ok(())
    }

    fn add_description(&mut self, description: WpImageDescriptionV1) -> ClientImageDescription {
        let descriptions = &mut self.events.color.descriptions;
        descriptions.push((description, Vec::new()));
        ClientImageDescription(descriptions.len() - 1)
    }
}

/// The number of an enum value as the compositor sent it.
fn number<T: Into<u32>>(value: WEnum<T>) -> u32 {
    match value {
        WEnum::Value(v) => v.into(),
        WEnum::Unknown(v) => v,
    }
}

/// The 64-bit identity of its two halves.
fn wide(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

impl Dispatch<WpColorManagerV1, ManagerKey> for Events {
    fn event(
        events: &mut Self,
        _manager: &WpColorManagerV1,
        event: wp_color_manager_v1::Event,
        key: &ManagerKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let told = match event {
            wp_color_manager_v1::Event::SupportedIntent { render_intent } => {
                ColorManagerEvent::Intent(number(render_intent))
            }
            wp_color_manager_v1::Event::SupportedFeature { feature } => {
                ColorManagerEvent::Feature(number(feature))
            }
            wp_color_manager_v1::Event::SupportedTfNamed { tf } => {
                ColorManagerEvent::TfNamed(number(tf))
            }
            wp_color_manager_v1::Event::SupportedPrimariesNamed { primaries } => {
                ColorManagerEvent::PrimariesNamed(number(primaries))
            }
            wp_color_manager_v1::Event::Done => ColorManagerEvent::Done,
            _ => return,
        };
        if let Some((_, told_so_far)) = events.color.managers.get_mut(key.0) {
            told_so_far.push(told);
        }
    }
}

impl Dispatch<WpImageDescriptionV1, DescriptionKey> for Events {
    fn event(
        events: &mut Self,
        _description: &WpImageDescriptionV1,
        event: wp_image_description_v1::Event,
        key: &DescriptionKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let told = match event {
            wp_image_description_v1::Event::Failed { cause, .. } => {
                ImageDescriptionEvent::Failed(number(cause))
            }
            wp_image_description_v1::Event::Ready { identity } => {
                ImageDescriptionEvent::Ready(identity)
            }
            wp_image_description_v1::Event::Ready2 {
                identity_hi,
                identity_lo,
            } => ImageDescriptionEvent::Ready2(wide(identity_hi, identity_lo)),
            _ => return,
        };
        if let Some((_, told_so_far)) = events.color.descriptions.get_mut(key.0) {
            told_so_far.push(told);
        }
    }
}

impl Dispatch<WpColorManagementSurfaceFeedbackV1, FeedbackKey> for Events {
    fn event(
        events: &mut Self,
        _feedback: &WpColorManagementSurfaceFeedbackV1,
        event: wp_color_management_surface_feedback_v1::Event,
        key: &FeedbackKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let told = match event {
            wp_color_management_surface_feedback_v1::Event::PreferredChanged { identity } => {
                PreferredEvent::Changed(identity)
            }
            wp_color_management_surface_feedback_v1::Event::PreferredChanged2 {
                identity_hi,
                identity_lo,
            } => PreferredEvent::Changed2(wide(identity_hi, identity_lo)),
            _ => return,
        };
        if let Some((_, told_so_far)) = events.color.feedbacks.get_mut(key.0) {
            told_so_far.push(told);
        }
    }
}

impl Dispatch<WpImageDescriptionInfoV1, InformationKey> for Events {
    fn event(
        events: &mut Self,
        _info: &WpImageDescriptionInfoV1,
        event: wp_image_description_info_v1::Event,
        key: &InformationKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wp_image_description_info_v1::Event;
        let told = match event {
            Event::Primaries {
                r_x,
                r_y,
                g_x,
                g_y,
                b_x,
                b_y,
                w_x,
                w_y,
            } => InformationEvent::Primaries([r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y]),
            Event::PrimariesNamed { primaries } => {
                InformationEvent::PrimariesNamed(number(primaries))
            }
            Event::TfPower { eexp } => InformationEvent::TfPower(eexp),
            Event::TfNamed { tf } => InformationEvent::TfNamed(number(tf)),
            Event::Luminances {
                min_lum,
                max_lum,
                reference_lum,
            } => InformationEvent::Luminances([min_lum, max_lum, reference_lum]),
            Event::TargetPrimaries {
                r_x,
                r_y,
                g_x,
                g_y,
                b_x,
                b_y,
                w_x,
                w_y,
            } => InformationEvent::TargetPrimaries([r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y]),
            Event::TargetLuminance { min_lum, max_lum } => {
                InformationEvent::TargetLuminance([min_lum, max_lum])
            }
            Event::TargetMaxCll { max_cll } => InformationEvent::TargetMaxCll(max_cll),
            Event::TargetMaxFall { max_fall } => InformationEvent::TargetMaxFall(max_fall),
            Event::Done => InformationEvent::Done,
            _ => return,
        };
        if let Some(told_so_far) = events.color.information.get_mut(key.0) {
            told_so_far.push(told);
        }
    }
}

delegate_noop!(Events: ignore WpColorManagementSurfaceV1);
delegate_noop!(Events: ignore WpImageDescriptionCreatorIccV1);
delegate_noop!(Events: ignore WpImageDescriptionCreatorParamsV1);
