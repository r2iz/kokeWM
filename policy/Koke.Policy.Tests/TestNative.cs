// SPDX-License-Identifier: GPL-3.0-or-later
using System.Diagnostics;
using System.Net.Sockets;
using System.Runtime.InteropServices;

// The policy host and its tests run on Linux only (descriptors, file modes, /proc).
[assembly: System.Runtime.Versioning.SupportedOSPlatform("linux")]

namespace Koke.Policy.Tests;

/// <summary>Descriptor calls the tests make themselves, independent of the host's own.</summary>
static class TestNative
{
    const int AF_UNIX = 1, SOCK_STREAM = 1, F_GETFD = 1, F_SETFD = 2, FD_CLOEXEC = 1, O_RDONLY = 0;

    [DllImport("libc", SetLastError = true)]
    static extern int socketpair(int domain, int type, int protocol, int[] sv);

    [DllImport("libc", SetLastError = true)]
    static extern int fcntl(int fd, int cmd, int arg);

    [DllImport("libc", SetLastError = true)]
    static extern int open(string path, int flags);

    [DllImport("libc", SetLastError = true)]
    static extern int close(int fd);

    [DllImport("libc", SetLastError = true)]
    static extern int kill(int pid, int signal);

    [DllImport("libc", SetLastError = true)]
    static extern int rename(string from, string to);

    [DllImport("libc", SetLastError = true)]
    static extern int pidfd_open(int pid, uint flags);

    [DllImport("libc", SetLastError = true)]
    static extern int pidfd_send_signal(int pidfd, int signal, IntPtr info, uint flags);

    const int ESRCH = 3, SIGKILL = 9;

    public const int SIGHUP = 1, SIGTERM = 15;

    /// <summary>Sends <paramref name="signal"/> to process <paramref name="pid"/> (one the test started).</summary>
    public static void Signal(int pid, int signal)
    {
        if (kill(pid, signal) < 0) throw new IOException($"kill {pid}: errno {Marshal.GetLastPInvokeError()}");
    }

    /// <summary>
    /// A pidfd of <paramref name="child"/>, a process the test started and has not seen end: it is
    /// opened, then .NET's record of the child's end is read (.NET makes it as it waits for the
    /// child), so that the pidfd is the child's, and no signal through it reaches a process that
    /// took the number after the child (CX5R).
    /// </summary>
    public static PidFd OpenPidFd(Process child)
    {
        int fd = pidfd_open(child.Id, 0);
        if (fd < 0) throw new IOException($"pidfd_open {child.Id}: errno {Marshal.GetLastPInvokeError()}");
        if (!child.HasExited) return new PidFd(fd, child.Id);
        close(fd);
        throw new InvalidOperationException($"process {child.Id} ended before the test held it");
    }

    /// <summary>A pidfd of a process the test started (<see cref="OpenPidFd"/>).</summary>
    public sealed class PidFd(int fd, int pid) : IDisposable
    {
        /// <summary>
        /// Sends <paramref name="signals"/> back to back: the first must reach the process, a later
        /// one may find it ended already.
        /// </summary>
        public void Signal(IReadOnlyList<int> signals)
        {
            for (int i = 0; i < signals.Count; i++)
            {
                if (pidfd_send_signal(fd, signals[i], IntPtr.Zero, 0) == 0) continue;
                int errno = Marshal.GetLastPInvokeError();
                if (i > 0 && errno == ESRCH) return;
                throw new IOException($"pidfd_send_signal {pid} {signals[i]}: errno {errno}");
            }
        }

        /// <summary>Kills the process, unless it ended already.</summary>
        public void Kill()
        {
            if (pidfd_send_signal(fd, SIGKILL, IntPtr.Zero, 0) == 0) return;
            int errno = Marshal.GetLastPInvokeError();
            if (errno != ESRCH) throw new IOException($"pidfd_send_signal {pid} {SIGKILL}: errno {errno}");
        }

        public void Dispose() => close(fd);
    }

    /// <summary>
    /// Whether process <paramref name="pid"/> ignores or blocks <paramref name="signal"/>, as a
    /// child does when its parent (the tests' runner) handed it down so (/proc's SigIgn, and
    /// SigBlk, which is its main thread's: the mask it started with, as .NET starts a child with
    /// the mask of the thread that started it).
    /// </summary>
    public static bool IgnoresOrBlocks(int pid, int signal)
    {
        ulong bit = 1UL << (signal - 1);
        return File.ReadLines($"/proc/{pid}/status")
            .Where(l => l.StartsWith("SigIgn:") || l.StartsWith("SigBlk:"))
            .Any(l => (Convert.ToUInt64(l[7..].Trim(), 16) & bit) != 0);
    }

    /// <summary>A connected pair of Unix stream sockets that a child process would inherit.</summary>
    public static (int, int) InheritablePair()
    {
        var sv = new int[2];
        if (socketpair(AF_UNIX, SOCK_STREAM, 0, sv) != 0) throw new SocketException(Marshal.GetLastPInvokeError());
        return (sv[0], sv[1]);
    }

    public static bool IsCloseOnExec(int fd)
    {
        int flags = fcntl(fd, F_GETFD, 0);
        if (flags < 0) throw new SocketException(Marshal.GetLastPInvokeError());
        return (flags & FD_CLOEXEC) != 0;
    }

    public static void SetCloseOnExec(int fd)
    {
        if (fcntl(fd, F_SETFD, FD_CLOEXEC) < 0) throw new SocketException(Marshal.GetLastPInvokeError());
    }

    public static void Close(int fd)
    {
        if (close(fd) < 0) throw new SocketException(Marshal.GetLastPInvokeError());
    }

    /// <summary>Renames <paramref name="from"/> over <paramref name="to"/> at once, whatever they are (links too).</summary>
    public static void Rename(string from, string to)
    {
        if (rename(from, to) < 0) throw new IOException($"rename {from} {to}: errno {Marshal.GetLastPInvokeError()}");
    }

    /// <summary>A descriptor that is open but no socket.</summary>
    public static int OpenDevNull()
    {
        int fd = open("/dev/null", O_RDONLY);
        if (fd < 0) throw new IOException($"open /dev/null: errno {Marshal.GetLastPInvokeError()}");
        return fd;
    }
}

/// <summary>
/// The tests that make inheritable descriptors run one at a time: a child process another test
/// starts meanwhile would inherit them and hold their connection open.
/// </summary>
[CollectionDefinition(Name)]
public sealed class InheritedDescriptors
{
    public const string Name = "inherited descriptors";
}
