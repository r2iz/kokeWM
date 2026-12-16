// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// The sample of kokeWM's decorations in C# (m6-plan K4; ADR-031 decision 46): a policy source the
// launcher builds (put it in the configuration's `policy/` and set `[policy] source = "policy"`).
// Each decoration is a component whose Build returns its tree for the window's state; the SDK
// declares every combination of what it reads, so that kokeWM switches between them on its own
// (focus, maximize, hover and press), and rebuilds what it cannot switch (the title's text).
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Samples.UiDecoration;

public static class Sample
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder(context)
        .Place(Placement.OverParent().Or(Placement.Cascade()))
        .Decorate(new Flagged(), new Wayfire())
        .Build();
}

/// <summary>
/// kokeWM's default decoration (m6-plan 4.5, Wayfire's look) in the component layer: the same
/// declaration as the built-in tree.
/// </summary>
public sealed class Wayfire : DecorationComponent
{
    static readonly UiColor Active = Colour.FromHex("#222222AA"), Inactive = Colour.FromHex("#333333DD");
    static readonly UiColor Disc = Colour.FromHex("#9999A15C"), Lit = Colour.FromHex("#BBBBC27A"), Held = Colour.FromHex("#66666C7A");
    static readonly UiColor Ring = Colour.FromHex("#00000045"), Glyph = Colour.FromHex("#00000022");
    static readonly UiShadow WindowShadow = Shadow.Drop(Colour.FromHex("#00000070"), 60, offsetY: 5);

    protected override Insets Insets(DecorationState s) => new(top: 28, right: 3, bottom: 3, left: 3);

    protected override Node Build(DecorationState s) => new ResizeFrame
    {
        Direction = UiDirection.Column,
        Background = s.Focused ? Active : Inactive,
        Shadows = s.Maximized ? Shadow.Of() : Shadow.Of(WindowShadow),
        Animation = Animation.Timed(100),
        Children =
        [
            new Row
            {
                Role = UiRole.Title,
                Height = 25,
                Margin = new(3, 3, 0, 3),
                Padding = new(0, 4, 0, 4),
                AlignItems = UiAlign.Center,
                Children =
                [
                    new WindowIcon { Width = 16, Height = 16, Margin = new(0, 5, 0, 0), Present = s.HasIcon },
                    new WindowTitle
                    {
                        Grow = 1,
                        Shrink = 64,
                        Font = new UiFontFamily.Generic(UiGenericFamily.SansSerif),
                        FontSize = 20,
                        Colour = Colour.White,
                        Overflow = UiOverflow.Ellipsis,
                    },
                    Button(UiRole.Minimize, UiIcon.Minimize),
                    Button(UiRole.Maximize, s.Maximized ? UiIcon.Restore : UiIcon.Maximize),
                    Button(UiRole.Close, UiIcon.Close),
                ],
            },
            new ClientArea(),
        ],
    };

    static Icon Button(UiRole role, UiIcon glyph) => new(glyph)
    {
        Role = role,
        Width = 17.5f,
        Height = 17.5f,
        Margin = new(4, 4, 4, 4),
        CornerRadius = 8.75f,
        BorderWidth = 1,
        BorderColour = Ring,
        Colour = Glyph,
        Background = Look(n => n.Pressed ? Held : n.Hovered ? Lit : Disc),
    };
}

/// <summary>
/// The decoration of the windows of app id <c>kokewm-ui-sample</c>: a title bar that shows a
/// badge while the title starts with <c>[!]</c> (the title's text is the policy's to rebuild),
/// a close button of its own (a click the policy hears), and a glass that follows the pointer.
/// </summary>
public sealed class Flagged() : DecorationComponent(new WindowMatch { AppId = "kokewm-ui-sample" })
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
                    new WindowIcon { Width = 16, Height = 16, Present = s.HasIcon },
                    new WindowTitle { Grow = 1, Colour = Colour.White, Overflow = UiOverflow.Ellipsis },
                    .. s.Title.StartsWith("[!]") ? [new Text("!") { Key = "badge", Colour = Badge, OnAppear = t => t.ScaleTo(1.4).Then().ScaleTo(1, 160, Easing.OutBack) }] : Array.Empty<Node>(),
                    new IconButton(UiRole.Custom, UiIcon.Close)
                    {
                        Key = "close",
                        Width = 16,
                        Height = 16,
                        Colour = Look(n => n.Hovered ? Badge : Colour.White),
                        Rotation = Interaction.Pointer.X.Map(-1, 1, -8, 8).Clamp(-8, 8),
                        Animations = { [Prop.Colour] = Spring.Smooth },
                        Clicked = (changes, click) => changes.Close(click.Window),
                    },
                ],
            },
            new ClientArea { Grow = 1 },
        ],
    };
}
