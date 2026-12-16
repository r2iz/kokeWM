// SPDX-License-Identifier: GPL-3.0-or-later
//! Validation layer messages (the debug messenger callback) and the errors koke-gpu reports
//! itself, with their counters.
//!
//! The callback runs on any thread the driver or layer chooses, so it only touches atomics
//! and a mutex it never blocks on, and it never unwinds into Vulkan.

use std::ffi::{CStr, c_void};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ash::vk;

/// The validation messages of one device and the errors koke-gpu reports on it. Shared
/// across threads; the callback never panics.
#[derive(Debug, Default)]
pub struct Diagnostics {
    errors: AtomicU64,
    messages: Mutex<Vec<ValidationMessage>>,
    /// Messages that could not be stored because the list was busy.
    unrecorded: AtomicU64,
}

impl Diagnostics {
    /// Validation messages of severity Warning or higher that are not in the allowlist, and
    /// the errors koke-gpu reports itself.
    pub fn error_count(&self) -> u64 {
        self.errors.load(Ordering::SeqCst)
    }

    /// Every recorded message.
    pub fn messages(&self) -> Vec<ValidationMessage> {
        self.messages
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Counts an error that koke-gpu finds itself, under `id_name`, as a validation error,
    /// whether or not the device has validation.
    pub(crate) fn report_error(&self, id_name: &str, text: &str) {
        self.record(Severity::Error, true, id_name, text);
    }

    fn record(&self, severity: Severity, validation: bool, id_name: &str, text: &str) {
        let counted = validation
            && severity >= Severity::Warning
            && !VALIDATION_ALLOWLIST.iter().any(|a| a.id_name == id_name);
        if counted {
            self.errors.fetch_add(1, Ordering::SeqCst);
            tracing::error!(target: "koke_gpu::validation", "{id_name}: {text}");
        } else {
            tracing::debug!(target: "koke_gpu::validation", "{severity:?} {id_name}: {text}");
        }
        let message = ValidationMessage {
            severity,
            id_name: id_name.to_owned(),
            text: text.to_owned(),
        };
        match self.messages.try_lock() {
            Ok(mut messages) => messages.push(message),
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner().push(message),
            Err(std::sync::TryLockError::WouldBlock) => {
                self.unrecorded.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
}

/// The severity of a validation message.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Verbose.
    Verbose,
    /// Info.
    Info,
    /// Warning.
    Warning,
    /// Error.
    Error,
}

impl Severity {
    fn from_vk(s: vk::DebugUtilsMessageSeverityFlagsEXT) -> Self {
        if s.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
            Severity::Error
        } else if s.contains(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING) {
            Severity::Warning
        } else if s.contains(vk::DebugUtilsMessageSeverityFlagsEXT::INFO) {
            Severity::Info
        } else {
            Severity::Verbose
        }
    }
}

/// One validation message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationMessage {
    /// The severity.
    pub severity: Severity,
    /// The message id name (a VUID, a SYNC-HAZARD name, or koke-gpu's own, such as
    /// `koke-gpu-allocator-leak`).
    pub id_name: String,
    /// The message text.
    pub text: String,
}

/// A validation message that does not count as an error, with the reason it is allowed.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Allowed {
    pub(crate) id_name: &'static str,
    #[expect(dead_code, reason = "read by reviewers of the allowlist, not by code")]
    pub(crate) reason: &'static str,
    #[expect(dead_code, reason = "read by reviewers of the allowlist, not by code")]
    pub(crate) link: &'static str,
}

/// Messages that are not counted. Every entry is reviewed for its reason.
pub(crate) const VALIDATION_ALLOWLIST: &[Allowed] = &[];

/// The create info of a messenger that reports warnings and errors of every type to
/// `diagnostics`. The caller keeps `diagnostics` alive until the messenger and the instance
/// are destroyed (`device::open::Instance` holds a clone until after vkDestroyInstance).
pub(crate) fn messenger_info(
    diagnostics: &Arc<Diagnostics>,
) -> vk::DebugUtilsMessengerCreateInfoEXT<'static> {
    vk::DebugUtilsMessengerCreateInfoEXT::default()
        .message_severity(
            vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
                | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR,
        )
        .message_type(
            vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
        )
        .pfn_user_callback(Some(callback))
        .user_data(Arc::as_ptr(diagnostics).cast_mut().cast())
}

/// The debug-utils callback of every messenger of an instance.
unsafe extern "system" fn callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    types: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    user: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: `user` is a Diagnostics that the instance keeps alive until after
    // vkDestroyInstance (`messenger_info`).
    let diagnostics = unsafe { &*user.cast::<Diagnostics>() };
    // SAFETY: Vulkan passes callback data that is valid for the duration of this call.
    let data = unsafe { data.as_ref() };
    let string = |s: Option<&CStr>| s.map(|s| s.to_string_lossy().into_owned());
    let _ = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let id = data
            // SAFETY: the name is null or a nul-terminated string valid for this call.
            .and_then(|d| string(unsafe { d.message_id_name_as_c_str() }))
            .unwrap_or_default();
        let text = data
            // SAFETY: the message is null or a nul-terminated string valid for this call.
            .and_then(|d| string(unsafe { d.message_as_c_str() }))
            .unwrap_or_default();
        diagnostics.record(
            Severity::from_vk(severity),
            types.contains(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION),
            &id,
            &text,
        );
    }));
    vk::FALSE
}

#[cfg(test)]
mod tests {
    use super::{Diagnostics, Severity, ValidationMessage};

    #[test]
    fn counts_validation_warnings_and_errors_only() {
        let d = Diagnostics::default();
        d.record(Severity::Error, true, "VUID-x", "an error");
        d.record(
            Severity::Warning,
            true,
            "SYNC-HAZARD-WRITE-AFTER-WRITE",
            "a hazard",
        );
        d.record(Severity::Info, true, "info", "not counted");
        d.record(Severity::Warning, false, "perf", "a performance warning");
        assert_eq!(d.error_count(), 2);
        let ids: Vec<_> = d.messages().into_iter().map(|m| m.id_name).collect();
        assert_eq!(
            ids,
            ["VUID-x", "SYNC-HAZARD-WRITE-AFTER-WRITE", "info", "perf"]
        );
    }

    #[test]
    fn an_error_koke_gpu_reports_counts_without_a_messenger() {
        let d = Diagnostics::default();
        d.report_error("koke-gpu-allocator-leak", "1 allocation(s) of 4096 bytes");
        assert_eq!(d.error_count(), 1);
        assert_eq!(
            d.messages(),
            [ValidationMessage {
                severity: Severity::Error,
                id_name: "koke-gpu-allocator-leak".to_owned(),
                text: "1 allocation(s) of 4096 bytes".to_owned(),
            }]
        );
    }
}

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
