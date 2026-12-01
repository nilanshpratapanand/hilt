using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;

// Browsers often leave the Windows media session on an old tab, so the bar would show the wrong title.
// This reads the open browser window titles to find the video that is really on screen.
internal static class BrowserMedia
{
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr l);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder sb, int max);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);

    static readonly string[] Browsers = { "brave", "chrome", "msedge", "firefox", "zen", "opera", "vivaldi" };
    static readonly Dictionary<uint, string> names = new Dictionary<uint, string>();

    internal static bool IsBrowser(string appId)
    {
        string a = (appId ?? "").ToLowerInvariant();
        foreach (var b in Browsers) if (a.Contains(b)) return true;
        return false;
    }
    static string ProcName(uint pid)
    {
        string n;
        if (names.TryGetValue(pid, out n)) return n;
        try { n = Process.GetProcessById((int)pid).ProcessName.ToLowerInvariant(); } catch { n = ""; }
        if (names.Count > 200) names.Clear();
        names[pid] = n;
        return n;
    }
    // Returns the YouTube video title shown in a browser window when the media session's title is not
    // in any browser window title; null when the session's title is fine or nothing better is found.
    internal static string Better(string known)
    {
        string probe = (known ?? "").Trim();
        if (probe.Length > 24) probe = probe.Substring(0, 24);
        probe = probe.ToLowerInvariant();
        bool found = false;
        string video = null;
        EnumWindows(delegate(IntPtr h, IntPtr l)
        {
            if (!IsWindowVisible(h)) return true;
            var sb = new StringBuilder(256);
            if (GetWindowText(h, sb, 256) == 0) return true;
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            bool browser = false;
            string pn = ProcName(pid);
            foreach (var b in Browsers) if (pn.Contains(b)) { browser = true; break; }
            if (!browser) return true;
            string title = sb.ToString();
            if (probe.Length > 0 && title.ToLowerInvariant().Contains(probe)) found = true;
            int yt = title.IndexOf(" - YouTube", StringComparison.Ordinal);
            if (yt > 0 && video == null)
            {
                string v = title.Substring(0, yt);
                if (v.StartsWith("(")) { int c = v.IndexOf(") "); if (c > 0 && c < 6) v = v.Substring(c + 2); }
                video = v.Trim();
            }
            return true;
        }, IntPtr.Zero);
        return found ? null : video;
    }
}
