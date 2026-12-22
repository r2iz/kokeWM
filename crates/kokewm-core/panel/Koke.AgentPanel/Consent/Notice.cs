// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.AgentPanel.Consent;

/// <summary>What just happened to a grant.</summary>
internal static class Notice
{
    public static Part Card => Controls.Card(Extent.Of(356), Controls.Sides(12, 18), 19, Theme.Hairline,
        Controls.Row(12,
            Controls.Dot(Theme.Quiet),
            new Label(Words.Notice, Type.Body, Extent.Of(300)) { Ink = Theme.Text, Fit = Fit.Ellipsis }));
}
