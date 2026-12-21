// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json.Nodes;

namespace Koke.Agent;

/// <summary>What a grant covers: one window with its popups, or the whole desktop.</summary>
public sealed record AgentTarget
{
    private AgentTarget(string? windowId) => WindowId = windowId;

    /// <summary>Every ordinary window, on every monitor.</summary>
    public static AgentTarget Desktop { get; } = new((string?)null);

    /// <summary>The window's identifier, or null for the desktop.</summary>
    public string? WindowId { get; }

    /// <summary>The window of this identifier (<see cref="WindowInfo.Id"/>, or
    /// <c>kokectl debug toplevels</c>).</summary>
    public static AgentTarget Window(string id)
    {
        ArgumentException.ThrowIfNullOrEmpty(id);
        return new(id);
    }

    /// <inheritdoc/>
    public override string ToString() => WindowId is null ? "desktop" : $"window {WindowId}";

    internal void WriteTo(JsonObject request)
    {
        if (WindowId is null)
        {
            request["desktop"] = true;
        }
        else
        {
            request["window"] = WindowId;
        }
    }
}
