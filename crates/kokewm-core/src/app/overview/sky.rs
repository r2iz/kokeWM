// SPDX-License-Identifier: GPL-3.0-or-later
//! The sky behind the cube (ADR-027 decision 9; Wayfire's `skydome_texture`): the image that
//! config.toml's `[effects.cube]` names, over the cube's plain background and under its faces,
//! turning and tilting with the cube ([`Prism::directions`](super::cube::prism::Prism)).
//!
//! | Stage | While a cube shows | Without one |
//! |---|---|---|
//! | none | a thread of its own starts reading the file ([`image`]) | |
//! | reading | the plain background; the thread wakes the loop when it is done | goes on |
//! | uploading | the plain background; its output goes on drawing, and a band of rows ([`BAND_BYTES`]) goes to the GPU with a frame and the next after a later one | waits |
//! | ready | drawn, coming in over [`FADE`] the first time | drawn at once by the next cube |
//! | failed | the plain background; the log told why, once for a file and a reason | tried again by the next cube |
//!
//! Its memory, the GPU's and the CPU's, goes [`GRACE`] after the last cube, at once when the
//! configuration names another image, and with the device: the next cube reads the file again,
//! over the plain background until then.

#[cfg(all(test, feature = "gpu-tests"))]
pub(in crate::app) mod gpu_tests;
pub(crate) mod image;
#[cfg(test)]
mod tests;

use std::any::Any;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::Duration;

use koke_resource::census::{Census, CensusKey, Tracked};
use koke_text::Wake;
use koke_time::{Clock as _, MonoTime};
use smithay::backend::renderer::element::Id;

use self::image::{SkyImage, SkyImageError};
use crate::app::State;
use crate::config::SkydomeConfig;
use crate::elements::sky::{SceneSky, SkyLook};
use crate::input::OutputId;
use crate::vk_smithay::texture::VkTexture;

/// The textures of the skies.
pub(in crate::app) const SKY_TEXTURES: CensusKey = CensusKey::new("gpu.image.skydome");
/// How long a sky stays once no cube shows it.
const GRACE: Duration = Duration::from_secs(10);
/// How long a sky takes to come in.
const FADE: Duration = Duration::from_millis(150);
/// The most of an image given to the GPU for one frame.
const BAND_BYTES: usize = 8 << 20;

/// The renderer's generation as a sky's texture sees it.
pub(crate) trait SkyStore {
    /// Its handle of a texture (keeps no GPU object alive: ADR-021).
    type Texture: Clone + 'static;
    /// Why the GPU does not take an image.
    type Error: std::fmt::Display;

    /// An empty texture for an image of `width × height`, counted by `counted` for as long as
    /// the store keeps it.
    fn create(
        &mut self,
        width: u32,
        height: u32,
        counted: Tracked,
    ) -> Result<Self::Texture, Self::Error>;

    /// Gives `rows` of `image` to `texture` with the next submission.
    fn upload(
        &mut self,
        texture: &Self::Texture,
        image: &SkyImage,
        rows: Range<u32>,
    ) -> Result<(), Self::Error>;

    /// Whether `texture` is of this generation, not of an earlier one.
    fn holds(&self, texture: &Self::Texture) -> bool;
}

/// The sky of the session's cubes (the module's table).
pub(super) struct Sky<T> {
    stage: Stage<T>,
    wake: Option<Wake>,
    /// Held by a thread that reads: a file that never answers keeps one thread, not one for
    /// each cube.
    reader: Arc<()>,
    /// When a cube showed last.
    shown: Option<MonoTime>,
    /// The failure told last.
    told: Option<(SkydomeConfig, String)>,
}

enum Stage<T> {
    None,
    Reading {
        of: SkydomeConfig,
        image: Receiver<Result<SkyImage, SkyImageError>>,
    },
    Uploading {
        of: SkydomeConfig,
        image: SkyImage,
        texture: T,
        /// The rows given to the GPU.
        rows: u32,
        /// The targets of the first frame since the last band, which took it along, and of the
        /// last one.
        frames: Option<(MonoTime, MonoTime)>,
    },
    Ready {
        of: SkydomeConfig,
        texture: Rc<T>,
        opaque: bool,
        id: Id,
        /// The target of the first frame that drew it.
        since: Option<MonoTime>,
        /// How far it had come in in the last one.
        alpha: f32,
    },
    Failed {
        of: SkydomeConfig,
    },
}

impl<T> Stage<T> {
    /// The configured sky it is of.
    fn of(&self) -> Option<&SkydomeConfig> {
        match self {
            Self::None => None,
            Self::Reading { of, .. }
            | Self::Uploading { of, .. }
            | Self::Ready { of, .. }
            | Self::Failed { of } => Some(of),
        }
    }

