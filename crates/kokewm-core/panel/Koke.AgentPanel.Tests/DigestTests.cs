// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text;
using Koke.AgentPanel.Generator;

namespace Koke.AgentPanel.Tests;

public sealed class DigestTests : IDisposable
{
    private readonly string _root = Directory.CreateTempSubdirectory("agent-panel-").FullName;

    public DigestTests()
    {
        Put("crates/kokewm-core/panel/Directory.Build.props", "p");
        Put("crates/kokewm-core/panel/Koke.AgentPanel/A.cs", "a\n");
        Put("crates/kokewm-core/panel/Koke.AgentPanel.Generator/G.cs", "g");
        Put("policy/Koke.Policy.Sdk/Animation.cs", "m");
        Put("policy/Koke.Policy.Sdk/Ui/U.cs", "é");
    }

    public void Dispose() => Directory.Delete(_root, recursive: true);

    private void Put(string path, string text)
    {
        var full = Path.Combine(_root, path);
        Directory.CreateDirectory(Path.GetDirectoryName(full)!);
        File.WriteAllText(full, text, new UTF8Encoding(false));
    }

    // tests/agent_panel_freshness.rs holds the same files to the same value.
    [Fact]
    public void TheSourceDigestIsTheOneRustComputes() =>
        Assert.Equal("1b658469dd86f61700b298074ed113052ec8cb4ae3b64364357371bc2fc45a4e", Freshness.Source(_root));

    [Theory]
    [InlineData("crates/kokewm-core/panel/Koke.AgentPanel/A.cs", "b")]
    [InlineData("crates/kokewm-core/panel/Koke.AgentPanel/Consent/New.cs", "")]
    [InlineData("crates/kokewm-core/panel/Koke.AgentPanel.Generator/G.cs", "h")]
    [InlineData("crates/kokewm-core/panel/Directory.Build.props", "q")]
    [InlineData("policy/Koke.Policy.Sdk/Animation.cs", "n")]
    [InlineData("policy/Koke.Policy.Sdk/Ui/New.cs", "")]
    public void AnInputThatChangesOrAppearsChangesIt(string path, string text)
    {
        var before = Freshness.Source(_root);
        Put(path, text);
        Assert.NotEqual(before, Freshness.Source(_root));
    }

    [Theory]
    [InlineData("crates/kokewm-core/panel/Koke.AgentPanel.Tests/T.cs")]
    [InlineData("crates/kokewm-core/panel/Koke.AgentPanel/obj/Debug/Made.cs")]
    [InlineData("crates/kokewm-core/panel/Koke.AgentPanel/A.cs.swp")]
    [InlineData("policy/Koke.Policy.Sdk/World.cs")]
    public void WhatIsNoInputDoesNot(string path)
    {
        var before = Freshness.Source(_root);
        Put(path, "x");
        Assert.Equal(before, Freshness.Source(_root));
    }

    [Fact]
    public void TheHeaderNamesBothDigests()
    {
        var file = Freshness.Stamp(_root, "const A: u8 = 1;\n");
        Assert.Equal(
            Freshness.Notice
            + "// source-sha256: " + Freshness.Source(_root) + "\n"
            + "// body-sha256: 6e6a7d8ceee55ba406e8fe30173a45702cf3d593e61172ab21f4226a2a8a2b4c\n"
            + "const A: u8 = 1;\n",
            file);
        Assert.StartsWith("// SPDX-License-Identifier: GPL-3.0-or-later\n", file);
    }
}
