// SPDX-License-Identifier: MIT
using System.ComponentModel;
using System.Diagnostics;
using System.Text;

namespace Koke.Policy.Sdk.Shaders;

/// <summary>
/// kokeWM's GLSL helper (m7-plan G2; judgment-log J-5559): compiles a policy's GLSL to SPIR-V
/// with <c>glslc -O0</c> alone (the unrolling and optimization are kokeWM's own, in its checker),
/// in a child process held by util-linux's <c>prlimit</c> (address space 512 MiB, CPU 5 seconds,
/// no core file) in a session of its own (util-linux's <c>setsid</c>), one compilation at a time
/// in the process. The whole run (the compiler, what it leaves holding its pipes, the writing of
/// the source) is bounded by a wall clock of 10 seconds, after which the session's processes are
/// killed; inside a call the host watches (a policy's entry has 1 second in all), by the time the
/// call has left too, less a margin (CX18-1). Each kind's header is on the include path
/// (<see cref="ShaderAbi.IncludeOf"/>), written for each compilation and removed after it.
/// <c>glslc</c> (shaderc), <c>prlimit</c> and <c>setsid</c> (util-linux) are runtime dependencies
/// of the helper; without them it says so (<see cref="GlslFailure.ToolMissing"/>). There is no
/// HLSL helper: compile HLSL to SPIR-V yourself and use <see cref="Shader.FromSpirv(ReadOnlySpan{byte}, ShaderKind)"/>.
/// </summary>
public sealed class GlslCompiler
{
    static readonly SemaphoreSlim OneAtATime = new(1, 1);
    static readonly AsyncLocal<GlslCompiler?> InUseHere = new();

    // What a run killed for its wall clock is given to let its pipes reach their ends: inside a
    // watched call, a part of the margin it leaves the host.
    static readonly TimeSpan KillGrace = TimeSpan.FromSeconds(1);
    static readonly TimeSpan CallKillGrace = TimeSpan.FromMilliseconds(50);

    readonly string _glslc;
    readonly string _prlimit;
    readonly string _setsid;

    /// <summary>The helper as the SDK runs it: <c>glslc</c>, <c>prlimit</c> and <c>setsid</c> from the PATH.</summary>
    public static GlslCompiler Default { get; } = new("glslc", "prlimit");

    internal GlslCompiler(string glslc, string prlimit, string setsid = "setsid")
    {
        _glslc = glslc;
        _prlimit = prlimit;
        _setsid = setsid;
    }

    /// <summary>The helper <see cref="Shader.FromGlsl"/> uses: <see cref="Default"/>, unless a test gave another (<see cref="InUse"/>).</summary>
    internal static GlslCompiler Current => InUseHere.Value ?? Default;

    /// <summary><see cref="Shader.FromGlsl"/> uses <paramref name="compiler"/> in this execution context until the scope is disposed (the tests' fakes).</summary>
    internal static IDisposable InUse(GlslCompiler compiler)
    {
        var scope = new Restore(InUseHere.Value);
        InUseHere.Value = compiler;
        return scope;
    }

    sealed class Restore(GlslCompiler? outer) : IDisposable
    {
        public void Dispose() => InUseHere.Value = outer;
    }

    /// <summary>The most bytes of the compiler's words kept in <see cref="GlslCompileException.Log"/>.</summary>
    public const int MaxLogBytes = 4096;

    /// <summary>The compiler's address space, bytes.</summary>
    internal long AddressSpaceBytes { get; init; } = 512L * 1024 * 1024;

    /// <summary>The compiler's CPU time, seconds.</summary>
    internal int CpuSeconds { get; init; } = 5;

    /// <summary>How long the compiler may take before it is killed.</summary>
    internal TimeSpan WallClock { get; init; } = TimeSpan.FromSeconds(10);

    /// <summary>What a compilation inside a watched call leaves of the call's time, for the host's own end of it.</summary>
    internal static readonly TimeSpan CallMargin = TimeSpan.FromMilliseconds(100);

    /// <summary>The directory the headers' directories are made in: the temporary directory by default.</summary>
    internal string? TempRoot { get; init; }

