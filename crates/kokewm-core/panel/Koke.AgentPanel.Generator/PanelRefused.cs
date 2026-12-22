// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.AgentPanel.Generator;

/// <summary>The panel declares what kokeWM cannot show, or what it must not.</summary>
internal sealed class PanelRefused(string message) : Exception(message);
