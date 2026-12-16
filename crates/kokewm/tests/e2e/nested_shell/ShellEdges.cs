// SPDX-License-Identifier: GPL-3.0-or-later
// The policy of e2e's nested_shell (crates/kokewm/tests/e2e/nested_shell.rs; m6-plan F1's edges
// and glass combinations): the launcher builds it as a user's `[policy] source`. Every window
// opens at one place, the last one on top. A window of app id `kokewm-ui-sample` gets a title
// bar whose badge the policy rebuilds from the title (the UI sample's Flagged: kokeWM asks the
// host for each new title); every other window a frame of glass whose insets follow its state
// (the glass sample's: 32 above and 6 around, 30 above alone when maximized). The default
// package's decoration comes last, so that kokeWM keeps it for when no policy runs.
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

namespace Koke.E2e.ShellEdges;

public static class Policy
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder(context)
        .Place(Placement.At(300, 200))
        .Decorate(new Rebuilt(), new Glass(), new DefaultDecoration())
        .Build();
}

/// <summary>The UI sample's Flagged decoration: a badge while the title starts with <c>[!]</c>.</summary>
public sealed class Rebuilt() : DecorationComponent(new WindowMatch { AppId = "kokewm-ui-sample" })
{
    static readonly UiColor Base = Colour.FromHex("#1E1E2EEE"), Badge = Colour.FromHex("#F38BA8FF");

    protected override Insets Insets(DecorationState s) => s.Maximized ? new(top: 24) : new(top: 24, right: 2, bottom: 2, left: 2);

    protected override Node Build(DecorationState s) => new ResizeFrame(band: 6)
    {
        Direction = UiDirection.Column,
        Background = Base,
        CornerRadius = s.Maximized ? 0 : 8,
        Opacity = s.Focused ? 1 : 0.85f,
        Animation = Spring.Snappy,
        Children =
        [
            new Row
            {
                Role = UiRole.Move,
                Height = 24,
                Padding = new(0, 6, 0, 6),
                Gap = 6,
                AlignItems = UiAlign.Center,
                Children =
                [
                    new WindowTitle { Grow = 1, Colour = Colour.White, Overflow = UiOverflow.Ellipsis },
                    .. s.Title.StartsWith("[!]") ? [new Text("!") { Key = "badge", Colour = Badge }] : Array.Empty<Node>(),
                ],
            },
            new ClientArea { Grow = 1 },
        ],
    };
}

/// <summary>The glass sample's frame of glass, without its buttons.</summary>
public sealed class Glass : DecorationComponent
{
    static readonly UiColor Tint = Colour.FromHex("#3A6EA555"), TintInactive = Colour.FromHex("#8A98A840");
    static readonly UiColor Edge = Colour.FromHex("#FFFFFF66"), EdgeInactive = Colour.FromHex("#FFFFFF33");
    static readonly UiColor Gloss = Colour.FromHex("#FFFFFF40"), Clear = Colour.FromHex("#FFFFFF00");

    static uint Bar(DecorationState s) => s.Maximized ? 30u : 32u;

    protected override Insets Insets(DecorationState s) => s.Maximized
        ? new(top: Bar(s))
        : new(top: Bar(s), right: s.SnappedRight ? 0u : 6, bottom: 6, left: s.SnappedLeft ? 0u : 6);

    protected override Node Build(DecorationState s) => new ResizeFrame(band: 6)
    {
        Direction = UiDirection.Column,
        CornerRadius = s.Maximized ? 0 : 8,
        Backdrop = new UiBackdrop { BlurRadius = 20, Saturation = 1.3f, Tint = s.Focused ? Tint : TintInactive },
        BorderWidth = s.Maximized ? 0 : 1,
        BorderColour = s.Focused ? Edge : EdgeInactive,
        Animation = Spring.Smooth,
        Children =
        [
            new Row
            {
                Role = UiRole.Title,
                Height = Bar(s),
                Padding = new(0, 6, 0, 10),
                AlignItems = UiAlign.Center,
                Fill = Gradient.Linear(180, (0f, Gloss), (0.6f, Clear)),
                Children =
                [
                    new WindowTitle { Grow = 1, FontSize = 14, Colour = Colour.White, Overflow = UiOverflow.Ellipsis },
                ],
            },
            new ClientArea { Grow = 1 },
        ],
    };
}
