// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the negotiation table, the insets, and the part each hit of a decoration's tree is
//! (m2-plan 5, stage 1; m6-plan U6: the parts as the tree's roles).

use koke_ui::{Action, Edges, Hit, NodeId, Role};

use super::{DecorationButton, Edge, Insets, Mode, Part, Preference, negotiate};

#[test]
fn the_clients_wish_wins_then_the_policys_choice_then_the_preference() {
    use Mode::{Client, Server};
    let preferred = |mode| Preference {
        mode,
        forced: false,
    };
    // (supported, wish, chosen, preferred, mode)
    let table = [
        (true, None, None, Client, Client),
        (true, None, None, Server, Server),
        (true, None, Some(Server), Client, Server),
        (true, None, Some(Client), Server, Client),
        (true, Some(Server), Some(Client), Client, Server),
        (true, Some(Client), Some(Server), Server, Client),
        (false, Some(Server), Some(Server), Server, Client),
        (false, None, None, Server, Client),
    ];
    for (supported, wish, chosen, mode_preferred, mode) in table {
        assert_eq!(
            negotiate(supported, wish, chosen, preferred(mode_preferred)),
            mode,
            "supported {supported}, wish {wish:?}, chosen {chosen:?}, preferred {mode_preferred:?}"
        );
    }
}

/// `[decoration] force`: the preference wins over the client's wish and the policy's
/// choice, for a client that speaks a decoration protocol; one that speaks none still
/// decorates itself.
#[test]
fn a_forced_preference_wins_over_the_wish_and_the_choice() {
    use Mode::{Client, Server};
    let forced = |mode| Preference { mode, forced: true };
    // (supported, wish, chosen, forced, mode)
    let table = [
        (true, Some(Client), Some(Client), Server, Server),
        (true, None, Some(Client), Server, Server),
        (true, Some(Server), Some(Server), Client, Client),
        (true, None, None, Server, Server),
        (false, Some(Server), Some(Server), Server, Client),
        (false, None, None, Server, Client),
    ];
    for (supported, wish, chosen, mode_forced, mode) in table {
        assert_eq!(
            negotiate(supported, wish, chosen, forced(mode_forced)),
            mode,
            "supported {supported}, wish {wish:?}, chosen {chosen:?}, forced {mode_forced:?}"
        );
    }
}

/// The frame grows by the insets: 3 a side and 28 on top for the emergency frame's.
#[test]
fn the_insets_grow_the_frame() {
    let insets = Insets::from(koke_ui::Insets {
        top: 28,
        right: 3,
        bottom: 3,
        left: 3,
    });
    assert_eq!(
        insets,
        Insets {
            left: 3.0,
            top: 28.0,
            right: 3.0,
            bottom: 3.0
        }
    );
    assert_eq!(insets.extent(), (6.0, 31.0));
    assert_eq!(Insets::NONE.extent(), (0.0, 0.0));
}

/// What a hit of the tree is as kokeWM acts on it: a resize band's edges are its edge or
/// corner, the three button roles the buttons, any other role or none the title bar, and
/// the client area no part.
#[test]
fn each_role_hit_is_its_part() {
    let node = NodeId(7);
    let on = |action| Hit::Decoration { node, action };
    let role = |role| on(Action::Role { role, node });
    let band = |top, bottom, left, right| {
        on(Action::Resize {
            edges: Edges {
                top,
                bottom,
                left,
                right,
            },
            node,
        })
    };
    let table = [
        (Hit::ClientArea, None),
        (
            role(Role::Close),
            Some(Part::Button(DecorationButton::Close)),
        ),
        (
            role(Role::Maximize),
            Some(Part::Button(DecorationButton::Maximize)),
        ),
        (
            role(Role::Minimize),
            Some(Part::Button(DecorationButton::Minimize)),
        ),
        (role(Role::Title), Some(Part::TitleBar)),
        (role(Role::Move), Some(Part::TitleBar)),
        (role(Role::Custom), Some(Part::TitleBar)),
        (on(Action::None), Some(Part::TitleBar)),
        (band(true, false, false, false), Some(Part::Edge(Edge::Top))),
        (
            band(false, true, false, false),
            Some(Part::Edge(Edge::Bottom)),
        ),
        (
            band(false, false, true, false),
            Some(Part::Edge(Edge::Left)),
        ),
        (
            band(false, false, false, true),
            Some(Part::Edge(Edge::Right)),
        ),
        (
            band(true, false, true, false),
            Some(Part::Edge(Edge::TopLeft)),
        ),
        (
            band(true, false, false, true),
            Some(Part::Edge(Edge::TopRight)),
        ),
        (
            band(false, true, true, false),
            Some(Part::Edge(Edge::BottomLeft)),
        ),
        (
            band(false, true, false, true),
            Some(Part::Edge(Edge::BottomRight)),
        ),
    ];
    for (hit, part) in table {
        assert_eq!(Part::of(hit), part, "{hit:?}");
    }
}
