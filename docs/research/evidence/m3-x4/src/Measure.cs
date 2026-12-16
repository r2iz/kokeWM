using System.Diagnostics;
using System.Globalization;

namespace X4;

static class Clock
{
    public static long Now() => Stopwatch.GetTimestamp();
    public static double Ms(long from, long to) => (to - from) * 1000.0 / Stopwatch.Frequency;
    public static double MsSince(long from) => Ms(from, Now());
}

static class Stats
{
    // Nearest-rank percentiles.
    public static Dictionary<string, object> Of(IEnumerable<double> values)
    {
        var xs = values.ToArray();
        Array.Sort(xs);
        if (xs.Length == 0) return new() { ["n"] = 0 };
        double P(double p) => xs[Math.Clamp((int)Math.Ceiling(p * xs.Length) - 1, 0, xs.Length - 1)];
        return new()
        {
            ["n"] = xs.Length,
            ["min"] = R(xs[0]),
            ["p50"] = R(P(0.50)),
            ["p90"] = R(P(0.90)),
            ["p95"] = R(P(0.95)),
            ["p99"] = R(P(0.99)),
            ["p999"] = R(P(0.999)),
            ["max"] = R(xs[^1]),
            ["mean"] = R(xs.Average()),
            ["over10"] = xs.Count(x => x > 10),
            ["over50"] = xs.Count(x => x > 50),
        };
    }

    public static double R(double x) => Math.Round(x, 3);
}

static class Mem
{
    // /proc/self/status in kB (Threads as a count).
    public static Dictionary<string, long> Status()
    {
        var keys = new[] { "VmRSS", "RssAnon", "RssFile", "RssShmem", "VmHWM", "Threads" };
        var result = new Dictionary<string, long>();
        foreach (var line in File.ReadLines("/proc/self/status"))
        {
            int colon = line.IndexOf(':');
            if (colon < 0) continue;
            var key = line[..colon];
            if (!keys.Contains(key)) continue;
            var value = line[(colon + 1)..].Trim().Split(' ')[0];
            result[key] = long.Parse(value, CultureInfo.InvariantCulture);
        }
        var gc = GC.GetGCMemoryInfo();
        result["GcHeapKB"] = gc.HeapSizeBytes / 1024;
        result["GcCommittedKB"] = gc.TotalCommittedBytes / 1024;
        return result;
    }

    public static void FullGc()
    {
        for (int i = 0; i < 3; i++)
        {
            GC.Collect();
            GC.WaitForPendingFinalizers();
        }
    }
}
