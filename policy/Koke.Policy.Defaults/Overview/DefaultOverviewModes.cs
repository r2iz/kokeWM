// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk.Overview;

namespace Koke.Policy.Defaults;

/// <summary>
/// kokeWM's four overview modes as the default package has them (O4; m7-plan 4.2, 4.6): today's
/// Rust expo, cube, switcher and fast switcher written as declarations (<see cref="Expo"/>,
/// <see cref="Cube"/>, <see cref="Switcher"/>, <see cref="FastSwitcher"/>), each of the default
/// package's mark. A policy may declare them itself (<see cref="Sdk.PolicyBuilder.OverviewModes"/>).
/// The package kokeWM's hosts ship (<see cref="DefaultEffects.Package"/>) gives them (O4's stage
/// 3): they are what Mod+E, Alt+Tab, Alt+Escape and Alt+Ctrl with the left button open.
/// </summary>
public static class DefaultOverviewModes
{
    /// <summary>The four modes, new ones, in the order of today's: expo, cube, switcher, fast switcher.</summary>
    public static OverviewMode[] All() => [Expo.Mode(), Cube.Mode(), Switcher.Mode(), FastSwitcher.Mode()];
}
