// SPDX-License-Identifier: GPL-3.0-or-later
//! Why kokeWM refused a shader, and how long it remembers that of the shader's key (m7-plan
//! 4.7's refusal table, J-5562). The names and numbers are those of freeze table 1.5's
//! `ShaderRejection`, which a [`Rejection`] becomes.

use koke_gpu::spirv_bounds::BoundsError;

/// Why a shader was refused.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Rejection {
    /// Its form before the tools, or a type walk past its caps.
    Form,
    /// `spirv-opt` or `spirv-val` refused it.
    Invalid,
    /// A loop, a branch back or a call is left after R2S.
    Loop,
    /// Past the instructions, samples, id bound or words.
    Limit,
    /// Its push block, bindings, input or output do not match its kind.
    Interface,
    /// The checking child or a tool ran out of its time or memory (an unroll too large).
    UnrollBudget,
    /// Making its pipeline ran out of the helper's time or memory.
    CompileBudget,
    /// `spirv-opt` or `spirv-val` is not there.
    NoTools,
    /// The helper that makes its pipeline died.
    Driver,
    /// It was on trial when the device was lost or kokeWM went down.
    Quarantined,
}

/// How long a refusal is kept for its key.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kept {
    /// For the session: a resend of the key is answered at once with the same refusal.
    Session,
    /// For the session, and tried again at the next start (the cause may go away).
    SessionThenRetry,
    /// On disk by (the output words' SHA-256, the driver's id), across starts (J-5507). The
    /// record is the pipeline helper's.
    Disk,
    /// By the trial markers, until a reset.
    UntilReset,
    /// For the connection only: the checking child failed on its own (its wall deadline, a
    /// broken answer), not the shader nor a tool's limit (J-7188 as choice (d) settled it).
    Connection,
}

impl Kept {
    /// Whether the session's memory of refused keys holds it (a resend is answered at once,
    /// without a child).
    pub(crate) const fn in_session(self) -> bool {
        matches!(self, Self::Session | Self::SessionThenRetry | Self::Disk)
    }
}

impl Rejection {
    /// How long it is kept.
    pub(crate) const fn kept(self) -> Kept {
        match self {
            Self::Form
            | Self::Invalid
            | Self::Loop
            | Self::Limit
            | Self::Interface
            | Self::UnrollBudget => Kept::Session,
            Self::CompileBudget => Kept::Disk,
            Self::Quarantined => Kept::UntilReset,
            Self::NoTools | Self::Driver => Kept::SessionThenRetry,
        }
    }

    /// Its number in the checking child's answer (as the contract's `ShaderRejection`).
    pub(crate) const fn number(self) -> u32 {
        match self {
            Self::Form => 1,
            Self::Invalid => 2,
            Self::Loop => 3,
            Self::Limit => 4,
            Self::Interface => 5,
            Self::UnrollBudget => 6,
            Self::CompileBudget => 7,
            Self::NoTools => 8,
            Self::Driver => 9,
            Self::Quarantined => 10,
        }
    }

    /// The refusal of `number`, if it names one.
    pub(crate) fn from_number(number: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.number() == number)
    }

    /// Every refusal.
    pub(crate) const ALL: [Self; 10] = [
        Self::Form,
        Self::Invalid,
        Self::Loop,
        Self::Limit,
        Self::Interface,
        Self::UnrollBudget,
        Self::CompileBudget,
        Self::NoTools,
        Self::Driver,
        Self::Quarantined,
    ];
}

impl From<&BoundsError> for Rejection {
    fn from(error: &BoundsError) -> Self {
        match error {
            BoundsError::Form(_) => Self::Form,
            BoundsError::Loop(_) => Self::Loop,
            BoundsError::Limit { .. } => Self::Limit,
            BoundsError::Interface(_) => Self::Interface,
        }
    }
}

