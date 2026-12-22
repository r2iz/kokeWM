// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel.Consent;

/// <summary>The way back on the controlled window itself.</summary>
internal static class Badge
{
    public const float Width = 300, Height = 40;

    private const float Start = 14, End = 6, Gap = 10, Dot = 8, Button = 104;

    public static Part Card => Controls.Card(Extent.Whole, new UiEdges(0, End, 0, Start), 14, Theme.Mix(Theme.Hairline, Theme.Accent, 0.6f),
        Controls.Row(Gap,
            Controls.Dot(Theme.Accent),
            new Label(Words.InControl, Type.Caption, Extent.FullLess(Start + Dot + (2 * Gap) + Button + End)) { Ink = Theme.Text, Fit = Fit.Ellipsis },
            Controls.Main(Act.Take, Words.TakeBack, Extent.Of(Button), 28)),
        Height);
}