    /// Its name in the module's table.
    fn name(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Reading { .. } => "reading",
            Self::Uploading { .. } => "uploading",
            Self::Ready { .. } => "ready",
            Self::Failed { .. } => "failed",
        }
    }
}

impl<T> std::fmt::Debug for Sky<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sky")
            .field("stage", &self.stage.name())
            .field("of", &self.stage.of())
            .finish_non_exhaustive()
    }
}

impl<T> Default for Sky<T> {
    fn default() -> Self {
        Self {
            stage: Stage::None,
            wake: None,
            reader: Arc::default(),
            shown: None,
            told: None,
        }
    }
}

impl<T: Clone + 'static> Sky<T> {
    /// Nothing of a sky is held.
    fn is_none(&self) -> bool {
        matches!(self.stage, Stage::None)
    }

    /// Once a loop at `now`, while a cube `shows` or not: moves on to the sky `configured`, its
    /// texture made in `store` and counted in `census`. Whether its output is to draw a frame.
    fn run<S: SkyStore<Texture = T>>(
        &mut self,
        configured: Option<&SkydomeConfig>,
        shows: bool,
        now: MonoTime,
        census: &Census,
        store: &mut S,
    ) -> bool {
        if self.stage.of().is_some_and(|of| Some(of) != configured) {
            self.stage = Stage::None;
        }
        if !shows {
            let rested = (self.shown).is_none_or(|t| now.saturating_duration_since(t) >= GRACE);
            if rested || matches!(self.stage, Stage::Failed { .. }) {
                self.stage = Stage::None;
            }
            return false;
        }
        self.shown = Some(now);
        let stale = match &self.stage {
            Stage::Uploading { texture, .. } => !store.holds(texture),
            Stage::Ready { texture, .. } => !store.holds(texture),
            _ => false,
        };
        if stale {
            self.stage = Stage::None;
        }
        match std::mem::replace(&mut self.stage, Stage::None) {
            Stage::None => {
                self.stage = configured.map_or(Stage::None, |of| self.start(of));
                false
            }
            Stage::Reading { of, image } => match image.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.stage = Stage::Reading { of, image };
                    false
                }
                Err(TryRecvError::Disconnected) => self.fail(of, "the reader stopped"),
                Ok(Err(error)) => self.fail(of, error),
                Ok(Ok(image)) => {
                    let counted = census.track(SKY_TEXTURES);
                    match store.create(image.width, image.height, counted) {
                        Ok(texture) => self.upload(of, image, texture, 0, store),
                        Err(error) => self.fail(of, error),
                    }
                }
            },
            Stage::Uploading {
                of,
                image,
                texture,
                rows,
                frames: Some((took, last)),
            } if last > took => self.upload(of, image, texture, rows, store),
            stage => {
                self.stage = stage;
                false
            }
        }
    }

    /// Starts reading the sky `of`, unless a thread still reads one that was let go of.
    fn start(&mut self, of: &SkydomeConfig) -> Stage<T> {
        if Arc::strong_count(&self.reader) > 1 {
            return Stage::None;
        }
        let (done, image) = sync_channel(1);
        let (reading, wake, source) = (Arc::clone(&self.reader), self.wake.clone(), of.clone());
        let thread = std::thread::Builder::new()
            .name("kokewm-sky".into())
            .spawn(move || {
                // Without a receiver, the sky was let go of meanwhile.
                let _ = done.send(image::read(&source));
                drop(reading);
                if let Some(wake) = wake {
                    wake();
                }
            });
        match thread {
            Ok(_) => Stage::Reading {
                of: of.clone(),
                image,
            },
            Err(error) => {
                self.fail(of.clone(), error);
                Stage::Failed { of: of.clone() }
            }
        }
    }

    /// Gives the next band of `image` past its first `rows` to `texture`; the sky is ready
    /// with the last one. A frame is to carry it.
    fn upload<S: SkyStore<Texture = T>>(
        &mut self,
        of: SkydomeConfig,
        image: SkyImage,
        texture: T,
        rows: u32,
        store: &mut S,
    ) -> bool {
        let band = (BAND_BYTES / (image.width as usize * 4)).max(1);
        let band = u32::try_from(band).unwrap_or(u32::MAX);
        let end = rows.saturating_add(band).min(image.height);
        if let Err(error) = store.upload(&texture, &image, rows..end) {
            return self.fail(of, error);
        }
        self.stage = if end < image.height {
            Stage::Uploading {
                of,
                image,
                texture,
                rows: end,
                frames: None,
            }
        } else {
            tracing::debug!(
                file = %of.texture.display(),
                width = image.width,
                height = image.height,
                "the sky behind the cube is ready"
            );
            Stage::Ready {
                of,
                texture: Rc::new(texture),
                opaque: image.opaque,
                id: Id::new(),
                since: None,
                alpha: 0.0,
            }
        };
        true
    }

    /// The sky `of` does not come, for `error`.
    fn fail(&mut self, of: SkydomeConfig, error: impl std::fmt::Display) -> bool {
        let failure = (of.clone(), error.to_string());
        if self.told.as_ref() != Some(&failure) {
            tracing::warn!(
                file = %of.texture.display(),
                error = %failure.1,
                "no sky behind the cube, its plain background instead \
                 (effects.cube.skydome_texture)"
            );
            self.told = Some(failure);
        }
        self.stage = Stage::Failed { of };
        false
    }

    /// The sky for a frame of `target` that sees it as `view` has its directions, if it is
    /// ready.
    fn behind(&mut self, view: [[f64; 3]; 3], target: MonoTime) -> Option<SceneSky> {
        let (of, texture, opaque, id, since, alpha) = match &mut self.stage {
            Stage::Uploading { frames, .. } => {
                let took = frames.map_or(target, |(took, _)| took);
                *frames = Some((took, target));
                return None;
            }
            Stage::Ready {
                of,
                texture,
                opaque,
                id,
                since,
                alpha,
            } => (of, texture, opaque, id, since, alpha),
            _ => return None,
        };
        let shown = target.saturating_duration_since(*since.get_or_insert(target));
        *alpha = (shown.as_secs_f32() / FADE.as_secs_f32()).min(1.0);
        Some(SceneSky {
            id: id.clone(),
            texture: Rc::clone(texture) as Rc<dyn Any>,
            opaque: *opaque,
            look: SkyLook {
                view,
                wrap: image::wrap(of),
                alpha: *alpha,
            },
        })
    }

    /// Whether it is on its way to the GPU, or the last frame drew it still coming in: with
    /// nothing else in motion, the next frame brings it on.
    fn comes_in(&self) -> bool {
        match self.stage {
            Stage::Uploading { .. } => true,
            Stage::Ready { alpha, .. } => alpha < 1.0,
            _ => false,
        }
    }

    /// Lets go of the image and its texture.
    fn let_go(&mut self) {
        self.stage = Stage::None;
    }
}