    /// <summary>The shader <paramref name="source"/> compiles to, for <paramref name="kind"/>.</summary>
    /// <exception cref="ArgumentOutOfRangeException">The kind is none of <see cref="ShaderKind"/>.</exception>
    /// <exception cref="GlslCompileException">A tool is missing, the compiler ran past its limits (or the time the host's call has left), the headers could not be written, or the source does not compile.</exception>
    /// <exception cref="ShaderException">What it compiled to is past the contract's 960 KiB.</exception>
    public Shader Compile(string source, ShaderKind kind)
    {
        ArgumentNullException.ThrowIfNull(source);
        if (!Enum.IsDefined(kind)) throw new ArgumentOutOfRangeException(nameof(kind), kind, "no kind of a shader");
        var limit = WallClock;
        bool byCall = false;
        if (CallDeadline.Left is { } left)
        {
            var room = left - CallMargin;
            if (room <= TimeSpan.Zero) throw OutOfCallTime(left);
            if (room < limit) (limit, byCall) = (room, true);
        }
        // The host's call counts the wait for another compilation too; the helper's own wall
        // clock starts with the compilation.
        RunClock clock;
        if (byCall)
        {
            clock = new RunClock(limit, Stopwatch.GetTimestamp(), ByCall: true);
            if (!OneAtATime.Wait(clock.Left)) throw OutOfCallTime(CallDeadline.Left ?? TimeSpan.Zero);
        }
        else
        {
            OneAtATime.Wait();
            clock = new RunClock(limit, Stopwatch.GetTimestamp(), ByCall: false);
        }
        try
        {
            if (clock.Left == TimeSpan.Zero) throw OutOfCallTime(CallDeadline.Left ?? TimeSpan.Zero);
            return Shader.FromSpirv(Run(source, clock), kind);
        }
        finally
        {
            OneAtATime.Release();
        }
    }

    static GlslCompileException OutOfCallTime(TimeSpan left) => new(GlslFailure.LimitHit,
        $"the host's call has {left.TotalMilliseconds:0} ms left, too little for glslc (a policy's entry has 1 s in all): " +
        "precompile the shader and use Shader.FromSpirv", "");

    // The wall clock of one compilation: how long it has in all, since when, and whether the time
    // the host's call has left cut it.
    readonly record struct RunClock(TimeSpan Limit, long Since, bool ByCall)
    {
        public TimeSpan Left
        {
            get
            {
                var left = Limit - Stopwatch.GetElapsedTime(Since);
                return left > TimeSpan.Zero ? left : TimeSpan.Zero;
            }
        }
    }

    byte[] Run(string source, RunClock clock)
    {
        string includes = WriteHeaders();
        try
        {
            return Run(source, includes, clock);
        }
        finally
        {
            RemoveHeaders(includes);
        }
    }

    byte[] Run(string source, string includes, RunClock clock)
    {
        var start = new ProcessStartInfo(_setsid)
        {
            RedirectStandardInput = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            UseShellExecute = false,
        };
        // setsid execs prlimit in place (the child is no group leader), which execs glslc: the
        // child is glslc, the leader of a session of its own, whose leftovers die with its group.
        foreach (string arg in (string[])[
            "--wait", _prlimit, $"--as={AddressSpaceBytes}", $"--cpu={CpuSeconds}", "--core=0", "--",
            _glslc, "-O0", "-fshader-stage=frag", "--target-env=vulkan1.3", "-I", includes, "-o", "-", "-"])
            start.ArgumentList.Add(arg);
        // The compiler's words in one language, for the log and for the tests.
        start.Environment["LC_ALL"] = "C";
        Process process;
        try
        {
            process = Process.Start(start) ?? throw new GlslCompileException(GlslFailure.ToolMissing, $"{_setsid} did not start", "");
        }
        catch (Win32Exception ex)
        {
            throw new GlslCompileException(GlslFailure.ToolMissing,
                $"the GLSL helper needs util-linux's setsid ({_setsid}): {ex.Message}", "", ex);
        }
        using (process)
        {
            var output = Bounded(process.StandardOutput.BaseStream, ShaderAbi.MaxSpirvBytes + 1);
            var errors = Bounded(process.StandardError.BaseStream, MaxLogBytes);
            var input = Task.Run(() =>
            {
                try
                {
                    process.StandardInput.Write(source);
                    process.StandardInput.Close();
                }
                catch (IOException)
                {
                    // The compiler stopped before it read the whole source: its exit says why.
                }
            });
            // The wall clock bounds the exit and the pipes' ends alike: a child the compiler left
            // behind may hold them after it exited (CX18-2).
            bool finished = process.WaitForExit(clock.Left) && Task.WaitAll([output, errors, input], clock.Left);
            if (!finished)
            {
                KillSession(process);
                try
                {
                    // A holder outside the session (one that made a session of its own) keeps a
                    // pipe open: its read is left behind, and the compilation ends anyway.
                    Task.WaitAll([output, errors, input], clock.ByCall ? CallKillGrace : KillGrace);
                }
                catch (AggregateException)
                {
                    // A pipe failed as the session died: what was read is the log.
                }
                string said = errors.IsCompletedSuccessfully ? Log(errors.Result) : "";
                throw new GlslCompileException(GlslFailure.LimitHit, clock.ByCall
                    ? $"glslc ran past the {clock.Limit.TotalMilliseconds:0} ms the host's call had left (a policy's entry has 1 s in all) and was killed: precompile the shader and use Shader.FromSpirv"
                    : $"glslc ran past its {clock.Limit.TotalSeconds:0} seconds and was killed", said);
            }
            byte[] words = output.Result;
            string log = Log(errors.Result);
            int code = process.ExitCode;
            if (code is 126 or 127)
                throw log.Contains($"failed to execute {_prlimit}", StringComparison.Ordinal)
                    ? new GlslCompileException(GlslFailure.ToolMissing, $"the GLSL helper needs util-linux's prlimit ({_prlimit}): {log.Trim()}", log)
                    : new GlslCompileException(GlslFailure.ToolMissing, $"the GLSL helper needs shaderc's glslc ({_glslc}): {log.Trim()}", log);
            if (code > 128)
                throw new GlslCompileException(GlslFailure.LimitHit,
                    $"glslc stopped on signal {code - 128}: past its limits (address space {AddressSpaceBytes >> 20} MiB, CPU {CpuSeconds} s)", log);
            if ((code != 0 && log.Trim().Length == 0) || log.Contains("bad_alloc", StringComparison.Ordinal))
                throw new GlslCompileException(GlslFailure.LimitHit,
                    $"glslc stopped without a word: past its address space of {AddressSpaceBytes >> 20} MiB", log);
            if (code != 0) throw new GlslCompileException(GlslFailure.CompileError, $"the GLSL does not compile:\n{log.TrimEnd()}", log);
            if (words.Length > ShaderAbi.MaxSpirvBytes)
                throw new ShaderException($"the GLSL compiled to more than the contract's {ShaderAbi.MaxSpirvBytes} bytes (960 KiB)");
            return words;
        }
    }

