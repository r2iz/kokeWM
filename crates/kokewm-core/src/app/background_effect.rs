// SPDX-License-Identifier: GPL-3.0-or-later
//! The blur clients ask for behind their surfaces (`protocols::background_effect`), under
//! config.toml's `[effects.client_blur]`.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use super::State;
use crate::config::ClientBlurConfig;
use crate::protocols::background_effect::{BackgroundEffectHandler, BackgroundEffects};

impl BackgroundEffectHandler for State {
    fn background_effects(&mut self) -> &mut BackgroundEffects {
        &mut self.background_effects
    }
}

impl State {
    /// How the blurs clients ask for are drawn; `None` while they are switched off, and before
    /// a client asked for one.
    pub(crate) fn client_blur_settings(&self) -> Option<ClientBlurConfig> {
        let blur = self.config().effects.client_blur;
        (blur.enabled && self.background_effects.asked()).then_some(blur)
    }

    /// `[effects.client_blur]` changed from `previous`: the clients are told whether a blur is
    /// drawn, and every output draws again.
    pub(super) fn client_blur_configured(&mut self, previous: &ClientBlurConfig) {
        let blur = self.config().effects.client_blur;
        if blur == *previous {
            return;
        }
        self.background_effects
            .set_enabled::<Self>(&self.display, blur.enabled);
        self.redraw_scene();
    }
}
