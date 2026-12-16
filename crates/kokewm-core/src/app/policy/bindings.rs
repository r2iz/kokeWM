// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's key bindings (m2-plan 3.5): what it declared (`SetBindings`, and
//! FloatingPolicy's own at the start), read into the key router's table in the policy tier
//! with their flags (repeat, when locked, when inhibited) on top of the configuration's
//! bindings (whose Mod key they are written with), what each binding the table took does,
//! and which policy declared them (its callbacks are its own to answer). A declaration the
//! table refuses (bound already, by the configuration too, an emergency combination's, a
//! key of the input method) is dropped with its reason, which the policy is told; the
//! others stay.
//!
//! While the policy process does not decide, FloatingPolicy does in its stead (m2-plan
//! 3.12): the process's bindings stay, and each stands in with FloatingPolicy's binding of
//! the same keys ([`PolicyBindings::stand_in`]; its Alt+Tab is FloatingPolicy's cycle,
//! which reaches the windows the process hid), or with nothing (m2-plan 3.5).

use koke_policy::contract::{self, BindingAction, BindingDecl};

use crate::input::binding::{Action, BindingFlags, BindingSpec, PolicyBindingId, Tier};
use crate::input::table::{BindingTable, DeclareError};

/// A declaration of the policy that the table refused, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refused {
    pub(crate) spec: String,
    pub(crate) reason: DeclareError,
}

/// Which policy declared the bindings.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Declarer {
    /// The built-in FloatingPolicy.
    Builtin,
    /// The policy process, with `SetBindings`.
    Policy,
}

/// The policy's bindings: see the module documentation.
#[derive(Debug)]
pub(crate) struct PolicyBindings {
    /// The table the declarations go on: the configuration's, whose Mod they are written
    /// with.
    base: BindingTable,
    declared: Vec<BindingDecl>,
    declarer: Declarer,
    /// The keys of the binding of each id and what it does: the declarations the table
    /// took, in order.
    actions: Vec<(BindingSpec, BindingAction)>,
    /// FloatingPolicy's declarations, the stand-ins of the policy process's.
    builtin: Vec<BindingDecl>,
}

impl PolicyBindings {
    /// No bindings yet, to be declared on `base`.
    pub(crate) fn new(base: BindingTable) -> Self {
        Self {
            base,
            declared: Vec::new(),
            declarer: Declarer::Builtin,
            actions: Vec::new(),
            builtin: Vec::new(),
        }
    }

    /// Takes the declarations of `declarer` instead of the earlier ones: returns the
    /// router's table with them, and those it refused.
    pub(crate) fn declare(
        &mut self,
        declared: Vec<BindingDecl>,
        declarer: Declarer,
    ) -> (BindingTable, Vec<Refused>) {
        if declarer == Declarer::Builtin {
            self.builtin.clone_from(&declared);
        }
        self.declared = declared;
        self.declarer = declarer;
        self.read()
    }

    /// Which policy declared the bindings.
    pub(crate) fn declarer(&self) -> Declarer {
        self.declarer
    }

    /// The declarations, as declared.
    pub(crate) fn declared(&self) -> &[BindingDecl] {
        &self.declared
    }

    /// Declares the declarations again, on `base` instead (see [`Self::declare`]).
    pub(crate) fn set_base(&mut self, base: BindingTable) -> (BindingTable, Vec<Refused>) {
        self.base = base;
        self.read()
    }

    /// What the binding of `id` does.
    pub(crate) fn action(&self, id: PolicyBindingId) -> Option<&BindingAction> {
        self.taken(id).map(|(_, action)| action)
    }

    /// What FloatingPolicy binds the keys of the binding of `id` to: what they do while the
    /// policy process that declared it does not decide. `None` when FloatingPolicy does not
    /// bind them.
    pub(crate) fn stand_in(&self, id: PolicyBindingId) -> Option<&BindingAction> {
        let (keys, _) = self.taken(id)?;
        let mod_key = self.base.mod_key();
        self.builtin.iter().find_map(|decl| {
            BindingSpec::parse(&decl.spec, mod_key)
                .is_ok_and(|spec| spec.same_keys(keys))
                .then_some(&decl.action)
        })
    }

