// SPDX-License-Identifier: GPL-3.0-or-later
using System.Buffers.Binary;
using System.Diagnostics;
using System.Text;
using Koke.Policy.Sdk.Shaders;

namespace Koke.Policy.Tests.Shaders;

/// <summary>
/// The SDK's GLSL helper (m7-plan G2; J-5559): glslc -O0 alone under util-linux's prlimit and a
/// wall clock, one at a time, with the ABI v1 headers on its include path, and a clean SDK error
/// for each way it can fail (a tool missing, a limit hit, a compile error with its words cut to
/// 4 KiB). It needs glslc and prlimit, as a policy that compiles GLSL does.
/// </summary>
public class GlslCompilerTests
{
    internal static string Sample(string name) => File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "Shaders", "Samples", name));

    // Whether `words` hold an instruction of `opcode`.
    static bool Holds(ReadOnlyMemory<byte> spirv, ushort opcode)
    {
        var bytes = spirv.Span;
        for (int at = 20; at + 4 <= bytes.Length;)
        {
            uint word = BinaryPrimitives.ReadUInt32LittleEndian(bytes[at..]);
            if ((word & 0xFFFF) == opcode) return true;
            int count = (int)(word >> 16);
            if (count == 0) return false;
            at += count * 4;
        }
        return false;
    }

    const ushort OpLoopMerge = 246;
    const ushort OpFunctionCall = 57;

    [Theory]
    [InlineData("wave.frag", ShaderKind.WindowPlane)]
    [InlineData("tint.frag", ShaderKind.WindowMesh)]
    [InlineData("gradient.frag", ShaderKind.UiFill)]
    public void ASampleOfEachKindCompilesWithItsHeader(string name, ShaderKind kind)
    {
        var shader = Shader.FromGlsl(Sample(name), kind);
        Assert.Equal(kind, shader.Kind);
        Assert.Equal(0x07230203u, BinaryPrimitives.ReadUInt32LittleEndian(shader.Spirv.Span));
        Assert.True(Holds(shader.Spirv, OpFunctionCall), "-O0 leaves the header's helpers as calls for kokeWM's inlining");
        Assert.Equal(shader.Key, Shader.FromGlsl(Sample(name), kind).Key);
    }

    /// <summary>
    /// P0-2's 100,000-iteration [[unroll]] sample, which `glslc -O` took to 46 GB: the helper
    /// compiles it at -O0 in a moment and within its limits, leaving the loop (with its unroll
    /// hint) to kokeWM's checker, whose unrolling runs under the checker's own limits
    /// (UNROLL_BUDGET). Run under `scripts/capped.sh --mem 2G --timeout 60` too (J-5559).
    /// </summary>
    [Fact]
    public void P02sUnrollSampleCompilesAtO0WithinTheHelpersLimitsLeavingTheLoop()
    {
        var watch = Stopwatch.StartNew();
        var shader = Shader.FromGlsl(Sample("unroll-100000.frag"), ShaderKind.WindowPlane);
        Assert.True(watch.Elapsed < TimeSpan.FromSeconds(10), $"{watch.Elapsed}");
        Assert.True(shader.Spirv.Length < 16 * 1024, $"{shader.Spirv.Length} bytes: no unrolling at -O0");
        Assert.True(Holds(shader.Spirv, OpLoopMerge), "the loop is left for kokeWM's checker");
    }

    /// <summary>A source that takes glslc past its address space (a macro that doubles 40 times) is the SDK's clean error, not the machine's.</summary>
    [Fact]
    public void ASourcePastTheHelpersLimitsIsACleanError()
    {
        var bomb = new StringBuilder("#version 450\nlayout(location = 0) in vec2 v_local;\nlayout(location = 0) out vec4 o;\n#define A0 v_local.x\n");
        for (int i = 1; i <= 40; i++) bomb.Append($"#define A{i} (A{i - 1}+A{i - 1})\n");
        bomb.Append("void main() { o = vec4(A40); }\n");
        var error = Assert.Throws<GlslCompileException>(() => Shader.FromGlsl(bomb.ToString(), ShaderKind.WindowPlane));
        Assert.Equal(GlslFailure.LimitHit, error.Failure);
        Assert.Contains("512 MiB", error.Message);
    }

    [Fact]
    public void ACompilerThatRunsPastItsWallClockIsKilled()
    {
        var hasty = new GlslCompiler("glslc", "prlimit") { WallClock = TimeSpan.FromMilliseconds(1) };
        var error = Assert.Throws<GlslCompileException>(() => hasty.Compile(Sample("wave.frag"), ShaderKind.WindowPlane));
        Assert.Equal(GlslFailure.LimitHit, error.Failure);
    }

    // A stand-in for glslc: a shell script of `body`, in the test's temporary directory.
    internal static string FakeGlslc(string name, string body)
    {
        string dir = Path.Combine(Path.GetTempPath(), "koke-glsl-fakes");
        Directory.CreateDirectory(dir);
        string path = Path.Combine(dir, name);
        File.WriteAllText(path, "#!/bin/sh\n" + body + "\n");
        File.SetUnixFileMode(path, UnixFileMode.UserRead | UnixFileMode.UserWrite | UnixFileMode.UserExecute);
        return path;
    }

    /// <summary>prlimit gives the compiler its address space and CPU time (the limits are the child's, not the SDK's process's).</summary>
    [Fact]
    public void TheCompilerRunsUnderItsAddressSpaceAndCpuLimits()
    {
        var told = Assert.Throws<GlslCompileException>(() =>
            new GlslCompiler(FakeGlslc("limits", "cat >/dev/null; ulimit -v >&2; ulimit -t >&2; ulimit -c >&2; exit 3"), "prlimit").Compile("x", ShaderKind.WindowPlane));
        Assert.Equal(["524288", "5", "0"], told.Log.Split('\n', StringSplitOptions.RemoveEmptyEntries));
        var watch = Stopwatch.StartNew();
        var spin = new GlslCompiler(FakeGlslc("spin", "cat >/dev/null; while :; do :; done"), "prlimit") { CpuSeconds = 1 };
        Assert.Equal(GlslFailure.LimitHit, Assert.Throws<GlslCompileException>(() => spin.Compile("x", ShaderKind.WindowPlane)).Failure);
        Assert.True(watch.Elapsed < TimeSpan.FromSeconds(5), $"{watch.Elapsed}");
    }

    /// <summary>The wall clock bounds the whole run: a compiler that never reads its source, and the children it leaves holding the pipes.</summary>
    [Fact]
    public void TheWallClockBoundsACompilerThatDoesNotReadItsSource()
    {
        // CX18-2: "orphan" exits at once and leaves a child holding its pipes.
        foreach (var (name, body) in new[] { ("deaf", "exec sleep 30"), ("parent", "cat >/dev/null; sleep 30; echo done"), ("orphan", "cat >/dev/null; sleep 30 & exit 0") })
        {
            var watch = Stopwatch.StartNew();
            var hung = new GlslCompiler(FakeGlslc(name, body), "prlimit") { WallClock = TimeSpan.FromSeconds(1) };
            var error = Assert.Throws<GlslCompileException>(() => hung.Compile(new string('a', 4 << 20), ShaderKind.WindowPlane));
            Assert.Equal(GlslFailure.LimitHit, error.Failure);
            Assert.True(watch.Elapsed < TimeSpan.FromSeconds(8), $"{name}: {watch.Elapsed}");
            // The helper is free again at once.
            watch.Restart();
            var next = new GlslCompiler(FakeGlslc("quick", "cat >/dev/null; echo quick >&2; exit 3"), "prlimit");
            Assert.Equal(GlslFailure.CompileError, Assert.Throws<GlslCompileException>(() => next.Compile("x", ShaderKind.WindowPlane)).Failure);
            Assert.True(watch.Elapsed < TimeSpan.FromSeconds(3), $"after {name}: {watch.Elapsed}");
        }
    }

    /// <summary>
    /// CX18-1: inside a call the host watches (a policy's entry has 1 s in all), the compiler gets
    /// only the time the call has left, less a margin, and a compile past it is the SDK's clean
    /// LimitHit before the watchdog takes it for a hang; with no time left it does not start.
    /// </summary>
    [Fact]
    public void ACompileInsideAWatchedCallGetsOnlyTheTimeTheCallHasLeft()
    {
        var slow = new GlslCompiler(FakeGlslc("slow", "cat >/dev/null; sleep 5"), "prlimit");
        var watch = Stopwatch.StartNew();
        using (Koke.Policy.Sdk.CallDeadline.Within(TimeSpan.FromSeconds(1)))
        {
            var error = Assert.Throws<GlslCompileException>(() => slow.Compile("x", ShaderKind.WindowPlane));
            Assert.Equal(GlslFailure.LimitHit, error.Failure);
            Assert.Contains("left", error.Message);
        }
        Assert.True(watch.Elapsed < TimeSpan.FromSeconds(1), $"{watch.Elapsed}");
        var started = Path.Combine(Path.GetTempPath(), $"koke-glsl-started-{Guid.NewGuid():N}");
        var marking = new GlslCompiler(FakeGlslc("marks", $"touch {started}; cat >/dev/null; exit 3"), "prlimit");
        using (Koke.Policy.Sdk.CallDeadline.Within(TimeSpan.FromMilliseconds(50)))
            Assert.Equal(GlslFailure.LimitHit, Assert.Throws<GlslCompileException>(() => marking.Compile("x", ShaderKind.WindowPlane)).Failure);
        Assert.False(File.Exists(started), "no time left: glslc does not start");
    }

    /// <summary>AU-9: the headers are written for each compilation and removed after it.</summary>
    [Fact]
    public void TheHeadersAreRemovedAfterEachCompilation()
    {
        var told = Assert.Throws<GlslCompileException>(() =>
            new GlslCompiler(FakeGlslc("includes", "cat >/dev/null; while [ $# -gt 0 ]; do [ \"$1\" = -I ] && echo \"$2\" >&2; shift; done; exit 3"), "prlimit").Compile("x", ShaderKind.WindowPlane));
        string dir = told.Log.Trim();
        Assert.StartsWith(Path.GetTempPath(), dir);
        Assert.False(Directory.Exists(dir), $"{dir} is left");
    }

    /// <summary>AU-9: a directory for the headers that cannot be made is the SDK's clean error, and the next compilation tries again.</summary>
    [Fact]
    public void HeadersThatCannotBeWrittenAreACleanErrorTriedAgainNextTime()
    {
        var blocked = Path.Combine(Path.GetTempPath(), $"koke-glsl-blocked-{Guid.NewGuid():N}");
        File.WriteAllText(blocked, "");
        try
        {
            var full = new GlslCompiler("glslc", "prlimit") { TempRoot = blocked };
            var error = Assert.Throws<GlslCompileException>(() => full.Compile(Sample("wave.frag"), ShaderKind.WindowPlane));
            Assert.Equal(GlslFailure.LimitHit, error.Failure);
            Assert.Contains("headers", error.Message);
            Assert.Equal(ShaderKind.WindowPlane, Shader.FromGlsl(Sample("wave.frag"), ShaderKind.WindowPlane).Kind);
        }
        finally
        {
            File.Delete(blocked);
        }
    }

    [Fact]
    public void ACompileErrorSaysWhyWithinFourKiB()
    {
        var source = "#version 450\n" + string.Concat(Enumerable.Repeat("float x = ;\n", 400));
        var error = Assert.Throws<GlslCompileException>(() => Shader.FromGlsl(source, ShaderKind.WindowPlane));
        Assert.Equal(GlslFailure.CompileError, error.Failure);
        Assert.Contains("error", error.Log);
        Assert.True(Encoding.UTF8.GetByteCount(error.Log) <= GlslCompiler.MaxLogBytes);
    }

    [Fact]
    public void AMissingToolIsSaid()
    {
        var noGlslc = Assert.Throws<GlslCompileException>(() => new GlslCompiler("/nonexistent/glslc", "prlimit").Compile(Sample("wave.frag"), ShaderKind.WindowPlane));
        Assert.Equal(GlslFailure.ToolMissing, noGlslc.Failure);
        Assert.Contains("glslc", noGlslc.Message);
        var noPrlimit = Assert.Throws<GlslCompileException>(() => new GlslCompiler("glslc", "/nonexistent/prlimit").Compile(Sample("wave.frag"), ShaderKind.WindowPlane));
        Assert.Equal(GlslFailure.ToolMissing, noPrlimit.Failure);
        Assert.Contains("prlimit", noPrlimit.Message);
    }

    /// <summary>
    /// CS-cs: work a watched call started (a task, a timer) that runs after the call has ended is
    /// no longer held to the call's deadline: the host's watchdog no longer watches it.
    /// </summary>
    [Fact]
    public async Task WorkThatOutlivesAWatchedCallIsNotHeldToItsDeadline()
    {
        var refusing = new GlslCompiler(FakeGlslc("refuses-later", "cat >/dev/null; echo no >&2; exit 3"), "prlimit");
        var ended = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        Task<Shader> later;
        using (Koke.Policy.Sdk.CallDeadline.Within(TimeSpan.FromMilliseconds(200)))
            later = Task.Run(async () =>
            {
                await ended.Task;
                return refusing.Compile("x", ShaderKind.WindowPlane);
            });
        await Task.Delay(400);
        ended.SetResult();
        var error = await Assert.ThrowsAsync<GlslCompileException>(() => later);
        Assert.Equal(GlslFailure.CompileError, error.Failure);
    }

    /// <summary>CS-cs (CX18-2): what a compiler killed for its wall clock left behind holding its pipes dies with its session.</summary>
    [Fact]
    public void TheLeftoversOfACompilerPastItsWallClockAreKilled()
    {
        string pidFile = Path.Combine(Path.GetTempPath(), $"koke-glsl-orphan-{Guid.NewGuid():N}");
        var orphaning = new GlslCompiler(FakeGlslc("orphan-pid", $"cat >/dev/null; sleep 30 & echo $! > {pidFile}; exit 0"), "prlimit") { WallClock = TimeSpan.FromSeconds(1) };
        Assert.Equal(GlslFailure.LimitHit, Assert.Throws<GlslCompileException>(() => orphaning.Compile("x", ShaderKind.WindowPlane)).Failure);
        int pid = int.Parse(File.ReadAllText(pidFile).Trim());
        File.Delete(pidFile);
        var watch = Stopwatch.StartNew();
        while (Alive(pid) && watch.Elapsed < TimeSpan.FromSeconds(3)) Thread.Sleep(20);
        Assert.False(Alive(pid), $"the orphan {pid} lives on");

        static bool Alive(int pid)
        {
            try
            {
                string stat = File.ReadAllText($"/proc/{pid}/stat");
                return stat[(stat.LastIndexOf(')') + 2)] != 'Z';
            }
            catch (IOException)
            {
                return false;
            }
        }
    }

    /// <summary>CS-cs (CX18-1): a small shader compiles inside a watched call of the entry's second.</summary>
    [Fact]
    public void ASmallShaderCompilesInsideTheEntrysSecond()
    {
        using (Koke.Policy.Sdk.CallDeadline.Within(TimeSpan.FromSeconds(1)))
            Assert.Equal(ShaderKind.WindowPlane, Shader.FromGlsl(Sample("wave.frag"), ShaderKind.WindowPlane).Kind);
    }

    /// <summary>
    /// CS-cs (CX18-1): inside a watched call, the wait for another compilation counts against the
    /// call's time. The other compilation holds its turn until the test lets it go, and the waiting
    /// one's compiler marks whether it ran (CXR4-5: no assumption about when a task starts).
    /// </summary>
    [Fact]
    public async Task TheWaitForAnotherCompilationCountsAgainstTheCall()
    {
        string marks = Path.Combine(Path.GetTempPath(), $"koke-glsl-wait-{Guid.NewGuid():N}");
        Directory.CreateDirectory(marks);
        string started = Path.Combine(marks, "started"), release = Path.Combine(marks, "release"), ran = Path.Combine(marks, "ran");
        var slow = new GlslCompiler(FakeGlslc("holds-until-released",
            $"cat >/dev/null; touch {started}; n=0; while [ ! -e {release} ] && [ $n -lt 500 ]; do sleep 0.02; n=$((n+1)); done; exit 3"), "prlimit");
        var holding = Task.Run(() => Assert.Throws<GlslCompileException>(() => slow.Compile("x", ShaderKind.WindowPlane)));
        try
        {
            var watch = Stopwatch.StartNew();
            while (!File.Exists(started) && !holding.IsCompleted && watch.Elapsed < TimeSpan.FromSeconds(30)) await Task.Delay(10);
            Assert.True(File.Exists(started), "the holding compilation never started");
            var quick = new GlslCompiler(FakeGlslc("marks-that-it-ran", $"cat >/dev/null; touch {ran}; echo ran >&2; exit 3"), "prlimit");
            Task<GlslCompileException> waiting;
            using (Koke.Policy.Sdk.CallDeadline.Within(TimeSpan.FromMilliseconds(500)))
            {
                waiting = Task.Run(() => Assert.Throws<GlslCompileException>(() => quick.Compile("x", ShaderKind.WindowPlane)));
                Assert.True(await Task.WhenAny(waiting, Task.Delay(TimeSpan.FromSeconds(5))) == waiting, "the wait outlived the call's time");
            }
            Assert.Equal(GlslFailure.LimitHit, (await waiting).Failure);
            Assert.False(File.Exists(ran), "the waiting compilation ran its compiler");
        }
        finally
        {
            File.WriteAllText(release, "");
            await holding.WaitAsync(TimeSpan.FromSeconds(15));
            Directory.Delete(marks, true);
        }
    }

    /// <summary>CS-cs: which tool is missing is told apart through setsid and prlimit.</summary>
    [Fact]
    public void EachMissingToolIsNamed()
    {
        var noPrlimit = Assert.Throws<GlslCompileException>(() => new GlslCompiler("glslc", "/nonexistent/prlimit").Compile("x", ShaderKind.WindowPlane));
        Assert.StartsWith("the GLSL helper needs util-linux's prlimit", noPrlimit.Message);
        var noGlslc = Assert.Throws<GlslCompileException>(() => new GlslCompiler("/nonexistent/glslc", "prlimit").Compile("x", ShaderKind.WindowPlane));
        Assert.StartsWith("the GLSL helper needs shaderc's glslc", noGlslc.Message);
        var noSetsid = Assert.Throws<GlslCompileException>(() => new GlslCompiler("glslc", "prlimit", "/nonexistent/setsid").Compile("x", ShaderKind.WindowPlane));
        Assert.Equal(GlslFailure.ToolMissing, noSetsid.Failure);
        Assert.StartsWith("the GLSL helper needs util-linux's setsid", noSetsid.Message);
    }

    /// <summary>CS-cs: GLSL that compiles to more than 960 KiB at -O0 is the SDK's ShaderException, its output drained.</summary>
    [Fact]
    public void GlslThatCompilesPastTheContractsSizeIsRefused()
    {
        var big = new StringBuilder("#version 450\nlayout(location = 0) in vec2 v_local;\nlayout(location = 0) out vec4 o;\n#define S0 x = x * v_local.y + v_local.x;\n");
        for (int i = 1; i <= 16; i++) big.Append($"#define S{i} S{i - 1} S{i - 1}\n");
        big.Append("void main() { float x = 1.0; S16 o = vec4(x); }\n");
        var watch = Stopwatch.StartNew();
        var error = Record.Exception(() => Shader.FromGlsl(big.ToString(), ShaderKind.WindowPlane));
        Assert.True(error is ShaderException || error is GlslCompileException { Failure: GlslFailure.LimitHit }, $"{error}");
        Assert.True(watch.Elapsed < TimeSpan.FromSeconds(12), $"{watch.Elapsed}");
    }
}
