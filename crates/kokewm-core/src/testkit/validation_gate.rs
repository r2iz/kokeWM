// SPDX-License-Identifier: GPL-3.0-or-later
//! The validation gate of a session test (ADR-014 decision 9): the test fails if the device
//! of its session counted a validation message, those of the device's destruction included.

use std::sync::Arc;

use koke_gpu::{Diagnostics, GpuDevice, Severity};

/// Watches the diagnostics of one device without holding the device. Dropped once the
/// device is destroyed, it fails the test if the device counted a validation message;
/// dropped while the device lives, it fails the test, as it would miss the messages of the
/// destruction. A test that is failing already is left to its own panic.
#[derive(Debug)]
pub(crate) struct ValidationGate {
    diagnostics: Arc<Diagnostics>,
}

impl ValidationGate {
    /// The gate of `device`.
    pub(crate) fn new(device: &GpuDevice) -> Self {
        Self {
            diagnostics: device.diagnostics(),
        }
    }
}

impl Drop for ValidationGate {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        // The device holds its diagnostics until it is destroyed (with validation, its
        // instance until after vkDestroyInstance).
        assert_eq!(
            Arc::strong_count(&self.diagnostics),
            1,
            "the device outlives its validation gate, which would miss the messages of its \
             destruction"
        );
        let count = self.diagnostics.error_count();
        if count > 0 {
            let messages: Vec<String> = self
                .diagnostics
                .messages()
                .into_iter()
                .filter(|m| m.severity >= Severity::Warning)
                .filter(|m| m.id_name != "Loader Message")
                .map(|m| format!("[{:?}] {}: {}", m.severity, m.id_name, m.text))
                .collect();
            panic!("{count} validation errors:\n{}", messages.join("\n"));
        }
    }
}