impl State {
    /// What wakes the loop once a sky's image was read.
    pub(crate) fn set_sky_wake(&mut self, wake: Wake) {
        self.overview.sky.wake = Some(wake);
    }

    /// Whether a cube shows on an output: the built-in one, or a declared mode's.
    fn cube_shows(&self) -> bool {
        let declared = self.overview.declared.as_ref();
        self.overview.cube.is_some()
            || declared
                .is_some_and(|open| (open.cube.as_ref()).is_some_and(|cube| cube.seen().is_some()))
    }

    /// Once a loop before the frames: the sky behind the cube moves on, its texture `store`'s
    /// (the module's table).
    pub(crate) fn run_sky(
        &mut self,
        store: &mut impl SkyStore<Texture = VkTexture, Error = impl std::fmt::Display>,
    ) {
        let shows = self.cube_shows();
        if !shows && self.overview.sky.is_none() {
            return;
        }
        let configured = self.config().effects.skydome.clone();
        let now = self.clock.now();
        let sky = &mut self.overview.sky;
        if sky.run(configured.as_ref(), shows, now, &self.census, store) {
            self.redraw_moved();
        }
    }

    /// The sky behind the cube that output `id` shows in the frame of `target`, if it is ready.
    pub(crate) fn scene_sky(&mut self, id: OutputId, target: MonoTime) -> Option<SceneSky> {
        let (prism, pose) = self.cube_seen(id, target)?;
        let view = prism.directions(&pose)?;
        self.overview.sky.behind(view, target)
    }

    /// Whether output `id`, which shows the cube, needs another frame for the sky behind it.
    pub(crate) fn sky_needs_frame(&self, id: OutputId) -> bool {
        self.overview.sky.comes_in()
            && self.cube_shows()
            && self
                .overview_shown()
                .is_some_and(|(_, output)| output == id)
    }

    /// The stage of the sky behind the cube, by its name in the module's table.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn sky_stage(&self) -> &'static str {
        self.overview.sky.stage.name()
    }

    /// The device was lost, or the session ends: the sky's texture goes.
    pub(crate) fn let_go_of_sky(&mut self) {
        self.overview.sky.let_go();
    }
}
