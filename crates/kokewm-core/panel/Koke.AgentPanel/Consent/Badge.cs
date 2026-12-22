// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel.Consent;

/// <summary>The way back on the controlled window itself.</summary>
internal static class Badge
{
    public const float Width = 300, NamedWidth = 400, Height = 40;

    private const float Start = 14, End = 6, Gap = 10, Dot = 8, Button = 104;

    /// <summary>Before a number, whose box is nearer to the edge than a dot.</summary>
    private const float NamedStart = 10;

    public static Part Card => new Choose(
        new Case(Given.Named & Given.Narrow, Named()),
        new Case(Given.Named & Given.Japanese, Named(doing: 38)),
        new Case(Given.Named, Named(doing: 62)),
        new Case(When.Always, Around(Start,
            Controls.Dot(Theme.Accent),
            new Label(Words.InControl, Type.Caption, Extent.FullLess(Start + Dot + (2 * Gap) + Button + End)) { Ink = Theme.Text, Fit = Fit.Ellipsis },
            TakeBack)));

    /// <summary>Whether it is in control takes <paramref name="doing"/>, or is not said: the button tells it too.</summary>
    private static Part Named(float? doing = null)
    {
        var rest = NamedStart + Controls.NumberWidth + (2 * Gap) + Button + End;
        return doing is { } width
            ? Around(NamedStart,
                Controls.Number,
                Controls.Name(Type.Caption, rest + width + Gap),
                new Label(Words.InControlNow, Type.Caption, Extent.Of(width)) { Ink = Theme.Quiet, Align = UiTextAlign.End, Fit = Fit.Ellipsis },
                TakeBack)
            : Around(NamedStart, Controls.Number, Controls.Name(Type.Caption, rest), TakeBack);
    }

    private static Part TakeBack => Controls.Main(Act.Take, Words.TakeBack, Extent.Of(Button), 28);

    private static Part Around(float start, params UiList<Part> row) =>
        Controls.Card(Extent.Whole, new UiEdges(0, End, 0, start), 14, Theme.Mix(Theme.Hairline, Theme.Accent, 0.6f), Controls.Row(Gap, row), Height);
}
