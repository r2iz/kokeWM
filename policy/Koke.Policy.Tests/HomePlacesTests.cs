// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using Koke.Policy.Sdk;
using static Koke.Policy.Tests.SdkWorlds;

namespace Koke.Policy.Tests;

/// <summary>
/// m7 dog2 (the homes, J-8149): <see cref="Changes.Place(WindowId, Rect)"/> keeps or drops a
/// window's home on each case of koke-policy's testdata/home-places.txt, as kokeWM's
/// wm::Windows and koke-policy's batch world do on the same table.
/// </summary>
public class HomePlacesTests
{
    static IEnumerable<string> Lines() =>
        File.ReadLines(Path.Combine(AppContext.BaseDirectory, "homes", "home-places.txt"))
            .Select(line => line.Trim())
            .Where(line => line.Length > 0 && !line.StartsWith('#'));

    static Rect RectOf(string text)
    {
        var n = text.Trim().Split(',').Select(n => double.Parse(n, CultureInfo.InvariantCulture)).ToArray();
        return R(n[0], n[1], n[2], n[3]);
    }

    static Dictionary<string, (HeadIdentity Head, Rect At)> Monitors() =>
        Lines().Where(line => line.StartsWith("monitor ", StringComparison.Ordinal))
            .Select(line => line.Split(' ', StringSplitOptions.RemoveEmptyEntries))
            .ToDictionary(w => w[1], w => (new HeadIdentity
            {
                Make = w[2],
                Model = w[3],
                Serial = w[4] == "-" ? "" : w[4],
                Connector = w[5],
            }, RectOf(w[6])));

    public static TheoryData<string> Cases() =>
        [.. Lines().Where(line => line.StartsWith("case ", StringComparison.Ordinal)).Select(line => line["case ".Length..])];

    [Fact]
    public void TheTableHoldsTheCases() => Assert.True(Cases().Count >= 20);

    [Theory]
    [MemberData(nameof(Cases))]
    public void APlaceKeepsOrDropsTheHomeAsKokeWmDoes(string line)
    {
        var parts = line.Split('|').Select(part => part.Trim()).ToArray();
        var monitors = Monitors();
        var outputs = parts[1].Split(' ', StringSplitOptions.RemoveEmptyEntries)
            .Select((name, k) => new OutputInfo
            {
                Id = new OutputId((uint)k + 1),
                Identity = monitors[name].Head,
                Rect = monitors[name].At,
                Usable = monitors[name].At,
            })
            .ToList();
        var start = RectOf(parts[3]);
        var world = new World
        {
            Serial = 1,
            Outputs = outputs,
            KeyboardOwner = KeyboardOwner.None,
        };
        var window = new WindowInfo
        {
            Id = Id(1),
            Rect = start,
            Output = world.OutputOf(start, null)?.Id,
            State = WindowState.Normal,
            Home = new Home(monitors[parts[2]].Head, start),
        };
        var changes = new Changes(world with { Windows = [window], Stack = [Id(1)] });
        foreach (var place in parts[4].Split(';'))
            changes.Place(Id(1), RectOf(place));
        Assert.Equal(parts[5] == "kept", In(changes.World, 1).Home is not null);
    }
}
