// SPDX-License-Identifier: GPL-3.0-or-later
// アプリを画面に表示されない専用セッションで起動し、ウィンドウが開いたら画像を保存する。
using Koke.Agent;

if (args is not [var picture, var program, .. var arguments])
{
    Console.Error.WriteLine("usage: desktop-task PICTURE.png PROGRAM [ARG...]");
    return 2;
}

await using var session = await AgentSession.CreateAsync(new() { Backend = SessionBackend.Headless });
await using var agent = await session.ConnectAsync(name: "desktop-task");
await using var screen = await agent.RequestScreenAsync(AgentTarget.Desktop);

await session.LaunchAsync(program, arguments);
var deadline = DateTime.UtcNow + TimeSpan.FromSeconds(15);
var seen = await screen.ObserveAsync();
while (seen.Windows.Count == 0)
{
    if (DateTime.UtcNow > deadline)
    {
        Console.Error.WriteLine("no window opened");
        return 1;
    }

    await screen.WaitForChangeAsync(seen.Revision, TimeSpan.FromSeconds(1));
    seen = await screen.ObserveAsync();
}

await screen.WaitForQuietAsync(TimeSpan.FromMilliseconds(500), TimeSpan.FromSeconds(5));
seen = await screen.ObserveAsync();
await File.WriteAllBytesAsync(picture, seen.Png);
foreach (var window in seen.Windows)
{
    Console.WriteLine($"{window.Id} {window.AppId}: {window.Title}");
}

return 0;
