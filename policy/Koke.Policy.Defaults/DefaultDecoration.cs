// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Policy.Defaults;

/// <summary>
/// kokeWM's default decoration (m6-plan 4.5, U6; ADR-031 decision 41): Wayfire's look, a frame of 3
/// logical pixels and a title bar of 25 with the window's app icon (stage 5), title, and the minimize,
/// maximize (restore on a maximized window) and close buttons (each a grey disc in a faint black ring with its glyph),
/// lighter while hovered and darker while pressed, the frame darker on an unfocused window, square
/// corners, and Wayfire's window shadow while the window floats (not maximized), each change over
/// 100 ms. No glass, glow or motion.
/// </summary>
/// <remarks>
/// It is the default package's (<see cref="DecorationComponent.DefaultPackage"/>): kokeWM keeps
/// its last declaration for when no policy runs (after a Reset or a GiveUp, before a policy's
/// first). It matches every window, so a policy gives it last, after its own:
/// <c>Decorate(new Mine(), new DefaultDecoration())</c>. kokeWM's emergency frame, for when it has
/// kept no declaration yet, has the same shape and insets.
/// </remarks>
public sealed class DefaultDecoration : DecorationComponent
{
    static readonly UiColor Active = Colour.FromHex("#222222AA"), Inactive = Colour.FromHex("#333333DD");
    static readonly UiColor Disc = Colour.FromHex("#9999A15C"), Lit = Colour.FromHex("#BBBBC27A"), Held = Colour.FromHex("#66666C7A");
    static readonly UiColor Ring = Colour.FromHex("#00000045"), Glyph = Colour.FromHex("#00000022");

    // Wayfire's winshadows in the user's configuration: #00000070, radius 60, 5 down.
    static readonly UiShadow WindowShadow = Shadow.Drop(Colour.FromHex("#00000070"), 60, offsetY: 5);

    // The title bar's height; the title's font is 0.8 of it and the buttons' glyphs 0.7.
    const float Bar = 25;

    // How much more than a button the title shrinks, by its width (the contract's most): a
    // title longer than its room is cut, the buttons keep their size while the bar has room.
    const float TitleShrink = 64;

    /// <summary>The default decoration, for every window.</summary>
    public DefaultDecoration()
    {
        DefaultPackage = true;
    }

    /// <inheritdoc/>
    protected override Insets Insets(DecorationState state) => new(top: 28, right: 3, bottom: 3, left: 3);

    /// <inheritdoc/>
    protected override Node Build(DecorationState state) => new ResizeFrame
    {
        Direction = UiDirection.Column,
        Background = state.Focused ? Active : Inactive,
        Shadows = state.Maximized ? Shadow.Of() : Shadow.Of(WindowShadow),
        Animation = Animation.Timed(100),
        Children =
        [
            new Row
            {
                Role = UiRole.Title,
                Height = Bar,
                Margin = new(3, 3, 0, 3),
                Padding = new(0, 4, 0, 4),
                AlignItems = UiAlign.Center,
                Children =
                [
                    new WindowIcon { Width = 16, Height = 16, Margin = new(0, 5, 0, 0), Present = state.HasIcon },
                    new WindowTitle
                    {
                        Grow = 1,
                        // A long title gives its room up before the buttons do.
                        Shrink = TitleShrink,
                        Font = new UiFontFamily.Generic(UiGenericFamily.SansSerif),
                        FontSize = Bar * 0.8f,
                        Colour = Colour.White,
                        Overflow = UiOverflow.Ellipsis,
                    },
                    Button(UiRole.Minimize, UiIcon.Minimize),
                    Button(UiRole.Maximize, state.Maximized ? UiIcon.Restore : UiIcon.Maximize),
                    Button(UiRole.Close, UiIcon.Close),
                ],
            },
            new ClientArea(),
        ],
    };

    static Icon Button(UiRole role, UiIcon glyph) => new(glyph)
    {
        Role = role,
        Width = Bar * 0.7f,
        Height = Bar * 0.7f,
        Margin = new(4, 4, 4, 4),
        CornerRadius = Bar * 0.7f / 2,
        BorderWidth = 1,
        BorderColour = Ring,
        Colour = Glyph,
        Background = Look(n => n.Pressed ? Held : n.Hovered ? Lit : Disc),
    };
}
