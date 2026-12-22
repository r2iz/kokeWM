// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel.Consent;

/// <summary>
/// The pointers. An agent's is a notched arrowhead with no tail, so that its form alone tells
/// it from the user's.
/// </summary>
internal static class Cursor
{
    /// <summary>Of the frame around what an agent controls.</summary>
    public const double FrameWidth = 4;

    private static readonly FineColor Dark = new(0.009f, 0.018f, 0.034f);
    private static readonly FineColor White = new(1, 1, 1);
    private static readonly CursorInk Edge = new CursorInk.Fixed(Dark);
    private static readonly CursorInk Light = new CursorInk.Fixed(White);
    private static readonly CursorInk Accent = new CursorInk.Accent();

    // The middle of the strokes: the widest one's round end touches the hotspot.
    private static readonly CursorPoint Tip = new(3.71, 3.71), Wing = new(7.21, 19.71), Notch = new(10.01, 10.01), OtherWing = new(19.71, 7.21);

    public static CursorDefinition Agent => new()
    {
        Strokes = [.. Arrowhead(10.5, Edge), .. Arrowhead(8.5, Light), .. Arrowhead(5.5, Accent)],
        Badge = new()
        {
            At = new(13.5, 13.5),
            Padding = new(5, 4),
            CornerRadius = 7.5,
            Border = 1.5,
            Dot = 1,
            Fill = Edge,
            Edge = Accent,
            Ink = Light,
        },
        Name = new()
        {
            Type = Type.Caption,
            Margin = 2,
            Gap = 5,
            End = 8,
            CornerRadius = 9.5,
            Most = 160,
            Fill = Edge,
            Ink = Light,
        },
        Ring = new([new(11, 4, Edge), new(10, 2, Accent)], Theme.Fade),
    };

    /// <summary>The user's, over the controls.</summary>
    public static UiList<PointerDisc> User => [new(5, Dark), new(3, White)];

    /// <summary>The outline, and the line from the tip to the notch, which closes the hole in the thinnest one.</summary>
    private static CursorStroke[] Arrowhead(double width, CursorInk ink) =>
    [
        new(Tip, Wing, width, ink),
        new(Wing, Notch, width, ink),
        new(Notch, OtherWing, width, ink),
        new(OtherWing, Tip, width, ink),
        new(Tip, Notch, width, ink),
    ];
}
