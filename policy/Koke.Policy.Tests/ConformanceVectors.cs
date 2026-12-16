// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;
using Google.Protobuf;
using Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>One step of a conformance vector.</summary>
abstract record VectorStep(string At);

/// <summary>kokeWM's world from this step on.</summary>
sealed record WorldStep(string At, World World) : VectorStep(At);

/// <summary>kokeWM asks where a new window goes; with <see cref="Expect"/>, what both of its policies answer.</summary>
sealed record ManageStep(string At, Manage Manage, ManageReply? Expect) : VectorStep(At);

/// <summary>
/// The user presses keys the policy bound to a callback, the pointer at <see cref="Pointer"/> (the
/// second stage's); with <see cref="IfBound"/>, a policy that bound them to none skips the step.
/// </summary>
sealed record PressStep(string At, string Keys, Point? Pointer, bool IfBound) : VectorStep(At);

/// <summary>A client asks to activate a window.</summary>
sealed record ActivateStep(string At, Activate Activate) : VectorStep(At);

/// <summary>kokeWM asks whether an output may show a group (the second stage).</summary>
sealed record ActivateGroupStep(string At, ActivateGroupRequest Request) : VectorStep(At);

/// <summary>kokeWM tells the policy what happened.</summary>
sealed record EventStep(string At, Event Event) : VectorStep(At);

/// <summary>The session ends; the next step starts another, from the world as it is then.</summary>
sealed record ReconnectStep(string At) : VectorStep(At);

/// <summary>A vector: the contract's stage it is played in (2: k = 2, m6-plan K5), and its steps.</summary>
sealed record Vector(uint Stage, List<VectorStep> Steps);

/// <summary>
/// The policy contract's conformance vectors (m2-plan W5; the second stage's, m4-plan V8):
/// proto/kokewm/policy/v1/conformance, which the build copies next to the tests and
/// koke-policy's tests read too (its tests/conformance/vectors.rs describes the format). The
/// messages are the .proto's in the protobuf JSON mapping, read by Google.Protobuf's parser,
/// which refuses unknown fields.
/// </summary>
static class ConformanceVectors
{
    static readonly string[] Actions = ["world", "manage", "press", "activate", "activateGroup", "event", "reconnect"];

    static string Folder => Path.Combine(AppContext.BaseDirectory, "conformance");

    /// <summary>The vectors' names (their files' names without .json), in order.</summary>
    public static IEnumerable<string> Names() =>
        Directory.Exists(Folder)
            ? Directory.GetFiles(Folder, "*.json").Select(f => Path.GetFileNameWithoutExtension(f)).Order(StringComparer.Ordinal)
            : [];

    /// <summary>Vector <paramref name="name"/>.</summary>
    public static Vector Read(string name)
    {
        using var document = JsonDocument.Parse(File.ReadAllText(Path.Combine(Folder, name + ".json")));
        var root = document.RootElement;
        Known(root, name, "about", "stage", "steps");
        Assert.False(string.IsNullOrEmpty(root.GetProperty("about").GetString()), $"{name} says nothing about itself");
        uint stage = root.GetProperty("stage").GetUInt32();
        Assert.True(stage is 2, $"{name}: no stage {stage} (kokeWM and the host speak 2 and 3: k = 2)");
        return new(stage, root.GetProperty("steps").EnumerateArray().Select((step, n) => Step(step, $"{name} step {n}")).ToList());
    }

    static VectorStep Step(JsonElement step, string at)
    {
        Known(step, at, [.. Actions, "expect", "why", "pointer", "ifBound"]);
        var present = Actions.Where(a => step.TryGetProperty(a, out _)).ToList();
        Assert.True(present.Count == 1, $"{at}: needs exactly one of {string.Join(", ", Actions)}");
        string action = present[0];
        var body = step.GetProperty(action);
        bool expects = step.TryGetProperty("expect", out var expect);
        Assert.False(expects && action != "manage", $"{at}: only a manage step may expect");
        bool pointed = step.TryGetProperty("pointer", out var pointer);
        bool ifBound = step.TryGetProperty("ifBound", out var bound) && bound.GetBoolean();
        Assert.False((pointed || step.TryGetProperty("ifBound", out _)) && action != "press", $"{at}: only a press step has a pointer of its own and ifBound");
        return action switch
        {
            "world" => new WorldStep(at, Parse<World>(body)),
            "manage" => new ManageStep(at, Parse<Manage>(body), expects ? Parse<ManageReply>(expect) : null),
            "press" => new PressStep(at, body.GetString()!.Trim(), pointed ? Parse<Point>(pointer) : null, ifBound),
            "activate" => new ActivateStep(at, Parse<Activate>(body)),
            "activateGroup" => new ActivateGroupStep(at, Parse<ActivateGroupRequest>(body)),
            "event" => new EventStep(at, Parse<Event>(body)),
            _ => new ReconnectStep(at),
        };
    }

    static T Parse<T>(JsonElement element) where T : IMessage<T>, new() => JsonParser.Default.Parse<T>(element.GetRawText());

    static void Known(JsonElement element, string at, params string[] fields)
    {
        foreach (var property in element.EnumerateObject())
            Assert.True(fields.Contains(property.Name), $"{at}: no field {property.Name}");
    }
}
