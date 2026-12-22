// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel.Consent;

/// <summary>The colors, the fonts and the motion.</summary>
internal static class Theme
{
    public static readonly Tone Surface = Color(0x111924FF);
    public static readonly Tone Raised = Color(0x243041FF);
    public static readonly Tone Well = Color(0x1A2432FF);
    public static readonly Tone Hairline = Color(0x324053FF);
    public static readonly Tone Track = Color(0x2B384AFF);
    public static readonly Tone Text = Color(0xF3F6FBFF);
    public static readonly Tone Quiet = Color(0xACB8C9FF);
    /// <summary>On an accent.</summary>
    public static readonly Tone Ink = Color(0x07161CFF);
    public static readonly Tone White = Color(0xFFFFFFFF);
    public static readonly Tone Black = Color(0x000000FF);
    public static readonly Tone Accent = new Tone.Accent();
    /// <summary>What is about to end.</summary>
    public static readonly Tone Warning = new Tone.Fixed(Accents.Desktop);

    /// <summary>The last two are also the colors of the frames around what is controlled.</summary>
    public static Palette Accents => new(View: new(0x64AEFFFF), Control: new(0x08D4B3FF), Desktop: new(0xFFA317FF));

    public static TypeScale Types => new(
        Title: new(24, 700),
        Name: new(17, 700),
        Body: new(14, 400),
        Caption: new(12, 500),
        Button: new(14, 700));

    public static ButtonMotion Motion => new(Enter: Ease(100), Leave: Ease(140), Press: Ease(60), Release: Ease(120));

    /// <summary>Of a pointer's ring once the button is let go.</summary>
    public static UiAnimation.Timed Fade => new(TimeSpan.FromMilliseconds(120), new Curve.Bezier(0, 0, 1, 1));

    public static Tone Mix(Tone a, Tone b, float part) => new Tone.Mix(a, b, part);

    private static Tone Color(uint rgba) => new Tone.Fixed(new(rgba));

    private static UiAnimation.Timed Ease(int milliseconds) =>
        new(TimeSpan.FromMilliseconds(milliseconds), new Curve.Bezier(0.2, 0, 0, 1));
}
