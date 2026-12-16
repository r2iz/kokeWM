// SPDX-License-Identifier: GPL-3.0-or-later
//! What `effects status` tells of the users' shaders (G5, m7-plan 4.7; J-5566, J-7231): each
//! key the app's table holds with its live state (a ready one's pipeline built or pending),
//! and each key the trial records quarantined with this build, the table's or not (a
//! declaration of one is refused `QUARANTINED`), with its trial and whether the user watch sent
//! it back. Pure: the app gives the table's rows (`State::shader_rows`).

use std::collections::BTreeMap;

use koke_ipc::reply;
use koke_policy::contract::ShaderRejection;

use crate::app::trial::TrialState;

/// What the app makes of a user's shader now (m7-plan 4.7's シェーダの状態).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShaderStatus {
    /// No declaration of it is held now.
    Absent,
    /// Its check runs.
    Checking,
    /// Checked: it draws once its pipeline is built.
    Ready,
    /// The check or the pipeline's build refused it, for this reason (a `ShaderRejection`
    /// name of the contract, such as `LOOP`).
    Rejected(String),
    /// Its trial failed with this build.
    Quarantined,
}

/// Where a ready shader's pipeline is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pipeline {
    /// Its frames draw its fallback until its pipeline is built.
    Pending,
    /// Built in the renderer's table: its frames draw with it.
    Built,
}

/// One user's shader as `effects status` tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShaderRow {
    /// The SHA-256 of its declared words.
    pub(crate) key: [u8; 32],
    pub(crate) status: ShaderStatus,
    pub(crate) trial: TrialState,
    /// The user watch sent it back to its fallback for the session.
    pub(crate) sent_back: bool,
    /// A ready one's pipeline.
    pub(crate) pipeline: Option<Pipeline>,
}

/// The reply's shaders of the table's `rows` and the keys `quarantined` with this build, by
/// their keys: a quarantined key is told `quarantined`, whatever the table makes of it.
pub(crate) fn shader_states(
    rows: impl IntoIterator<Item = ShaderRow>,
    quarantined: &[[u8; 32]],
) -> Vec<reply::ShaderState> {
    let mut by_key: BTreeMap<[u8; 32], ShaderRow> =
        rows.into_iter().map(|row| (row.key, row)).collect();
    for &key in quarantined {
        let row = by_key.entry(key).or_insert(ShaderRow {
            key,
            status: ShaderStatus::Quarantined,
            trial: TrialState::Quarantined,
            sent_back: false,
            pipeline: None,
        });
        row.status = ShaderStatus::Quarantined;
        row.trial = TrialState::Quarantined;
        row.pipeline = None;
    }
    by_key.into_values().map(shader_state).collect()
}

fn shader_state(row: ShaderRow) -> reply::ShaderState {
    let (state, reason) = match row.status {
        ShaderStatus::Absent => ("absent", None),
        ShaderStatus::Checking => ("checking", None),
        ShaderStatus::Ready => ("ready", None),
        ShaderStatus::Rejected(reason) => ("rejected", Some(reason)),
        ShaderStatus::Quarantined => ("quarantined", None),
    };
    reply::ShaderState {
        key: row.key.iter().map(|b| format!("{b:02x}")).collect(),
        state: state.into(),
        reason,
        trial: trial_name(row.trial).into(),
        reverted: row.sent_back.then(|| "user".into()),
        pipeline: row.pipeline.map(|pipeline| {
            match pipeline {
                Pipeline::Pending => "pending",
                Pipeline::Built => "built",
            }
            .into()
        }),
    }
}

/// A refusal's name, as the contract's `ShaderRejection` names it (such as `LOOP`).
pub(crate) fn rejection_name(reason: ShaderRejection) -> &'static str {
    match reason {
        ShaderRejection::Form => "FORM",
        ShaderRejection::Invalid => "INVALID",
        ShaderRejection::Loop => "LOOP",
        ShaderRejection::Limit => "LIMIT",
        ShaderRejection::Interface => "INTERFACE",
        ShaderRejection::UnrollBudget => "UNROLL_BUDGET",
        ShaderRejection::CompileBudget => "COMPILE_BUDGET",
        ShaderRejection::NoTools => "NO_TOOLS",
        ShaderRejection::Driver => "DRIVER",
        ShaderRejection::Quarantined => "QUARANTINED",
    }
}

/// A trial state's name, as `effects status` tells it.
pub(crate) fn trial_name(trial: TrialState) -> &'static str {
    match trial {
        TrialState::Untried => "untried",
        TrialState::Trying => "trying",
        TrialState::Proven => "proven",
        TrialState::Quarantined => "quarantined",
    }
}

#[cfg(test)]
mod tests {
    use super::{ShaderRow, ShaderStatus, shader_states};
    use crate::app::trial::TrialState;

    fn row(key: u8, status: ShaderStatus, trial: TrialState, sent_back: bool) -> ShaderRow {
        ShaderRow {
            key: [key; 32],
            status,
            trial,
            sent_back,
            pipeline: None,
        }
    }

    /// The table's rows by their keys, each state with its name and a rejection's reason; a
    /// quarantined key is told quarantined, the table's or not; nothing without shaders.
    #[test]
    fn the_table_and_the_quarantine_make_the_rows() {
        assert_eq!(shader_states([], &[]), vec![]);
        let rows = [
            row(3, ShaderStatus::Ready, TrialState::Proven, true),
            row(
                1,
                ShaderStatus::Rejected("LOOP".into()),
                TrialState::Untried,
                false,
            ),
            row(2, ShaderStatus::Ready, TrialState::Trying, false),
            row(4, ShaderStatus::Checking, TrialState::Untried, false),
            row(5, ShaderStatus::Absent, TrialState::Untried, false),
        ];
        let states = shader_states(rows, &[[2; 32], [9; 32]]);
        let shown: Vec<String> = states
            .iter()
            .map(|s| {
                let reason = s.reason.as_deref().unwrap_or("-");
                let back = s.reverted.as_deref().unwrap_or("-");
                format!("{} {} {reason} {} {back}", &s.key[..2], s.state, s.trial)
            })
            .collect();
        assert_eq!(
            shown,
            [
                "01 rejected LOOP untried -",
                "02 quarantined - quarantined -",
                "03 ready - proven user",
                "04 checking - untried -",
                "05 absent - untried -",
                "09 quarantined - quarantined -",
            ]
        );
        assert_eq!(states[5].key, "09".repeat(32));
    }

    /// G5's WIRE (J-7231): a ready row tells its pipeline, built or pending; the others none.
    #[test]
    fn a_ready_row_tells_its_pipeline() {
        use super::Pipeline;
        let mut built = row(1, ShaderStatus::Ready, TrialState::Trying, false);
        built.pipeline = Some(Pipeline::Built);
        let mut pending = row(2, ShaderStatus::Ready, TrialState::Untried, false);
        pending.pipeline = Some(Pipeline::Pending);
        let checking = row(3, ShaderStatus::Checking, TrialState::Untried, false);
        let states = shader_states([built, pending, checking], &[]);
        let pipelines: Vec<Option<&str>> = states.iter().map(|s| s.pipeline.as_deref()).collect();
        assert_eq!(pipelines, [Some("built"), Some("pending"), None]);
    }
}
