// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;

namespace Koke.AgentPanel.Generator;

/// <summary>Rust expressions, the same whatever the culture.</summary>
internal static class Rust
{
    private const int LineWidth = 100;

    internal static string Struct(string name, params ReadOnlySpan<(string Name, string Value)> fields)
    {
        var items = new string[fields.Length];
        for (var i = 0; i < fields.Length; i++)
        {
            items[i] = $"{fields[i].Name}: {fields[i].Value}";
        }

        return List(name + " { ", items, " }");
    }

    internal static string Slice(IEnumerable<string> items) => List("&[", [.. items], "]");

    internal static string Array(params string[] items) => List("[", items, "]");

    internal static string Some(string? value) => value is null ? "None" : $"Some({value})";

    internal static string Bool(bool value) => value ? "true" : "false";

    internal static string Float(float value) => Decimal(value.ToString("R", CultureInfo.InvariantCulture));

    internal static string Float(double value) => Decimal(value.ToString("R", CultureInfo.InvariantCulture));

    internal static string Int(int value) => value.ToString(CultureInfo.InvariantCulture);

    /// <summary><paramref name="value"/> has no control characters.</summary>
    internal static string String(string value) =>
        $"\"{value.Replace("\\", "\\\\", StringComparison.Ordinal).Replace("\"", "\\\"", StringComparison.Ordinal)}\"";

    private static string Decimal(string digits) => digits.AsSpan().ContainsAny('.', 'E') ? digits : digits + ".0";

    /// <summary>On one line if it fits, or each item on its own.</summary>
    private static string List(string open, string[] items, string close)
    {
        var line = open + string.Join(", ", items) + close;
        return line.Length <= LineWidth && !line.Contains('\n')
            ? line
            : $"{open.TrimEnd()}\n{string.Concat(items.Select(item => $"    {item.Replace("\n", "\n    ", StringComparison.Ordinal)},\n"))}{close.TrimStart()}";
    }
}