    fn taken(&self, id: PolicyBindingId) -> Option<&(BindingSpec, BindingAction)> {
        self.actions.get(usize::try_from(id.0).ok()?)
    }

    /// The base table with the declarations, which numbers the bindings it takes in order.
    fn read(&mut self) -> (BindingTable, Vec<Refused>) {
        let mut table = self.base.clone();
        let mut refused = Vec::new();
        self.actions.clear();
        for BindingDecl {
            spec,
            action,
            flags,
        } in &self.declared
        {
            let Ok(index) = u32::try_from(self.actions.len()) else {
                break;
            };
            let id = PolicyBindingId(index);
            let taken = BindingSpec::parse(spec, table.mod_key())
                .map_err(DeclareError::from)
                .and_then(|keys| {
                    let action = Action::Policy(id);
                    table
                        .declare(Tier::Policy, spec, table_flags(*flags), action)
                        .map(|_| keys)
                });
            match taken {
                Ok(keys) => self.actions.push((keys, action.clone())),
                Err(reason) => refused.push(Refused {
                    spec: spec.clone(),
                    reason,
                }),
            }
        }
        (table, refused)
    }
}

/// The table's flags of a declaration's: a policy never binds a key of the input method.
fn table_flags(
    contract::BindingFlags {
        repeat,
        when_locked,
        when_inhibited,
    }: contract::BindingFlags,
) -> BindingFlags {
    BindingFlags {
        repeat,
        when_locked,
        when_inhibited,
        ime_key: false,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_policy::contract::{self, BindingAction, BindingDecl, CallbackId, WindowAction};
    use koke_policy::{CYCLE_BACKWARD, CYCLE_FORWARD, FloatingPolicy};
    use koke_time::MonoTime;
    use smithay::input::keyboard::{Keycode, Keysym, keysyms};

    use super::{Declarer, PolicyBindings, Refused};
    use crate::input::KeyInput;
    use crate::input::binding::{Action, BindingFlags, ModKey, Mods, PolicyBindingId, Tier};
    use crate::input::keys::{KeyRoute, KeyRouter, RouteContext};
    use crate::input::table::{BindingRefused, BindingTable, DeclareError};

    const ALT: Mods = Mods {
        ctrl: false,
        alt: true,
        shift: false,
        logo: false,
    };
    const SUPER: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
        logo: true,
    };

    /// The action `table` gives `sym` (on a key of no consequence) with `mods` held.
    fn bound(table: BindingTable, sym: u32, mods: Mods) -> Option<Action> {
        let mut router = KeyRouter::new(table.mod_key());
        router.set_bindings(table);
        let syms = [Keysym::new(sym)];
        let key = KeyInput {
            code: Keycode::new(100),
            pressed: true,
            mods,
            syms: &syms,
            raw_syms: &syms,
            time: MonoTime::ORIGIN,
        };
        match router.route(&key, &RouteContext::default()) {
            KeyRoute::Action(action) => Some(action),
            _ => None,
        }
    }

    fn decl(spec: &str, action: BindingAction) -> BindingDecl {
        BindingDecl {
            spec: spec.into(),
            action,
            flags: contract::BindingFlags::default(),
        }
    }

    fn close() -> BindingAction {
        BindingAction::Focused(WindowAction::Close)
    }

    #[test]
    fn the_floating_policys_bindings_are_all_taken() {
        let mut bindings = PolicyBindings::new(BindingTable::new(ModKey::Super));
        let (table, refused) = bindings.declare(FloatingPolicy::bindings(), Declarer::Builtin);
        assert_eq!(refused, []);

        let Some(Action::Policy(tab)) = bound(table.clone(), keysyms::KEY_Tab, ALT) else {
            panic!("Alt+Tab is bound");
        };
        assert_eq!(
            bindings.action(tab),
            Some(&BindingAction::Callback(CYCLE_FORWARD))
        );
        let shifted = Mods { shift: true, ..ALT };
        let Some(Action::Policy(back)) = bound(table.clone(), keysyms::KEY_Tab, shifted) else {
            panic!("Alt+Shift+Tab is bound");
        };
        assert_eq!(
            bindings.action(back),
            Some(&BindingAction::Callback(CYCLE_BACKWARD))
        );
        for (sym, mods) in [(keysyms::KEY_q, SUPER), (keysyms::KEY_F4, ALT)] {
            let Some(Action::Policy(id)) = bound(table.clone(), sym, mods) else {
                panic!("{sym:#x} is bound");
            };
            assert_eq!(bindings.action(id), Some(&close()));
        }
    }

    #[test]
    fn a_refused_declaration_goes_with_its_reason_and_the_others_stay() {
        let mut bindings = PolicyBindings::new(BindingTable::new(ModKey::Super));
        let (table, refused) = bindings.declare(
            vec![
                decl("Mod+Q", close()),
                decl("Ctrl+Alt+F1", close()),
                decl("Mod+Q", BindingAction::Callback(CallbackId(7))),
                decl("Mod+", close()),
                decl("Mod+W", BindingAction::Callback(CallbackId(8))),
            ],
            Declarer::Policy,
        );

        assert_eq!(
            refused,
            [
                Refused {
                    spec: "Ctrl+Alt+F1".into(),
                    reason: BindingRefused::Held(Tier::Emergency).into(),
                },
                Refused {
                    spec: "Mod+Q".into(),
                    reason: BindingRefused::Held(Tier::Policy).into(),
                },
                Refused {
                    spec: "Mod+".into(),
                    reason: DeclareError::Unreadable(
                        crate::input::binding::BindingError::EmptyPart
                    ),
                },
            ]
        );
        let Some(Action::Policy(w)) = bound(table.clone(), keysyms::KEY_w, SUPER) else {
            panic!("Mod+W is bound");
        };
        assert_eq!(
            bindings.action(w),
            Some(&BindingAction::Callback(CallbackId(8)))
        );
        let Some(Action::Policy(q)) = bound(table, keysyms::KEY_q, SUPER) else {
            panic!("Mod+Q is bound");
        };
        assert_eq!(bindings.action(q), Some(&close()), "the first one");
        assert_eq!(bindings.action(PolicyBindingId(2)), None);
    }

    /// A declaration's flags go with its binding: one flagged so applies while the screen is
    /// locked or a client inhibits the shortcuts, and repeats while its key is held; one
    /// without flags does neither.
    #[test]
    fn the_flags_of_a_declaration_go_with_its_binding() {
        let mut bindings = PolicyBindings::new(BindingTable::new(ModKey::Super));
        let flagged = BindingDecl {
            flags: contract::BindingFlags {
                repeat: true,
                when_locked: true,
                when_inhibited: true,
            },
            ..decl("Mod+W", BindingAction::Callback(CallbackId(8)))
        };
        let (table, refused) =
            bindings.declare(vec![flagged, decl("Mod+E", close())], Declarer::Policy);
        assert_eq!(refused, []);
        let mut router = KeyRouter::new(table.mod_key());
        router.set_bindings(table);
        let press = |router: &mut KeyRouter, code: u32, sym: u32, cx: &RouteContext| {
            let syms = [Keysym::new(sym)];
            let key = KeyInput {
                code: Keycode::new(code),
                pressed: true,
                mods: SUPER,
                syms: &syms,
                raw_syms: &syms,
                time: MonoTime::ORIGIN,
            };
            router.route(&key, cx)
        };
        let free = RouteContext::default();
        let locked = RouteContext {
            locked: true,
            ..free
        };
        let inhibited = RouteContext {
            shortcuts_inhibited: true,
            ..free
        };

        let KeyRoute::Action(Action::Policy(w)) = press(&mut router, 30, keysyms::KEY_w, &free)
        else {
            panic!("Mod+W is bound");
        };
        let later = MonoTime::from_since_origin(Duration::from_secs(10));
        assert_eq!(
            router.repeat_due(later, &free),
            Some(Action::Policy(w)),
            "Mod+W repeats while its key is held"
        );
        assert_eq!(
            bindings.action(w),
            Some(&BindingAction::Callback(CallbackId(8)))
        );
        for (code, cx) in [(40, locked), (50, inhibited)] {
            assert_eq!(
                press(&mut router, code, keysyms::KEY_w, &cx),
                KeyRoute::Action(Action::Policy(w)),
                "{cx:?}"
            );
            assert_eq!(
                press(&mut router, code + 1, keysyms::KEY_e, &cx),
                KeyRoute::Client,
                "{cx:?}"
            );
        }
    }

    #[test]
    fn new_declarations_replace_the_old_ones() {
        let mut bindings = PolicyBindings::new(BindingTable::new(ModKey::Super));
        bindings.declare(vec![decl("Mod+Q", close())], Declarer::Policy);

        let (table, _) = bindings.declare(vec![decl("Mod+W", close())], Declarer::Policy);

        assert_eq!(bound(table.clone(), keysyms::KEY_q, SUPER), None);
        assert!(bound(table, keysyms::KEY_w, SUPER).is_some());
    }

    #[test]
    fn the_declarations_are_read_again_with_a_new_mod_key() {
        let mut bindings = PolicyBindings::new(BindingTable::new(ModKey::Super));
        bindings.declare(vec![decl("Mod+Q", close())], Declarer::Policy);

        let (table, refused) = bindings.set_base(BindingTable::new(ModKey::Alt));

        assert_eq!(refused, []);
        assert_eq!(table.mod_key(), ModKey::Alt);
        assert_eq!(bound(table.clone(), keysyms::KEY_q, SUPER), None);
        let Some(Action::Policy(id)) = bound(table, keysyms::KEY_q, ALT) else {
            panic!("Alt+Q is bound");
        };
        assert_eq!(bindings.action(id), Some(&close()));
    }

    #[test]
    fn the_bindings_of_the_base_win_and_stay() {
        let mut base = BindingTable::new(ModKey::Super);
        base.declare(Tier::Config, "Mod+Q", BindingFlags::default(), Action::Exit)
            .expect("declared");
        let mut bindings = PolicyBindings::new(BindingTable::new(ModKey::Super));
        bindings.declare(
            vec![
                decl("Mod+Q", close()),
                decl("Mod+W", BindingAction::Callback(CallbackId(8))),
            ],
            Declarer::Policy,
        );

        let (table, refused) = bindings.set_base(base);

        assert_eq!(
            refused,
            [Refused {
                spec: "Mod+Q".into(),
                reason: BindingRefused::Held(Tier::Config).into(),
            }]
        );
        assert_eq!(
            bound(table.clone(), keysyms::KEY_q, SUPER),
            Some(Action::Exit)
        );
        let Some(Action::Policy(w)) = bound(table, keysyms::KEY_w, SUPER) else {
            panic!("Mod+W is bound");
        };
        assert_eq!(
            bindings.action(w),
            Some(&BindingAction::Callback(CallbackId(8))),
            "the ids count the declarations taken"
        );
    }

    /// The policy process's keys do what FloatingPolicy binds the same keys to while it does
    /// not decide, however it writes them; keys FloatingPolicy does not bind have no stand-in.
    #[test]
    fn a_binding_stands_in_with_floating_policys_on_the_same_keys() {
        let mut bindings = PolicyBindings::new(BindingTable::new(ModKey::Super));
        bindings.declare(FloatingPolicy::bindings(), Declarer::Builtin);
        bindings.declare(
            vec![
                decl("Shift+Alt+Tab", BindingAction::Callback(CallbackId(7))),
                decl("Mod+B", BindingAction::Callback(CallbackId(8))),
                decl("Super+Q", BindingAction::Callback(CallbackId(9))),
            ],
            Declarer::Policy,
        );

        assert_eq!(
            bindings.stand_in(PolicyBindingId(0)),
            Some(&BindingAction::Callback(CYCLE_BACKWARD))
        );
        assert_eq!(bindings.stand_in(PolicyBindingId(1)), None);
        assert_eq!(bindings.stand_in(PolicyBindingId(2)), Some(&close()));
        assert_eq!(
            bindings.stand_in(PolicyBindingId(3)),
            None,
            "no such binding"
        );
    }
}
