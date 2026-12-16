// SPDX-License-Identifier: GPL-3.0-or-later
using System.Reflection;
using System.Runtime.CompilerServices;

namespace Koke.Policy.Tests;

/// <summary>
/// The SDK's public API is its own (ADR-022 decision 16, m3-plan 3.50): a policy's source depends
/// on it alone, so that the contract's wire types and Google.Protobuf can change under it. A
/// version of the API takes nothing away from the one before (m3-plan 3.39): a record's public
/// constructors stay as they were (a parameter more would break a source that calls them;
/// what a record gains is an init property).
/// </summary>
public class SdkApiTests
{
    static readonly Assembly Sdk = typeof(Koke.Policy.Sdk.PolicyBuilder).Assembly;

    static readonly string[] Hidden = ["Koke.Policy.Wire", "Google.Protobuf"];

    static bool IsHidden(Type type) => Hidden.Contains(type.Assembly.GetName().Name);

    // Every type a public signature of `type` names: its base and interfaces, and the types of its
    // public fields, properties, events, constructors' and methods' parameters and returns.
    static IEnumerable<(string Where, Type Type)> Named(Type type)
    {
        const BindingFlags Public = BindingFlags.Public | BindingFlags.Instance | BindingFlags.Static | BindingFlags.DeclaredOnly;
        if (type.BaseType is { } baseType) yield return ("base", baseType);
        foreach (var i in type.GetInterfaces()) yield return ("interface", i);
        foreach (var f in type.GetFields(Public)) yield return (f.Name, f.FieldType);
        foreach (var p in type.GetProperties(Public)) yield return (p.Name, p.PropertyType);
        foreach (var e in type.GetEvents(Public)) yield return (e.Name, e.EventHandlerType!);
        foreach (var m in type.GetMethods(Public).Cast<MethodBase>().Concat(type.GetConstructors(Public)))
        {
            if (m is MethodInfo method) yield return ($"{m.Name} returns", method.ReturnType);
            foreach (var p in m.GetParameters()) yield return ($"{m.Name}({p.Name})", p.ParameterType);
        }
    }

    // `type` and the types it is made of (array elements, generic arguments).
    static IEnumerable<Type> Parts(Type type)
    {
        yield return type;
        if (type.HasElementType)
            foreach (var t in Parts(type.GetElementType()!)) yield return t;
        if (type.IsGenericType)
            foreach (var t in type.GetGenericArguments().SelectMany(Parts)) yield return t;
    }

    [Fact]
    public void NoPublicSignatureOfTheSdkNamesAWireOrProtobufType()
    {
        var leaks = Sdk.GetExportedTypes()
            .SelectMany(t => Named(t).Where(n => Parts(n.Type).Any(IsHidden)).Select(n => $"{t.FullName}.{n.Where}: {n.Type}"))
            .ToList();
        Assert.Empty(leaks);
    }

    static int ApiVersion => Sdk.GetCustomAttribute<Koke.Policy.Sdk.KokeSdkApiAttribute>()!.Version;

    static string Snapshots => Path.Combine(AppContext.BaseDirectory, "SdkApi");

    // Where the snapshots are in the repository, for KOKE_REGEN=1.
    static string SourceSnapshots([CallerFilePath] string here = "") => Path.Combine(Path.GetDirectoryName(here)!, "SdkApi");

    // Every public constructor of the SDK's records, but the copy constructor: its type and its
    // parameters' types and names, one line each, in order.
    static List<string> RecordConstructors()
    {
        const BindingFlags Public = BindingFlags.Public | BindingFlags.Instance | BindingFlags.DeclaredOnly;
        return [.. Sdk.GetExportedTypes()
            .Where(t => t.GetMethod("PrintMembers", BindingFlags.NonPublic | BindingFlags.Instance) is not null)
            .SelectMany(t => t.GetConstructors(Public)
                .Where(c => c.GetParameters() is not [{ } only] || only.ParameterType != t)
                .Select(c => $"{t.FullName}({string.Join(", ", c.GetParameters().Select(p => $"{p.ParameterType} {p.Name}"))})"))
            .Order(StringComparer.Ordinal)];
    }

    /// <summary>
    /// Every record constructor of each version's snapshot (<c>SdkApi/records-N.txt</c>) is still
    /// there, as it was; the version the SDK says has its snapshot (KOKE_REGEN=1 writes it).
    /// </summary>
    [Fact]
    public void NoVersionChangesTheConstructorsOfTheRecordsOfTheOneBefore()
    {
        var now = RecordConstructors();
        if (Environment.GetEnvironmentVariable("KOKE_REGEN") == "1")
            File.WriteAllLines(Path.Combine(SourceSnapshots(), $"records-{ApiVersion}.txt"), now);
        var versions = Directory.GetFiles(Snapshots, "records-*.txt")
            .Select(f => int.Parse(Path.GetFileNameWithoutExtension(f)["records-".Length..]))
            .Order()
            .ToList();
        Assert.Contains(ApiVersion, versions);
        Assert.Contains(2, versions);
        foreach (int version in versions)
        {
            var gone = File.ReadAllLines(Path.Combine(Snapshots, $"records-{version}.txt")).Except(now).ToList();
            Assert.True(gone.Count == 0, $"API {version}'s record constructors changed or went: {string.Join("; ", gone)}");
        }
    }

    [Fact]
    public void TheSdkDoesNotReferenceTheWireAssemblies()
    {
        var referenced = Sdk.GetReferencedAssemblies().Select(a => a.Name).ToList();
        Assert.DoesNotContain(referenced, name => Hidden.Contains(name));
    }
}
