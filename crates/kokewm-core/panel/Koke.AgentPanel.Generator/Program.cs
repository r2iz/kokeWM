// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.AgentPanel;
using Koke.AgentPanel.Generator;

if (args is not [var root, var output])
{
    Console.Error.WriteLine("usage: Koke.AgentPanel.Generator REPOSITORY OUTPUT");
    return 2;
}

try
{
    File.WriteAllText(output, Freshness.Stamp(root, PanelWriter.Write(Panel.Define())));
    return 0;
}
catch (PanelRefused refused)
{
    Console.Error.WriteLine($"agent-panel: refused: {refused.Message}");
    return 1;
}
