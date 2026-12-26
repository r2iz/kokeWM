// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// The sample of an on-screen display in C# (ADR-047): the volume or the brightness as it changes,
// near the bottom of the output the pointer is on, for a moment. It is a policy source the launcher
// builds (put it in the configuration's `policy/`, or name it with `[policy] path`). Nothing shows
// until something says the new level:
//
//   kokectl policy message volume 42
//   kokectl policy message volume '42 muted'
//   kokectl policy message brightness 80%
//
// docs/daily-use.md has the commands that get the level from wpctl and brightnessctl.
using System;
using System.Globalization;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Samples.UiOsd;

public static class Sample
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder(context)
        .Place(Placement.OverParent().Or(Placement.Cascade()))
        // One place for both, so that the one replaces the other.
        .Overlay(out var osd)
        .OnMessage("volume", (changes, body) => Show(osd, changes, "音量", body))
        .OnMessage("brightness", (changes, body) => Show(osd, changes, "明るさ", body))
        .Build();

    // A body that is no level shows nothing: any program of the user's may send one.
    static void Show(OverlaySlot osd, Changes changes, string name, string body)
    {
        if (Level.Parse(body) is { } level) osd.Show(changes, new Overlay(new Meter(name, level)) { Margin = new Point(0, 96) });
    }
}

/// <summary>A level in percent (above 100: an amplified volume), and whether its sound is muted.</summary>
readonly record struct Level(float Percent, bool Muted)
{
    /// <summary>The level <paramref name="body"/> says: a number, <c>%</c> or not, then <c>muted</c> in any case and brackets or nothing.</summary>
    public static Level? Parse(string body)
    {
        var words = body.Split(' ', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
        if (words.Length is 0 or > 2) return null;
        if (!float.TryParse(words[0].TrimEnd('%'), NumberStyles.Float, CultureInfo.InvariantCulture, out float percent) || !float.IsFinite(percent)) return null;
        bool muted = words.Length == 2;
        if (muted && !words[1].Trim('[', ']').Equals("muted", StringComparison.OrdinalIgnoreCase)) return null;
        return new Level(Math.Clamp(percent, 0, 999), muted);
    }
}

/// <summary>A name, a bar as long as the level, and its number.</summary>
sealed class Meter(string name, Level level) : Component
{
    static readonly UiColor Plain = Colour.FromHex("#4ADE80FF"), Amplified = Colour.FromHex("#FBBF24FF"), Muted = Colour.FromHex("#FFFFFF66");

    protected override Node Build(DecorationState state) => new Row
    {
        Width = 320,
        Height = 56,
        Padding = new UiEdges { Left = 20, Right = 20 },
        Gap = 14,
        AlignItems = UiAlign.Center,
        CornerRadius = 16,
        Background = Colour.FromHex("#101014E6"),
        BorderWidth = 1,
        BorderColour = Colour.FromHex("#FFFFFF1F"),
        Colour = Colour.White,
        FontSize = 14,
        Children =
        [
            new Text(name) { Width = 48 },
            new Box
            {
                // Another name's bar is another node: it begins at its level instead of moving there.
                Key = name,
                Grow = 1,
                Height = 8,
                CornerRadius = 4,
                Background = Colour.FromHex("#FFFFFF33"),
                Children =
                [
                    new Box
                    {
                        RelativeWidth = Math.Min(level.Percent, 100) / 100,
                        RelativeHeight = 1,
                        CornerRadius = 4,
                        Background = level.Muted ? Muted : level.Percent > 100 ? Amplified : Plain,
                        Animation = Spring.With(0.25, 1),
                    },
                ],
            },
            new Text(level.Muted ? "消音" : string.Create(CultureInfo.InvariantCulture, $"{level.Percent:0}%")) { Width = 44, TextAlign = UiTextAlign.End },
        ],
    };
}
