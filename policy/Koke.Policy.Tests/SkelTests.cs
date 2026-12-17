// SPDX-License-Identifier: GPL-3.0-or-later
using System.Reflection;
using System.Runtime.Versioning;
using System.Text.RegularExpressions;
using System.Xml.Linq;
using Koke.Policy.Host;
using Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

/// <summary>
/// The skel's policy (<c>data/skel/policy</c>, m3-plan K2), which an installed kokeWM copies into
/// the user's <c>~/.config/kokewm/policy/</c>: the source of the built-in default policy too, it
/// compiles as the host compiles a user's source, and the skel says the version of the SDK's API
/// it is written against (m3-plan 3.39).
/// </summary>
public partial class SkelTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    static readonly string Skel = Path.Combine(AppContext.BaseDirectory, "skel");

    [Fact]
    public async Task TheSkelsPolicyCompilesIntoAGeneration()
    {
        var source = SourceSet.Read(Path.Combine(Skel, "policy"));
        Assert.Equal(["Default.cs"], source.Files.Select(f => f.Name));
        var result = await shared.Compiler.CompileAsync(source);
        Assert.Empty(result.Diagnostics);
        var generation = new GenerationLoader().Load(1, new PolicyImage(source, result.Assembly!), new PolicyContext());
        Assert.NotNull(generation.Policy);
    }

    /// <summary>
    /// E4 (J-5570): the skel's policy, built as the host builds a user's copy, declares the default
    /// package's six effects once on a connection of stage 4 (its own arm names them; the SDK adds
    /// none twice), and none on one of stage 3, where it declares the default decoration as before.
    /// </summary>
    [Theory]
    [InlineData(4u, 6)]
    [InlineData(3u, 0)]
    public async Task TheSkelsPolicyDeclaresTheDefaultPackageFromStage4(uint version, int effects)
    {
        var source = SourceSet.Read(Path.Combine(Skel, "policy"));
        var result = await shared.Compiler.CompileAsync(source);
        Assert.Empty(result.Diagnostics);
        var context = new PolicyContext { ProtocolVersion = version, Log = TextWriter.Null, DefaultPackage = Koke.Policy.Defaults.DefaultEffects.Package };
        var policy = new GenerationLoader().Load(1, new PolicyImage(source, result.Assembly!), context).Policy!;
        var opening = policy.Connected(Tier2SdkTests.TwoOutputs());
        var declared = opening.OfType<Command.DeclareEffect>().ToList();
        Assert.Equal(effects, declared.Count);
        Assert.All(declared, d => Assert.True(d.Effect!.Body.DefaultPackage));
        Assert.Equal(effects, declared.Select(d => d.Effect!.Body.StandsFor).Distinct().Count());
        Assert.Single(opening.OfType<Command.UiDeclare>());
    }

    /// <summary>
    /// F (the user's move to M7; m7-stage4-freeze 6.2's (v)): the skel's Default.cs of M6 as an
    /// installed kokeWM of m3 copied it into the user's policy directory (c9698c24, beside an
    /// sdk_api of 3; <c>Samples/M6Skel</c>) compiles against SDK 4 as the launcher builds a user's
    /// source (its *.cs files alone, with Roslyn: the Policy.csproj beside them is the IDE's and
    /// is not read), and runs: its opening on a connection of stage 4 is today's skel's, the
    /// default package the SDK declares for it (J-5685's (c)) where today's skel names it, and on
    /// one of stage 3 it is today's too.
    /// </summary>
    [Theory]
    [InlineData(4u)]
    [InlineData(3u)]
    public async Task TheM6SkelsPolicyCompilesAndOpensAsTodaysOnSdk4(uint version)
    {
        using var dir = new TempDir();
        var m6 = Samples.Source(dir, "M6Skel/Default");
        Assert.Equal(["Default.cs"], m6.Files.Select(f => f.Name));
        var m6Built = await shared.Compiler.CompileAsync(m6);
        Assert.DoesNotContain(m6Built.Diagnostics, d => d.Contains(": error "));
        var today = SourceSet.Read(Path.Combine(Skel, "policy"));
        var todayBuilt = await shared.Compiler.CompileAsync(today);
        var opened = Opening(m6, m6Built.Assembly!, version);
        Assert.Single(opened.OfType<Command.UiDeclare>());
        Assert.Equal(version >= 4 ? 6 : 0, opened.OfType<Command.DeclareEffect>().Count(d => d.Effect!.Body.DefaultPackage));
        Assert.Equal(Wire(Opening(today, todayBuilt.Assembly!, version)), Wire(opened));
    }

    // The commands a policy built from source opens a connection of version with.
    static IReadOnlyList<Command> Opening(SourceSet source, byte[] assembly, uint version)
    {
        var context = new PolicyContext { ProtocolVersion = version, Log = TextWriter.Null, DefaultPackage = Koke.Policy.Defaults.DefaultEffects.Package };
        var policy = new GenerationLoader().Load(1, new PolicyImage(source, assembly), context).Policy!;
        return policy.Connected(Tier2SdkTests.TwoOutputs());
    }

    // Commands as the host writes them, in their order.
    static List<string> Wire(IReadOnlyList<Command> commands) =>
        [.. commands.Select(c => Convert.ToHexStringLower(Google.Protobuf.MessageExtensions.ToByteArray(WireMapping.ToWire(c))))];

    /// <summary>
    /// U1210#2 (chapter 151): the skel's IDE project (<c>Policy.csproj</c>, which kokeWM does not
    /// read) references what kokeWM's compiler gives a policy beside the framework, the SDK and the
    /// default package (<see cref="Koke.Policy.Compiler.ReferenceSet"/>), and runs the translator
    /// kokeWM's compile runs. A policy that named a type of an assembly only the IDE project
    /// referenced (the contract's wire, Google.Protobuf) would build in the IDE and be refused by
    /// kokeWM.
    /// </summary>
    [Fact]
    public void TheSkelsIdeProjectReferencesWhatKokewmGivesAPolicy()
    {
        var project = XDocument.Load(Path.Combine(Skel, "policy", "Policy.csproj"));
        List<string> Named(string element, string attribute) =>
        [
            .. project.Descendants(element)
                .Select(e => Path.GetFileName(((string?)e.Attribute(attribute) ?? "").Replace('\\', '/')))
                .Order(StringComparer.Ordinal),
        ];
        var own = Path.GetDirectoryName(typeof(IPolicy).Assembly.Location);
        List<string> given =
        [
            .. shared.References.References.OfType<Microsoft.CodeAnalysis.PortableExecutableReference>()
                .Where(r => Path.GetDirectoryName(r.FilePath) == own)
                .Select(r => Path.GetFileName(r.FilePath!))
                .Order(StringComparer.Ordinal),
        ];
        Assert.Equal(["Koke.Policy.Defaults.dll", "Koke.Policy.Sdk.dll"], given);
        Assert.Equal(given, Named("Reference", "HintPath"));
        Assert.Equal([Koke.Policy.Compiler.GeneratorSet.TranslatorFile], Named("Analyzer", "Include"));
    }

    [Fact]
    public void TheSkelsIdeProjectTargetsTheHostsFrameworkAndLanguage()
    {
        var project = XDocument.Load(Path.Combine(Skel, "policy", "Policy.csproj"));
        var target = typeof(GenerationLoader).Assembly.GetCustomAttribute<TargetFrameworkAttribute>()!;
        var version = new FrameworkName(target.FrameworkName).Version;
        Assert.Equal($"net{version.ToString(2)}", project.Descendants("TargetFramework").Single().Value);
        Assert.Equal(shared.Compiler.Language, project.Descendants("LangVersion").Single().Value);
    }

    [Fact]
    public void TheSkelSaysTheSdksApiVersion()
    {
        var match = SdkApiLine().Match(File.ReadAllText(Path.Combine(Skel, "skel.toml")));
        Assert.True(match.Success, "skel.toml has no sdk_api");
        var sdk = typeof(PolicyBuilder).Assembly.GetCustomAttribute<KokeSdkApiAttribute>();
        Assert.NotNull(sdk);
        Assert.True(sdk.Version >= 1);
        Assert.Equal(sdk.Version, int.Parse(match.Groups[1].Value));
    }

    [GeneratedRegex(@"^sdk_api\s*=\s*(\d+)\s*$", RegexOptions.Multiline)]
    private static partial Regex SdkApiLine();
}
