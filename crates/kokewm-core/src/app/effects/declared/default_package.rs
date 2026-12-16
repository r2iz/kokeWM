// SPDX-License-Identifier: GPL-3.0-or-later
//! The tests' default package: the C# `Koke.Policy.Defaults` effects as a stage-4 connection
//! sends them (the wire fixture `effects-default`), and a change's choice of the one standing
//! for a built-in, gathered as the app gathers it.

use std::path::Path;

use koke_policy::contract::{Command, DeclareEffect, FromPolicy};
use koke_policy::wire::Decoder;

use crate::app::State;
use crate::fx::{DeclaredChoice, TransitionChoice, TransitionSpec, Trigger};
use crate::wm::WindowId;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proto/kokewm/policy/v1/testdata/tier4/effects-default.frames"
);

/// The default package's six declarations, checked as koke-policy takes them.
pub(crate) fn declarations() -> Vec<DeclareEffect> {
    let mut decoder = Decoder::default();
    decoder.push(&std::fs::read(Path::new(FIXTURE)).expect("the fixture"));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    commands
        .into_iter()
        .filter_map(|command| match command {
            Command::DeclareEffect(declare) => {
                Some(koke_policy::effect::check(*declare).expect("a declaration"))
            }
            _ => None,
        })
        .collect()
}

/// The default package as fx takes it, each effect standing for its built-in (fx's own look
/// tests run through it too: J-6280).
pub(crate) fn fx_effects() -> Vec<crate::fx::declared::DeclaredEffect> {
    declarations()
        .into_iter()
        .map(|declare| {
            let stands_for = declare
                .stands_for
                .and_then(super::super::stand_in::built_in)
                .expect("a default effect stands for a built-in");
            let body = declare.body.as_ref().expect("a body");
            super::compile(declare.id, 1, body)
                .expect("fx takes it")
                .standing_for(stands_for)
        })
        .collect()
}

/// The built-in whose default effect stands in for `spec`'s on a change of `trigger`, if one
/// does (the app's table, `stand_in`).
pub(crate) fn stands_in(trigger: Trigger, spec: &TransitionSpec) -> Option<crate::fx::EffectKind> {
    super::super::stand_in::stands_in(trigger, spec).and_then(super::super::stand_in::built_in)
}

/// The choice of window `id`'s change of `trigger` toward shown or hidden that runs the
/// default effect standing for `spec`'s built-in (fx has the package: `State::
/// declared_effects_changed`), with what it starts from; the built-in what runs without it.
#[cfg_attr(
    not(feature = "gpu-tests"),
    expect(dead_code, reason = "the effects' GPU tests run it")
)]
pub(crate) fn choice(
    state: &State,
    id: WindowId,
    trigger: Trigger,
    showing: bool,
    spec: &TransitionSpec,
) -> TransitionChoice {
    let stands_in =
        super::super::stand_in::stands_in(trigger, spec).expect("a default effect stands in");
    let effect = declarations()
        .into_iter()
        .find(|d| d.stands_for == Some(stands_in))
        .expect("the package holds it")
        .id
        .0;
    let choice = TransitionChoice::Declared(DeclaredChoice {
        effect,
        otherwise: Box::new(TransitionChoice::Animate(spec.clone())),
        timing: Some(spec.clone()),
        context: None,
    });
    state.with_start_context(id, trigger, showing, choice)
}

impl State {
    /// The policy's declared set is the default package (as a stage-4 host's opening batch
    /// leaves it: its effects, its Wobbly and rule, and its four overview modes), and fx and
    /// the modes take it: a backend's session, whose built-ins are retired, runs config.toml's
    /// effects and its overview actions through it.
    pub(crate) fn hold_the_default_package(&mut self) {
        let set = crate::app::policy::declarations::effects::EffectSet::of(declarations());
        self.policy.declarations_mut().declare_effects(set);
        self.follow_declared_effects();
        self.hold_the_default_wobbly();
        let modes = crate::app::policy::declarations::overviews::OverviewSet::of(
            (crate::app::overview::modes::sample::default_modes().into_iter())
                .map(std::sync::Arc::new),
        );
        self.policy.declarations_mut().declare_overviews(modes);
        self.follow_declared_overviews();
    }
}
