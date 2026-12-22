// SPDX-License-Identifier: GPL-3.0-or-later
// The child of StdioTests: an agent whose standard streams are its connection.
using Koke.Agent;

if (args is not ["stdio"])
{
    return 2;
}

await using (await KokeAgent.ConnectAsync(AgentEndpoint.Stdio()))
{
    Console.WriteLine("noise");
}

await Task.Delay(TimeSpan.FromMinutes(1));
return 0;