impl From<Rejection> for koke_policy::contract::ShaderRejection {
    fn from(reason: Rejection) -> Self {
        match reason {
            Rejection::Form => Self::Form,
            Rejection::Invalid => Self::Invalid,
            Rejection::Loop => Self::Loop,
            Rejection::Limit => Self::Limit,
            Rejection::Interface => Self::Interface,
            Rejection::UnrollBudget => Self::UnrollBudget,
            Rejection::CompileBudget => Self::CompileBudget,
            Rejection::NoTools => Self::NoTools,
            Rejection::Driver => Self::Driver,
            Rejection::Quarantined => Self::Quarantined,
        }
    }
}

/// A refusal with the words for why, cut to [`LOG_BYTES`] (`ShaderRejected.log`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rejected {
    pub(crate) reason: Rejection,
    pub(crate) log: String,
    /// Whether it is the checking child's own failure, kept for the connection only.
    pub(crate) transient: bool,
}

/// The most bytes of a refusal's log (freeze table 1.7).
pub(crate) const LOG_BYTES: usize = 4096;

impl Rejected {
    /// `reason` with `log` cut to [`LOG_BYTES`] at a character boundary.
    pub(crate) fn new(reason: Rejection, log: impl Into<String>) -> Self {
        let mut log = log.into();
        if log.len() > LOG_BYTES {
            let mut end = LOG_BYTES;
            while !log.is_char_boundary(end) {
                end -= 1;
            }
            log.truncate(end);
        }
        Self {
            reason,
            log,
            transient: false,
        }
    }

    /// `reason` (the contract has no reason of its own for it) for a failure of the checking
    /// child itself: kept for the connection only ([`Kept::Connection`]).
    pub(crate) fn transient(reason: Rejection, log: impl Into<String>) -> Self {
        Self {
            transient: true,
            ..Self::new(reason, log)
        }
    }

    /// How long it is kept: its reason's rule, or the connection only for a transient one.
    pub(crate) fn kept(&self) -> Kept {
        if self.transient {
            Kept::Connection
        } else {
            self.reason.kept()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kept, LOG_BYTES, Rejected, Rejection};

    /// m7-plan 4.7's refusal table: what each reason is kept for.
    #[test]
    fn each_refusal_is_kept_as_the_table_says() {
        use Rejection::*;
        for (reason, kept) in [
            (Form, Kept::Session),
            (Invalid, Kept::Session),
            (Loop, Kept::Session),
            (Limit, Kept::Session),
            (Interface, Kept::Session),
            (UnrollBudget, Kept::Session),
            (CompileBudget, Kept::Disk),
            (Quarantined, Kept::UntilReset),
            (NoTools, Kept::SessionThenRetry),
            (Driver, Kept::SessionThenRetry),
        ] {
            assert_eq!(reason.kept(), kept, "{reason:?}");
        }
        assert!(!Kept::UntilReset.in_session(), "the trial markers keep it");
    }

    #[test]
    fn numbers_are_the_contracts_and_round_trip() {
        for (n, reason) in (1..).zip(Rejection::ALL) {
            assert_eq!(reason.number(), n);
            assert_eq!(Rejection::from_number(n), Some(reason));
        }
        assert_eq!(Rejection::from_number(0), None);
        assert_eq!(Rejection::from_number(11), None);
    }

    #[test]
    fn each_refusal_is_the_contracts_of_the_same_name() {
        use koke_policy::contract::ShaderRejection as Told;
        for (reason, told) in [
            (Rejection::Form, Told::Form),
            (Rejection::Invalid, Told::Invalid),
            (Rejection::Loop, Told::Loop),
            (Rejection::Limit, Told::Limit),
            (Rejection::Interface, Told::Interface),
            (Rejection::UnrollBudget, Told::UnrollBudget),
            (Rejection::CompileBudget, Told::CompileBudget),
            (Rejection::NoTools, Told::NoTools),
            (Rejection::Driver, Told::Driver),
            (Rejection::Quarantined, Told::Quarantined),
        ] {
            assert_eq!(Told::from(reason), told);
        }
    }

    #[test]
    fn logs_are_cut_at_4_kib_on_a_character() {
        let long = "é".repeat(LOG_BYTES);
        let cut = Rejected::new(Rejection::Invalid, long);
        assert!(cut.log.len() <= LOG_BYTES);
        assert!(cut.log.len() > LOG_BYTES - 2);
    }
}
