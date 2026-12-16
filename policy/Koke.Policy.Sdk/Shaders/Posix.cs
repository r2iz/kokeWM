// SPDX-License-Identifier: MIT
using System.Runtime.InteropServices;
using System.Text;

namespace Koke.Policy.Sdk.Shaders;

/// <summary>The two POSIX calls the GLSL helper makes that .NET has no API for.</summary>
static class Posix
{
    const int SIGKILL = 9;

    [DllImport("libc", SetLastError = true)]
    static extern int kill(int pid, int signal);

    [DllImport("libc", SetLastError = true)]
    static extern IntPtr mkdtemp(byte[] template);

    /// <summary>Kills every process of the process group <paramref name="pgid"/>; false when none is left.</summary>
    internal static bool KillGroup(int pgid) => pgid > 1 && kill(-pgid, SIGKILL) == 0;

    /// <summary>A new directory <paramref name="prefix"/> and six random characters, made atomically with mode 0700.</summary>
    /// <exception cref="IOException">It could not be made.</exception>
    internal static string MakeTempDirectory(string prefix)
    {
        byte[] template = Encoding.UTF8.GetBytes(prefix + "XXXXXX\0");
        if (mkdtemp(template) == IntPtr.Zero)
            throw new IOException($"mkdtemp {prefix}XXXXXX: {Marshal.GetPInvokeErrorMessage(Marshal.GetLastPInvokeError())}");
        return Encoding.UTF8.GetString(template, 0, template.Length - 1);
    }
}