    // Kills the compiler's session: its process group, which holds what it left behind after it
    // exited (the group outlives its leader while a member lives, so its id is not reused). Its
    // tree is walked (all of /proc, slow on a busy machine) only when there is no such group
    // (setsid forked, say) and the compiler still runs.
    static void KillSession(Process process)
    {
        try
        {
            if (!Posix.KillGroup(process.Id) && !process.HasExited) process.Kill(entireProcessTree: true);
            process.WaitForExit();
        }
        catch (InvalidOperationException)
        {
            // It has exited.
        }
    }

    // The first `max` bytes `stream` gives, read to its end (the rest dropped, so the child never
    // blocks on a full pipe).
    static Task<byte[]> Bounded(Stream stream, int max) => Task.Run(() =>
    {
        var kept = new MemoryStream();
        var buffer = new byte[16 * 1024];
        int read;
        while ((read = stream.Read(buffer)) > 0)
        {
            int room = max - (int)kept.Length;
            if (room > 0) kept.Write(buffer, 0, Math.Min(room, read));
        }
        return kept.ToArray();
    });

    // `bytes` as text, without a character the cut left half.
    static string Log(byte[] bytes) => Encoding.UTF8.GetString(bytes).TrimEnd('\uFFFD');

    // The headers the SDK ships, in a directory of the compilation's own (mode 0700), which the
    // caller removes: <dir>/koke/<kind>.glsl. A directory that cannot be made (the temporary
    // directory full, say) is this compilation's error alone (AU-9).
    string WriteHeaders()
    {
        string root = TempRoot ?? Path.GetTempPath();
        string? dir = null;
        try
        {
            dir = Posix.MakeTempDirectory(Path.Combine(root, "koke-glsl-"));
            string koke = Directory.CreateDirectory(Path.Combine(dir, "koke")).FullName;
            foreach (var kind in Enum.GetValues<ShaderKind>())
                File.WriteAllText(Path.Combine(koke, ShaderAbi.IncludeOf(kind)["koke/".Length..]), ShaderAbi.Header(kind));
            return dir;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            if (dir is not null) RemoveHeaders(dir);
            throw new GlslCompileException(GlslFailure.LimitHit, $"the GLSL helper could not write its headers under {root}: {e.Message}", "", e);
        }
    }

    static void RemoveHeaders(string dir)
    {
        try
        {
            Directory.Delete(dir, recursive: true);
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
        {
            // Left in the temporary directory, which its cleaner empties.
        }
    }
}

/// <summary>Why the GLSL helper made no shader.</summary>
public enum GlslFailure
{
    /// <summary>glslc (shaderc), prlimit or setsid (util-linux) is not installed.</summary>
    ToolMissing = 1,
    /// <summary>
    /// The compiler ran past its address space, CPU time or wall clock, or the time the host's
    /// call has left; or the helper could not write its headers (the temporary directory full).
    /// </summary>
    LimitHit = 2,
    /// <summary>The source does not compile: <see cref="GlslCompileException.Log"/> says why.</summary>
    CompileError = 3,
}

/// <summary>The GLSL helper made no shader: why, and the compiler's words (at most <see cref="GlslCompiler.MaxLogBytes"/>).</summary>
public sealed class GlslCompileException(GlslFailure failure, string message, string log, Exception? inner = null) : Exception(message, inner)
{
    /// <summary>Why.</summary>
    public GlslFailure Failure { get; } = failure;

    /// <summary>The compiler's words, cut to <see cref="GlslCompiler.MaxLogBytes"/> bytes.</summary>
    public string Log { get; } = log;
}
