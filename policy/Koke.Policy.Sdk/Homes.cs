// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// The windows kokeWM moved off a monitor that went away (each keeps its <see cref="WindowInfo.Home"/>
/// until it is placed onto its monitor, or moved onto another output: see
/// <see cref="Changes.Place(WindowId, Rect)"/>), and their way back (FloatingPolicy's).
/// </summary>
static class Homes
{
    /// <summary>
    /// Places the windows whose home monitor is among <paramref name="outputs"/> back where they
    /// were (onto that monitor, so that their homes go).
    /// </summary>
    public static void Return(Changes changes, IEnumerable<OutputInfo> outputs)
    {
        var back = changes.World.Windows
            .Where(w => w.Home is { } home && outputs.Any(o => Monitor.Of(o.Identity) == Monitor.Of(home.Head)))
            .Select(w => (w.Id, w.Home!.Rect))
            .ToList();
        foreach (var (id, rect) in back) changes.Place(id, rect);
    }
}
