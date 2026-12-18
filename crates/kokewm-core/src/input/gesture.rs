// SPDX-License-Identifier: GPL-3.0-or-later
//! Finger travel in units of one transition. Only recent motion contributes to release.

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(crate) struct Travel {
    last_us: u64,
    position: f64,
    previous_raw: f64,
    speed: f64,
    inertia_ms: u16,
}

impl Travel {
    pub(crate) fn new(time_us: u64, inertia_ms: u16) -> Self {
        Self {
            last_us: time_us,
            position: 0.0,
            previous_raw: 0.0,
            speed: 0.0,
            inertia_ms,
        }
    }

    /// Discard movement past the end stops so reversing always moves the visible page.
    pub(crate) fn one_way(&mut self, raw: f64, time_us: u64) -> f64 {
        let delta = raw - std::mem::replace(&mut self.previous_raw, raw);
        self.update((self.position + delta).clamp(0., 1.), time_us);
        self.position
    }

    pub(crate) fn update(&mut self, position: f64, time_us: u64) {
        let elapsed = time_us.saturating_sub(self.last_us);
        self.speed = match elapsed {
            1..=80_000 => {
                let ms = elapsed as f64 / 1000.0;
                let weight = ms / (ms + 20.0);
                (1.0 - weight) * self.speed + weight * (position - self.position) / ms
            }
            _ => 0.0,
        };
        self.position = position;
        self.last_us = time_us;
    }

    /// A one-way action returns to its origin on reversal. The cube can turn either way.
    pub(crate) fn target(&self, time_us: u64, cancelled: bool, cube: bool) -> Option<i32> {
        if cancelled || self.position.abs() < 0.1 {
            return None;
        }
        let age = time_us
            .checked_sub(self.last_us)
            .unwrap_or(80_000)
            .min(80_000);
        let fade = 1.0 - age as f64 / 80_000.0;
        let momentum = (self.speed * f64::from(self.inertia_ms) * fade).clamp(-0.75, 0.75);
        let projected = self.position + momentum;
        if !cube {
            return (projected >= 0.5).then_some(1);
        }
        let step = projected.round().clamp(-32.0, 32.0) as i32;
        (step != 0).then_some(step)
    }
}
