// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel.Consent;

/// <summary>What agents may do now, each with its way back.</summary>
internal static class Active
{
    private const float Padding = 16;
    private const float Inner = 2 * Padding;
    private const float Gap = 12;

    // One grant's own button returns all there is.
    public static Part Card => new Choose(
        new Case(Given.Many, Around(Theme.Hairline, Controls.Column(10, Summary, new Each(Entry)))),
        new Case(When.Always, Around(Theme.Mix(Theme.Hairline, Theme.Accent, 0.45f), Controls.Column(10, new Each(Entry)))));

    private static Part Around(Tone edge, Part content) => Controls.Card(Extent.Whole, Controls.Sides(12, Padding), 20, edge, content);

    private static Part Summary
    {
        get
        {
            const float button = 120;
            return Controls.Spread(
                Controls.Row(Gap,
                    Controls.Dot(Theme.Accent),
                    new Choose(
                        new Case(Given.AnyControls & Given.AnyViews, Count(Words.SomeOfBoth)),
                        new Case(Given.AnyControls, Count(Words.SomeControlled)),
                        new Case(When.Always, Count(Words.SomeViewed)))),
                Controls.Plain(Act.TakeAll, Words.StopAll, Extent.Of(button), 32));

            static Part Count(Say text) => new Label(text, Type.Button, Extent.FullLess(Inner + 20 + button + Gap)) { Ink = Theme.Text };
        }
    }

    private static Part Entry
    {
        get
        {
            const float tile = 34, button = 116;
            const float less = Inner + tile + Controls.ClockWidth + button + (3 * Gap);
            var room = Extent.FullLess(less);
            return Controls.Row(Gap,
                Controls.AccessTile(tile),
                Controls.Column(1,
                    new Choose(
                        new Case(Given.Desktop, Name(Words.WholeDesktop)),
                        new Case(When.Always, Name(new Say.Of(Data.AppName)))),
                    new Choose(new Case(Given.Named, Controls.Agent(Type.Caption, less))),
                    new Choose(
                        new Case(Given.Ends, About(Words.Ends, Theme.Warning)),
                        new Case(Given.Controls, About(Words.Controlled, Theme.Accent)),
                        new Case(When.Always, About(Words.Viewed, Theme.Accent))),
                    // Without the room for all of it in a line, the number and the PID have their own.
                    new Choose(
                        new Case(Given.Narrow & Given.Named, Whole(Words.Pid)),
                        new Case(Given.Narrow, Whole(Words.NumberAndPid)))),
                Controls.Minutes(),
                new Choose(
                    new Case(Given.Controls, Take(Words.TakeBack)),
                    new Case(When.Always, Take(Words.StopViewing))));

            Part Name(Say name) => new Label(name, Type.Button, room) { Ink = Theme.Text, Fit = Fit.Ellipsis };

            // What may be cut comes last: the seat.
            Part About(Say doing, Tone ink)
            {
                Say window = new Say.Of(Data.WindowNumber), seat = new Say.Of(Data.Seat);
                return new Choose(
                    new Case(Given.Narrow, Line(doing, window, seat)),
                    new Case(Given.Named, Line(doing, window, Words.Pid, seat)),
                    new Case(When.Always, Line(doing, window, new Say.Of(Data.Requester))));

                Part Line(params UiList<Say> said) => new Label(new Say.Join(said), Type.Caption, room) { Ink = ink, Fit = Fit.Ellipsis };
            }

            Part Whole(Say identity) => new Label(identity, Type.Caption, room) { Ink = Theme.Quiet, Wrap = true };

            static Part Take(Say text) => Controls.Plain(Act.Take, text, Extent.Of(button), 32);
        }
    }
}
