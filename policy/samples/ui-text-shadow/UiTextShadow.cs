// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// The text shadow sample of kokeWM's decorations (m8-plan 3.1, the contract's stage 5): a policy
// source the launcher builds (put it in the configuration's `policy/` and set
// `[policy] source = "policy"`). Every window gets a dark title bar whose title glows blue,
// brighter while the window has the focus, and goes toward gold while the pointer is on it (a
// mix kokeWM drives, springing back as the pointer leaves); the app id beside it is a small
// label with a dark outline. Text shadows are drawn under text only: the buttons' glyphs get
// none. A kokeWM of stage 4 (M7) draws the same bar without them. The default package's
// decoration comes last, for every window this one does not take (none here), and so that
// kokeWM keeps it for when no policy runs.
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Samples.UiTextShadow;

public static class Sample
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder(context)
        .Place(Placement.OverParent().Or(Placement.Cascade()))
        .CycleWindows("Alt+Tab", "Alt+Shift+Tab", includeHidden: false)
        .Bind("Mod+Q", FocusedWindow.Close())
        .Decorate(new Glowing(), new DefaultDecoration())
        .Build();
}

/// <summary>A dark title bar whose title glows.</summary>
public sealed class Glowing : DecorationComponent
{
    static readonly UiColor Bar = Colour.FromHex("#202428F0"), BarInactive = Colour.FromHex("#34383CE0");
    static readonly UiColor Title = Colour.White, TitleInactive = Colour.FromHex("#FFFFFFAA");
    static readonly UiColor Glow = Colour.FromHex("#40A0FFCC"), GlowInactive = Colour.FromHex("#40A0FF55");
    static readonly UiColor Gold = Colour.FromHex("#FFC040FF"), Shade = Colour.FromHex("#000000C0");
    static readonly UiColor Lit = Colour.FromHex("#FFFFFF30"), Clear = Colour.FromHex("#FFFFFF00");

    // The title bar's height, logical px.
    const uint BarHeight = 30;

    protected override Insets Insets(DecorationState s) => s.Maximized ? new(top: BarHeight) : new(BarHeight, 3, 3, 3);

    protected override Node Build(DecorationState s) => new ResizeFrame(band: 4)
    {
        Direction = UiDirection.Column,
        Background = s.Focused ? Bar : BarInactive,
        Children =
        [
            new Row
            {
                Role = UiRole.Title,
                Height = BarHeight,
                Padding = new(0, 4, 0, 10),
                Gap = 8,
                AlignItems = UiAlign.Center,
                Children =
                [
                    new WindowTitle
                    {
                        Grow = 1,
                        FontSize = 14,
                        Colour = s.Focused ? Title : TitleInactive,
                        Overflow = UiOverflow.Ellipsis,
                        // Added light around the glyphs, reaching 8 px (a box shadow's radius).
                        TextShadows = TextShadow.Of(TextShadow.Glow(s.Focused ? Glow : GlowInactive, 8)),
                        // Toward gold while the pointer is on the title: most of the way at its
                        // left, all the way at its right.
                        MixTextShadows = Interaction.Pointer.X.Map(-1, 1, 0.8, 1).Mix(Gold),
                        // The glow's color springs when the focus changes it.
                        Animations = { [Prop.TextShadows] = Spring.Smooth },
                    },
                    new WindowAppId
                    {
                        FontSize = 11,
                        Colour = Title,
                        // An outline 1 px wide: radius 0, the glyphs grown by 1.
                        TextShadows = TextShadow.Of(TextShadow.Outline(Shade, 1)),
                    },
                    Caption(UiRole.Minimize, UiIcon.Minimize),
                    Caption(UiRole.Maximize, s.Maximized ? UiIcon.Restore : UiIcon.Maximize),
                    Caption(UiRole.Close, UiIcon.Close),
                ],
            },
            new ClientArea { Grow = 1 },
        ],
    };

    // A caption button, lit while hovered. Its glyph has no text shadow: they are drawn under
    // text alone.
    static IconButton Caption(UiRole role, UiIcon icon) => new(role, icon)
    {
        Width = 24,
        Height = 20,
        CornerRadius = 4,
        AlignItems = UiAlign.Center,
        JustifyContent = UiJustify.Center,
        Background = Look(n => n.Hovered ? Lit : Clear),
        Colour = Colour.White,
        Animations = { [Prop.Background] = Spring.Snappy },
    };
}
