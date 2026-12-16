// SPDX-License-Identifier: GPL-3.0-or-later
// The shell soak's policy source (m6-plan F2, 付録 C の C-24): e2e's `headless_shell_soak` copies it
// into its configuration's `policy/`, and the launcher builds it as it builds a user's. Every
// window gets a frame of glass (a blurred, tinted backdrop) that springs between its states, which
// kokeWM switches on its own (focus, maximize), and its title bar shows a mark while the title ends
// with "two": the title's text is the policy's to rebuild. A run of windows that come, take the
// focus, maximize and are renamed so blurs, springs and rebuilds all along. Each output has the
// default policy's 4 x 3 workspaces (kokeWM's groups), which the soak switches through a bar, and
// the windows of the app "kokewm-soak-b" go on the second output (the headless one at scale 1.5,
// to the right of the first's 1920 px). The soak saves this source anew with the mark's colour
// changed (a hot reload).
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

namespace Koke.E2e.ShellSoak;

public static class Soak
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder(context)
        .Place(new Placement(w => w.AppId == "kokewm-soak-b" ? (1920 + 64, 64) : null)
            .Or(Placement.OverParent())
            .Or(Placement.Cascade()))
        .Workspaces(columns: 4, rows: 3, switchWith: "Ctrl+Mod", takeWith: "Ctrl+Shift+Mod")
        .Decorate(new SoakGlass(), new DefaultDecoration())
        .Build();
}

/// <summary>A frame of glass whose title bar marks the titles that end with "two".</summary>
public sealed class SoakGlass : DecorationComponent
{
    static readonly UiColor Tint = Colour.FromHex("#3A6EA555"), TintInactive = Colour.FromHex("#8A98A840");
    static readonly UiColor Mark = Colour.FromHex("#F38BA8FF");

    protected override Insets Insets(DecorationState s) => s.Maximized
        ? new(top: 30)
        : new(top: 30, right: 6, bottom: 6, left: 6);

    protected override Node Build(DecorationState s) => new ResizeFrame(band: 6)
    {
        Direction = UiDirection.Column,
        CornerRadius = s.Maximized ? 0 : 8,
        Backdrop = new UiBackdrop { BlurRadius = 20, Saturation = 1.3f, Tint = s.Focused ? Tint : TintInactive },
        Animation = Spring.Smooth,
        Children =
        [
            new Row
            {
                Role = UiRole.Title,
                Height = 30,
                Padding = new(0, 6, 0, 10),
                Gap = 4,
                AlignItems = UiAlign.Center,
                Children =
                [
                    new WindowTitle
                    {
                        Grow = 1,
                        FontSize = 14,
                        Colour = s.Focused ? Colour.White : Colour.FromHex("#FFFFFFAA"),
                        Overflow = UiOverflow.Ellipsis,
                    },
                    .. s.Title.EndsWith("two") ? [new Text("*") { Key = "mark", Colour = Mark }] : Array.Empty<Node>(),
                    new IconButton(UiRole.Close, UiIcon.Close) { Width = 20, Height = 20 },
                ],
            },
            new ClientArea { Grow = 1 },
        ],
    };
}
