// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.RegularExpressions;

namespace Koke.Agent.Tests;

/// <summary>The skill in data/skills, which agents read and run as it is written.</summary>
public sealed partial class SkillTests
{
    private static readonly string Repository = FindRepository();
    private static readonly string Skill = Path.Combine(Repository, "data/skills/kokewm-computer-use");

    [Fact]
    public void ItsFrontmatterNamesIt()
    {
        var lines = File.ReadAllLines(Path.Combine(Skill, "SKILL.md"));
        Assert.Equal(["---", "name: kokewm-computer-use"], lines[..2]);
        Assert.StartsWith("description: ", lines[2]);
        Assert.InRange(lines[2].Length, 40, 1024);
        Assert.Equal("---", lines[3]);
    }

    [Fact]
    public void ItsLinksStayInIt()
    {
        var links = 0;
        foreach (var file in Pages())
        {
            foreach (Match link in Link().Matches(File.ReadAllText(file)))
            {
                var target = Path.GetFullPath(link.Groups[1].Value, Path.GetDirectoryName(file)!);
                Assert.StartsWith(Skill + "/", target);
                Assert.True(Path.Exists(target), $"{file}: {target}");
                links++;
            }
        }

        Assert.NotEqual(0, links);
    }

    [Fact]
    public void ItsCommandsAreKokectls()
    {
        var table = File.ReadAllText(Path.Combine(Repository, "crates/kokectl/src/table.rs"));
        var commands = Pages().SelectMany(file => Command().Matches(File.ReadAllText(file))).Select(m => m.Value).Distinct().ToList();
        Assert.NotEmpty(commands);
        foreach (var command in commands)
        {
            var words = command.Split(' ')[1..].Select(word => $"L\\(\"{word}\"\\)");
            Assert.True(Regex.IsMatch(table, string.Join(",\\s*", words)), command);
        }
    }

    [Fact]
    public void ItsMembersAreTheSdks()
    {
        var members = typeof(KokeAgent).Assembly.GetExportedTypes().SelectMany(t => t.GetMethods()).Select(m => m.Name).ToHashSet();
        foreach (var file in Pages())
        {
            foreach (Match call in Call().Matches(File.ReadAllText(file)))
            {
                Assert.True(members.Contains(call.Groups[1].Value), $"{file}: {call.Value}");
            }
        }
    }

    private static IEnumerable<string> Pages() => Directory.EnumerateFiles(Skill, "*.md", SearchOption.AllDirectories);

    private static string FindRepository()
    {
        var directory = AppContext.BaseDirectory;
        while (!File.Exists(Path.Combine(directory, "sdk/Koke.Agent.slnx")))
        {
            directory = Path.GetDirectoryName(directory) ?? throw new InvalidOperationException("not in the repository");
        }

        return directory;
    }

    [GeneratedRegex(@"\]\(([^)#:]+)\)")]
    private static partial Regex Link();

    [GeneratedRegex(@"kokectl agent (session )?[a-z]+")]
    private static partial Regex Command();

    [GeneratedRegex(@"(?<!File\.)\b([A-Z][A-Za-z]+Async)\b")]
    private static partial Regex Call();
}
