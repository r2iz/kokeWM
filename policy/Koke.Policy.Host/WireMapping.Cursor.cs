// SPDX-License-Identifier: GPL-3.0-or-later
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

// The decoration cursor (stage 3; m6-plan C5) as the contract's DeclareCursor: a forgotten cursor
// is its id alone; a live one's buttons (stage 5) are their bits, every one the contract's 0.
static partial class WireMapping
{
    static W.DeclareCursor ToWire(Sdk.Command.DeclareCursor declare)
    {
        var wire = new W.DeclareCursor { Id = new W.CursorId { Value = declare.Id.Value } };
        if (declare.Cursor is not { } cursor) return wire;
        wire.Look = cursor.Look switch
        {
            Sdk.CursorLook.Image image => new W.CursorLook { Image = ToWire(image.Key) },
            Sdk.CursorLook.Tree tree => new W.CursorLook { Tree = ToWire(tree.Root) },
            _ => throw new ArgumentOutOfRangeException(nameof(declare), cursor.Look, "no cursor look of the contract"),
        };
        wire.Hotspot = new W.Point { X = cursor.Hotspot.X, Y = cursor.Hotspot.Y };
        wire.Scope = cursor.Scope switch
        {
            Sdk.CursorScope.Everywhere => new W.CursorScope { Everywhere = new W.Empty() },
            Sdk.CursorScope.Windows windows => new W.CursorScope { Windows = ToWire(windows.Match) },
            Sdk.CursorScope.Hover hover => new W.CursorScope { Hover = new W.UiNodeRef { Slot = ToWire(hover.Slot), Node = ToWire(hover.Node) } },
            _ => throw new ArgumentOutOfRangeException(nameof(declare), cursor.Scope, "no cursor scope of the contract"),
        };
        wire.Form = (W.CursorForm)cursor.Form;
        wire.Brightness = cursor.Brightness;
        if (cursor.Live is { } live)
            wire.Live = new W.CursorLive { Buttons = live.Buttons == Sdk.CursorButtons.All ? 0 : (uint)live.Buttons };
        return wire;
    }
}
