// SPDX-License-Identifier: GPL-3.0-or-later
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

// The overlays (stage 8, ADR-047) as the contract's ShowOverlay: one let go is its id alone.
static partial class WireMapping
{
    static W.ShowOverlay ToWire(Sdk.Command.ShowOverlay show)
    {
        var wire = new W.ShowOverlay { Id = new W.OverlayId { Value = show.Id.Value } };
        if (show.Overlay is not { } overlay) return wire;
        wire.Tree = ToWire(overlay.Root);
        wire.Output = overlay.Output is { } output ? new W.PolicyOutputId { Value = output.Value } : null;
        wire.Anchor = (W.OverlayAnchor)overlay.Anchor;
        wire.Margin = new W.UiVec2 { X = (float)overlay.Margin.X, Y = (float)overlay.Margin.Y };
        wire.DurationMs = (uint)Math.Clamp(overlay.Duration.TotalMilliseconds, 0, uint.MaxValue);
        return wire;
    }
}
