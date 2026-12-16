// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: 2026 sim1222
// The sample of kokeWM's decoration cursors in C# (m6-plan C5, 4.8): a policy source the launcher
// builds (put it in the configuration's `policy/` and set `[policy] source = "policy"`). It
// declares two cursors, which kokeWM draws on the cursor's tile: over foot's windows a cross-hair
// of its own instead of the plain cursor, and everywhere else a ring behind the plain cursor,
// twice as bright on an HDR output. The ring is live (stage 5; m8-plan 3.2): while the left or
// the right button is held anywhere it squashes, it dims for a moment on the press, and it turns
// with the pointer's heading (which shows on the squashed ring); kokeWM of an earlier stage draws
// it at rest. A save declares them again (a hot reload) without sending the cross-hair's image
// again.
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Samples.UiCursor;

public static class Sample
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder(context)
        .Place(Placement.OverParent().Or(Placement.Cascade()))
        .Cursors(
            new Cursor(Crosshair(), new Point(8, 8)) { Scope = new CursorScope.Windows(new WindowMatch { AppId = "foot" }) },
            new Cursor(
                new Box
                {
                    Width = 28,
                    Height = 28,
                    CornerRadius = 14,
                    BorderWidth = 2,
                    BorderColour = Colour.FromHex("#3D8BFFCC"),
                    Background = Colour.FromHex("#3D8BFF22"),
                    // Pressed: shorter along its heading, shorter still across it.
                    ScaleX = Prop.Look(n => n.Pressed ? 0.85f : 1f),
                    ScaleY = Prop.Look(n => n.Pressed ? 0.7f : 1f),
                    Animation = Spring.With(0.2, 1),
                    OnPress = t => t.FadeTo(0.6, 120).Then().FadeTo(1, 200),
                    Rotation = Interaction.Pointer.Angle,
                },
                new Point(14, 14))
            {
                Form = CursorForm.Decorate,
                Brightness = 2,
                Live = new CursorLive { Buttons = CursorButtons.Left | CursorButtons.Right },
            })
        .Build();

    /// <summary>A white cross-hair with a dark outline, 17 × 17 pixels for a scale of 1 (premultiplied RGBA).</summary>
    static UiImage Crosshair()
    {
        const int Size = 17, Mid = Size / 2;
        var rgba = new byte[Size * Size * 4];
        for (int y = 0; y < Size; y++)
        {
            for (int x = 0; x < Size; x++)
            {
                // The lines through the middle, their outline beside them, and a gap at the hotspot.
                int across = Math.Min(Math.Abs(x - Mid), Math.Abs(y - Mid));
                bool gap = Math.Abs(x - Mid) + Math.Abs(y - Mid) <= 1;
                bool drawn = across <= 1 && !gap;
                int at = (y * Size + x) * 4;
                rgba[at] = rgba[at + 1] = rgba[at + 2] = drawn && across == 0 ? (byte)255 : (byte)0;
                rgba[at + 3] = drawn ? (byte)255 : (byte)0;
            }
        }
        return new UiImage(Size, Size, 120, rgba);
    }
}
