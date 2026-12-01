using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Forms;

// Hides the real Windows taskbar while the Hilt bar is running and always puts it back.
// A marker file keeps the original auto-hide state, so a crash is repaired on the next start.
internal static class TaskbarControl
{
    [StructLayout(LayoutKind.Sequential)]
    struct APPBARDATA
    {
        public int cbSize;
        public IntPtr hWnd;
        public uint uCallbackMessage;
        public uint uEdge;
        public int left, top, right, bottom;
        public IntPtr lParam;
    }
    [DllImport("shell32.dll")] static extern UIntPtr SHAppBarMessage(uint msg, ref APPBARDATA data);
    [DllImport("user32.dll")] static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")] static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);

    const uint ABM_GETSTATE = 4, ABM_SETSTATE = 10;
    static string marker;
    static bool active;
    static Timer guard;

    static int GetState()
    {
        var d = new APPBARDATA { cbSize = Marshal.SizeOf(typeof(APPBARDATA)) };
        return (int)SHAppBarMessage(ABM_GETSTATE, ref d);
    }
    static void SetState(int state)
    {
        var d = new APPBARDATA { cbSize = Marshal.SizeOf(typeof(APPBARDATA)), hWnd = FindWindow("Shell_TrayWnd", null), lParam = (IntPtr)state };
        SHAppBarMessage(ABM_SETSTATE, ref d);
    }
    static void Show(int cmd)
    {
        ShowWindow(FindWindow("Shell_TrayWnd", null), cmd);
        for (IntPtr w = FindWindowEx(IntPtr.Zero, IntPtr.Zero, "Shell_SecondaryTrayWnd", null); w != IntPtr.Zero;
             w = FindWindowEx(IntPtr.Zero, w, "Shell_SecondaryTrayWnd", null))
            ShowWindow(w, cmd);
    }

    [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
    [DllImport("user32.dll")] static extern bool SystemParametersInfo(uint action, uint param, ref RECT rc, uint ini);
    static RECT original;
    static bool haveOriginal;
    // Moves the usable desktop area below/above the bar so maximised windows stop at it. Windows keeps its own strip
    // for the hidden taskbar, so the work area is set directly (SPI_SETWORKAREA) and put back on exit.
    internal static bool Reserve(IntPtr h, bool bottom, System.Drawing.Rectangle bar, System.Drawing.Rectangle screen)
    {
        return false; // Windows ignores a manual work area while its taskbar strip exists; the bar fills that strip instead.
        #pragma warning disable 0162
        if (screen != Screen.PrimaryScreen.Bounds) return false;
        if (!haveOriginal)
        {
            var wa = Screen.PrimaryScreen.WorkingArea;
            original = new RECT { L = wa.Left, T = wa.Top, R = wa.Right, B = wa.Bottom };
            haveOriginal = true;
            try { File.AppendAllText(marker, "\r\n" + wa.Left + "," + wa.Top + "," + wa.Right + "," + wa.Bottom); } catch { }
        }
        int thick = bar.Height + (bottom ? screen.Bottom - bar.Bottom : bar.Top - screen.Top);
        var rc = new RECT { L = screen.Left, R = screen.Right,
                            T = bottom ? screen.Top : screen.Top + thick, B = bottom ? screen.Bottom - thick : screen.Bottom };
        return SystemParametersInfo(0x2F, 0, ref rc, 2);
    }
    internal static void Unreserve(IntPtr h)
    {
        if (!haveOriginal) return;
        var rc = original;
        SystemParametersInfo(0x2F, 0, ref rc, 2);
    }

    // Call once at startup, before the bars are shown.
    internal static void Repair(string root)
    {
        marker = Path.Combine(root, "taskbar-restore.txt");
        try
        {
            if (File.Exists(marker))
            {
                var lines = File.ReadAllText(marker).Split(new[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries);
                int prev;
                if (lines.Length > 0 && Int32.TryParse(lines[0].Trim(), out prev)) SetState(prev & 1);
                if (lines.Length > 1)
                {
                    var q = lines[1].Split(',');
                    int a, b, c, d2;
                    if (q.Length == 4 && Int32.TryParse(q[0], out a) && Int32.TryParse(q[1], out b) && Int32.TryParse(q[2], out c) && Int32.TryParse(q[3], out d2))
                    {
                        var rc = new RECT { L = a, T = b, R = c, B = d2 };
                        SystemParametersInfo(0x2F, 0, ref rc, 2);
                    }
                }
                Show(5);
                File.Delete(marker);
            }
        }
        catch { }
    }
    internal static void Hide()
    {
        if (active) return;
        try
        {
            int prev = GetState() & 1;
            File.WriteAllText(marker, prev.ToString());
            active = true;
            SetState(1);          // auto-hide, so the shell stops reserving space
            Show(0);              // and take it off the screen
            // Explorer can bring it back (restart, display change); look again now and then.
            guard = new Timer { Interval = 4000 };
            guard.Tick += delegate { if (active) Show(0); };
            guard.Start();
        }
        catch { active = false; }
    }
    internal static void Restore()
    {
        if (!active) return;
        active = false;
        try
        {
            if (guard != null) guard.Stop();
            int prev = 0;
            try { Int32.TryParse(File.ReadAllText(marker).Split(new[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries)[0].Trim(), out prev); } catch { }
            Unreserve(IntPtr.Zero);
            SetState(prev & 1);
            Show(5);
            if (File.Exists(marker)) File.Delete(marker);
        }
        catch { }
    }
}
