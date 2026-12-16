// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// The glass sample of kokeWM's decorations (m6-plan K6, the S11 row s11-glass): a policy source the
// launcher builds (put it in the configuration's `policy/` and set `[policy] source = "policy"`).
// Every window gets a frame of glass: what is behind the frame and a translucent window is blurred
// and tinted (kokeWM skips the part under an opaque window), the title bar has a gloss, the
// buttons light up, glow and follow a held pointer, and every change springs. kokeWM switches
// between the window's states on its own: focus, maximize and the snapped edges, which also set
// the insets. The default package's decoration comes last, for every window the glass does not
// take (none here), and so that kokeWM keeps it for when no policy runs.
using Koke.Policy.Defaults;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Samples.UiDecorationGlass;

public static class Sample
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder(context)
        .Place(Placement.OverParent().Or(Placement.Cascade()))
        .CycleWindows("Alt+Tab", "Alt+Shift+Tab", includeHidden: false)
        .Bind("Mod+Q", FocusedWindow.Close())
        .SnapZones(SnapZone.Wayfire())
        .Grid("Mod", Transition.Crossfade(TimeSpan.FromMilliseconds(300), Curve.WayfireCircle))
        .Decorate(new Glass(), new DefaultDecoration())
        .Build();
}

/// <summary>A frame of glass for every window.</summary>
public sealed class Glass : DecorationComponent
{
    static readonly UiColor Tint = Colour.FromHex("#3A6EA555"), TintInactive = Colour.FromHex("#8A98A840");
    static readonly UiColor Edge = Colour.FromHex("#FFFFFF66"), EdgeInactive = Colour.FromHex("#FFFFFF33");
    static readonly UiColor Gloss = Colour.FromHex("#FFFFFF40"), Clear = Colour.FromHex("#FFFFFF00");
    static readonly UiColor Shade = Colour.FromHex("#00000070"), ShadeInactive = Colour.FromHex("#00000040");
    static readonly UiColor Text = Colour.White, TextInactive = Colour.FromHex("#FFFFFFAA");
    static readonly UiColor Button = Colour.FromHex("#FFFFFF1A"), ButtonLit = Colour.FromHex("#FFFFFF40"), ButtonHeld = Colour.FromHex("#FFFFFF10");
    static readonly UiColor Close = Colour.FromHex("#C4423080"), CloseLit = Colour.FromHex("#E81123E6"), CloseHeld = Colour.FromHex("#A0101CFF");
    static readonly UiColor Ember = Colour.FromHex("#FF4020CC");

    // The title bar's height: a maximized window's is lower.
    static uint Bar(DecorationState s) => s.Maximized ? 30u : 32u;

    // The frame around the window: none on a maximized window's sides, nor on the side of an
    // edge it is snapped to (kokeWM puts the window inside the insets).
    protected override Insets Insets(DecorationState s) => s.Maximized
        ? new(top: Bar(s))
        : new(top: Bar(s), right: s.SnappedRight ? 0u : 6, bottom: 6, left: s.SnappedLeft ? 0u : 6);

    protected override Node Build(DecorationState s)
    {
        return new ResizeFrame(band: 6)
        {
            Direction = UiDirection.Column,
            CornerRadius = s.Maximized ? 0 : 8,
            Backdrop = new UiBackdrop { BlurRadius = 20, Saturation = 1.3f, Tint = s.Focused ? Tint : TintInactive },
            BorderWidth = s.Maximized ? 0 : 1,
            BorderColour = s.Focused ? Edge : EdgeInactive,
            Shadows = Shadow.Of(s.Focused ? Shadow.Drop(Shade, 24, 0, 8) : Shadow.Drop(ShadeInactive, 12, 0, 4)),
            Animation = Spring.Smooth,
            Children =
            [
                new Row
                {
                    Role = UiRole.Title,
                    Height = Bar(s),
                    Padding = new(0, 6, 0, 10),
                    Gap = 2,
                    AlignItems = UiAlign.Center,
                    Fill = Gradient.Linear(180, (0f, Gloss), (0.6f, Clear)),
                    Children =
                    [
                        new WindowIcon { Width = 18, Height = 18, Margin = new(0, 4, 0, 0), Present = s.HasIcon },
                        new WindowTitle
                        {
                            Grow = 1,
                            FontSize = 14,
                            Colour = s.Focused ? Text : TextInactive,
                            Overflow = UiOverflow.Ellipsis,
                        },
                        Caption(UiRole.Minimize, UiIcon.Minimize, Button, ButtonLit, ButtonHeld),
                        Caption(UiRole.Maximize, s.Maximized ? UiIcon.Restore : UiIcon.Maximize, Button, ButtonLit, ButtonHeld),
                        Caption(UiRole.Close, UiIcon.Close, Close, CloseLit, CloseHeld, glow: true),
                    ],
                },
                new ClientArea { Grow = 1 },
            ],
        };
    }

    // A caption button: it lights up while hovered (the close button glows), sinks while pressed,
    // and follows a held pointer a little, springing back with the pointer's speed when let go.
    static IconButton Caption(UiRole role, UiIcon icon, UiColor rest, UiColor lit, UiColor held, bool glow = false) => new(role, icon)
    {
        Width = 30,
        Height = 20,
        CornerRadius = 4,
        AlignItems = UiAlign.Center,
        JustifyContent = UiJustify.Center,
        Background = Look(n => n.Pressed ? held : n.Hovered ? lit : rest),
        Colour = Colour.White,
        Shadows = Look(n => glow && n.Hovered ? Shadow.Of(Shadow.Glow(Ember, 10, 2)) : Shadow.Of()),
        Scale = Look(n => n.Pressed ? 0.94f : 1f),
        OffsetX = Interaction.Press.X.Rubber(-3, 3, 8),
        OffsetY = Interaction.Press.Y.Rubber(-2, 2, 6),
        Animations = { [Prop.Background] = Spring.Snappy, [Prop.Shadows] = Spring.Smooth },
    };
}
