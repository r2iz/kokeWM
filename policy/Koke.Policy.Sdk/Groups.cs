// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>A workspace group the policy declares (stage 2 of the contract); the policy numbers them.</summary>
public readonly record struct GroupId(uint Value);

/// <summary>A place on the grid of groups (Wayfire's workspaces), (0, 0) at the top left.</summary>
public readonly record struct GridCell(uint Column, uint Row);

/// <summary>
/// A group the policy declares (<see cref="Command.DeclareGroups"/>): kokeWM shows on each output
/// the windows of the group that output shows (<see cref="OutputInfo.ActiveGroup"/>), and of no
/// group.
/// </summary>
public sealed record GroupDecl
{
    /// <summary>The group.</summary>
    public GroupId Id { get; init; }

    /// <summary>Its name, for the user; empty: none.</summary>
    public string Name { get; init; } = "";

    /// <summary>The monitor whose group it is (the fields given must be the monitor's); null: any output may show it.</summary>
    public HeadIdentity? Output { get; init; }

    /// <summary>Its place on the grid; null: on none.</summary>
    public GridCell? Cell { get; init; }
}

/// <summary>Why kokeWM asks whether an output may switch its group (<see cref="Request.ActivateGroup"/>).</summary>
public enum GroupSwitchCause
{
    /// <summary>Not told.</summary>
    Unspecified = 0,
    /// <summary>The user picked the group in the expo overview.</summary>
    Expo = 1,
    /// <summary>The user turned the cube to it.</summary>
    Cube = 2,
    /// <summary>A client of ext-workspace asked.</summary>
    ExtWorkspace = 3,
    /// <summary>A key binding of kokeWM's configuration.</summary>
    Builtin = 4,
}

/// <summary>Who asks for a window's activation (<see cref="Request.Activate"/>).</summary>
public enum ActivationSource
{
    /// <summary>Not told (stage 1: a client).</summary>
    Unspecified = 0,
    /// <summary>A client, with its token.</summary>
    Client = 1,
    /// <summary>The user picked the window in an overview (expo).</summary>
    Overview = 2,
    /// <summary>The user picked the window with a switcher (Alt+Tab).</summary>
    Switcher = 3,
}
