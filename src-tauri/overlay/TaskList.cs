using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

internal sealed class TaskWin
{
    internal IntPtr Hwnd;
    internal string Title = "";
    internal string Path = "";
    internal string Key = "";
    internal bool Flash;
    internal long Seen;
    internal Bitmap WinIcon;
}

internal sealed class TaskGroup
{
    internal string Key = "", Path = "";
    internal Bitmap Icon;
    internal PinnedApp Pin;
    internal List<TaskWin> Wins = new List<TaskWin>();
    internal bool Flash;
    internal bool Active;
}

// The window list behind the taskbar buttons. It listens to the same shell events Explorer's taskbar uses
// (no polling), keeps a short list of windows and groups them by app.
internal static class TaskList
{
    internal static event Action Changed;
    internal static string Root = "";
    static readonly List<TaskWin> wins = new List<TaskWin>();
    static readonly Dictionary<string, Bitmap> exeIcons = new Dictionary<string, Bitmap>(StringComparer.OrdinalIgnoreCase);
    static readonly Dictionary<uint, string> pidPaths = new Dictionary<uint, string>();
    static readonly List<string> order = new List<string>();
    static HookWindow hook;
    static uint shellMsg;
    static IntPtr foreground;
    static long stamp;
    static uint ownPid;
    static Timer debounce;
    static bool full, dirty;
    static bool started;

    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsWindow(IntPtr h);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongW")] static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint flags);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder sb, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder sb, int n);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] static extern void SwitchToThisWindow(IntPtr h, bool alt);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool RegisterShellHookWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool DeregisterShellHookWindow(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern uint RegisterWindowMessage(string s);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll", EntryPoint = "GetClassLongPtrW")] static extern IntPtr GetClassLongPtr(IntPtr h, int i);
    [DllImport("user32.dll")] static extern bool DestroyIcon(IntPtr h);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int attr, out int value, int size);
    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, uint pid);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool QueryFullProcessImageName(IntPtr p, int flags, StringBuilder sb, ref int size);

    sealed class HookWindow : NativeWindow
    {
        internal HookWindow()
        {
            var cp = new CreateParams { Caption = "HiltTaskHook", Style = unchecked((int)0x80000000), ExStyle = 0x80 };
            CreateHandle(cp);
        }
        protected override void WndProc(ref Message m)
        {
            if (m.Msg == (int)shellMsg && shellMsg != 0)
                OnShell(m.WParam.ToInt32(), m.LParam);
            base.WndProc(ref m);
        }
    }

    internal static void Start()
    {
        if (started)
            return;
        started = true;
        ownPid = (uint)Process.GetCurrentProcess().Id;
        LoadOrder();
        debounce = new Timer { Interval = 40 };
        debounce.Tick += delegate
        {
            debounce.Stop();
            if (full) Sync();
            full = false;
            if (dirty && Changed != null) Changed();
            dirty = false;
        };
        try
        {
            shellMsg = RegisterWindowMessage("SHELLHOOK");
            hook = new HookWindow();
            RegisterShellHookWindow(hook.Handle);
        }
        catch
        {
        }
        foreground = Top(GetForegroundWindow());
        Sync();
        if (Changed != null) Changed();
    }
    internal static void Stop()
    {
        try
        {
            if (hook != null)
            {
                DeregisterShellHookWindow(hook.Handle);
                hook.DestroyHandle();
            }
        }
        catch
        {
        }
        hook = null;
        started = false;
    }
    static IntPtr Top(IntPtr h)
    {
        return h == IntPtr.Zero ? h : GetAncestor(h, 3);
    }
    static void OnShell(int code, IntPtr h)
    {
        switch (code)
        {
        case 1:
        case 2:
        case 0x0D:
        case 0x10:
            full = true;
            dirty = true;
            break;
        case 4:
        case 0x8004:
            foreground = Top(h);
            var w = Find(foreground);
            if (w != null)
            {
                w.Seen = ++stamp;
                w.Flash = false;
            }
            full = true;
            dirty = true;
            break;
        case 6:
            var r = Find(h);
            if (r != null)
            {
                string t = Title(h);
                if (t != r.Title)
                {
                    r.Title = t;
                    dirty = true;
                }
            }
            else
                full = true;
            break;
        case 0x8006:
            var f = Find(h);
            if (f != null && h != foreground && !f.Flash)
            {
                f.Flash = true;
                dirty = true;
            }
            break;
        }
        if (dirty || full)
        {
            debounce.Stop();
            debounce.Start();
        }
    }
    static TaskWin Find(IntPtr h)
    {
        for (int i = 0; i < wins.Count; i++)
            if (wins[i].Hwnd == h)
                return wins[i];
        return null;
    }
    static string Title(IntPtr h)
    {
        var sb = new StringBuilder(256);
        GetWindowText(h, sb, 256);
        return sb.ToString();
    }
    static string ClassOf(IntPtr h)
    {
        var sb = new StringBuilder(64);
        GetClassName(h, sb, 64);
        return sb.ToString();
    }
    static bool Eligible(IntPtr h, out uint pid)
    {
        pid = 0;
        if (!IsWindowVisible(h))
            return false;
        int ex = GetWindowLong(h, -20);
        bool app = (ex & 0x40000) != 0;
        if ((ex & 0x80) != 0 && !app)
            return false;
        if ((ex & 0x08000000) != 0 && !app)
            return false;
        if (GetWindow(h, 4) != IntPtr.Zero && !app)
            return false;
        int cloaked;
        if (DwmGetWindowAttribute(h, 14, out cloaked, 4) == 0 && cloaked != 0)
            return false;
        GetWindowThreadProcessId(h, out pid);
        if (pid == ownPid)
            return false;
        string cls = ClassOf(h);
        if (cls == "Progman" || cls == "WorkerW" || cls == "Shell_TrayWnd" || cls == "Shell_SecondaryTrayWnd")
            return false;
        return Title(h).Length > 0;
    }
    static string PathOf(uint pid)
    {
        string p;
        if (pidPaths.TryGetValue(pid, out p))
            return p;
        p = "";
        IntPtr hp = OpenProcess(0x1000, false, pid);
        if (hp != IntPtr.Zero)
        {
            var sb = new StringBuilder(520);
            int n = sb.Capacity;
            if (QueryFullProcessImageName(hp, 0, sb, ref n))
                p = sb.ToString();
            CloseHandle(hp);
        }
        pidPaths[pid] = p;
        return p;
    }
    static void Sync()
    {
        var seen = new List<IntPtr>();
        var pids = new HashSet<uint>();
        EnumWindows(delegate(IntPtr h, IntPtr l)
        {
            uint pid;
            if (Eligible(h, out pid))
            {
                seen.Add(h);
                pids.Add(pid);
            }
            return true;
        }, IntPtr.Zero);
        bool changed = false;
        for (int i = wins.Count - 1; i >= 0; i--)
            if (!seen.Contains(wins[i].Hwnd))
            {
                if (wins[i].WinIcon != null) wins[i].WinIcon.Dispose();
                wins.RemoveAt(i);
                changed = true;
            }
        // EnumWindows lists top to bottom; keep first-seen order for stable buttons.
        foreach (var h in seen.AsEnumerable().Reverse())
        {
            var w = Find(h);
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            if (w == null)
            {
                w = new TaskWin { Hwnd = h, Path = PathOf(pid), Seen = ++stamp };
                string name = System.IO.Path.GetFileNameWithoutExtension(w.Path).ToLowerInvariant();
                w.Key = name == "applicationframehost" || name.Length == 0 ? "win:" + h.ToInt64().ToString("x") : name;
                wins.Add(w);
                changed = true;
            }
            string t = Title(h);
            if (t != w.Title)
            {
                w.Title = t;
                changed = true;
            }
        }
        foreach (var k in pidPaths.Keys.Where(k => !pids.Contains(k)).ToList())
            pidPaths.Remove(k);
        if (changed)
            dirty = true;
    }
    static Bitmap Shrink(Icon icon)
    {
        var bmp = new Bitmap(32, 32);
        using (var g = Graphics.FromImage(bmp))
        {
            g.InterpolationMode = InterpolationMode.HighQualityBicubic;
            g.DrawIcon(icon, new Rectangle(0, 0, 32, 32));
        }
        return bmp;
    }
    static Bitmap IconFor(TaskWin w)
    {
        if (w.Key.StartsWith("win:"))
        {
            if (w.WinIcon != null)
                return w.WinIcon;
            IntPtr res;
            IntPtr ic = IntPtr.Zero;
            foreach (int kind in new[] { 1, 2, 0 })
            {
                if (SendMessageTimeout(w.Hwnd, 0x7F, new IntPtr(kind), IntPtr.Zero, 2, 80, out res) != IntPtr.Zero && res != IntPtr.Zero)
                {
                    ic = res;
                    break;
                }
            }
            if (ic == IntPtr.Zero)
                ic = GetClassLongPtr(w.Hwnd, -14);
            if (ic != IntPtr.Zero)
                try
                {
                    using (var icon = Icon.FromHandle(ic)) w.WinIcon = Shrink(icon);
                }
                catch
                {
                }
            return w.WinIcon;
        }
        Bitmap bmp;
        if (exeIcons.TryGetValue(w.Path, out bmp))
            return bmp;
        try
        {
            using (var icon = Icon.ExtractAssociatedIcon(w.Path))
                bmp = icon == null ? null : Shrink(icon);
        }
        catch
        {
            bmp = null;
        }
        exeIcons[w.Path] = bmp;
        return bmp;
    }
    static void LoadOrder()
    {
        try
        {
            string f = System.IO.Path.Combine(Root, "taskorder.txt");
            if (File.Exists(f))
                order.AddRange(File.ReadAllLines(f).Where(s => s.Length > 0));
        }
        catch
        {
        }
    }
    static void SaveOrder()
    {
        try
        {
            File.WriteAllLines(System.IO.Path.Combine(Root, "taskorder.txt"), order.ToArray());
        }
        catch
        {
        }
    }
    /// Pinned apps first (matched to their running windows), then every other running app.
    internal static List<TaskGroup> Groups(List<PinnedApp> pins)
    {
        var list = new List<TaskGroup>();
        var map = new Dictionary<string, TaskGroup>();
        foreach (var pin in pins)
        {
            string key = pin.Exe.Length > 0 ? pin.Exe.ToLowerInvariant() : "pin:" + pin.Link.ToLowerInvariant();
            if (map.ContainsKey(key))
                continue;
            var g = new TaskGroup { Key = key, Path = pin.Link, Pin = pin, Icon = pin.Icon };
            map[key] = g;
            list.Add(g);
        }
        foreach (var w in wins)
        {
            TaskGroup g;
            if (!map.TryGetValue(w.Key, out g))
            {
                g = new TaskGroup { Key = w.Key, Path = w.Path };
                map[w.Key] = g;
                list.Add(g);
            }
            g.Wins.Add(w);
            if (g.Icon == null)
                g.Icon = IconFor(w);
            if (w.Flash) g.Flash = true;
            if (Top(w.Hwnd) == foreground) g.Active = true;
        }
        list = list.Where(g => g.Icon != null).ToList();
        bool added = false;
        foreach (var g in list)
            if (!order.Contains(g.Key))
            {
                order.Add(g.Key);
                added = true;
            }
        if (added)
            SaveOrder();
        return list.OrderBy(g => order.IndexOf(g.Key)).ToList();
    }
    internal static void Move(string key, string before)
    {
        order.Remove(key);
        int i = before == null ? order.Count : order.IndexOf(before);
        order.Insert(i < 0 ? order.Count : i, key);
        SaveOrder();
    }
    internal static bool IsForeground(TaskWin w)
    {
        return Top(GetForegroundWindow()) == w.Hwnd;
    }
    internal static void Activate(TaskWin w)
    {
        if (!IsWindow(w.Hwnd))
            return;
        if (IsIconic(w.Hwnd))
            ShowWindow(w.Hwnd, 9);
        SwitchToThisWindow(w.Hwnd, true);
        SetForegroundWindow(w.Hwnd);
        w.Flash = false;
    }
    internal static void Toggle(TaskWin w)
    {
        if (IsForeground(w) && !IsIconic(w.Hwnd))
            ShowWindow(w.Hwnd, 6);
        else
            Activate(w);
    }
    /// Click on a button: switch, minimise the active window, or cycle through several windows of one app.
    internal static void Click(TaskGroup g)
    {
        if (g.Wins.Count == 0)
        {
            PinnedApps.Launch(g.Pin != null ? g.Pin.Link : g.Path);
            return;
        }
        if (g.Wins.Count == 1)
        {
            Toggle(g.Wins[0]);
            return;
        }
        var byUse = g.Wins.OrderByDescending(w => w.Seen).ToList();
        int active = byUse.FindIndex(w => IsForeground(w));
        if (active < 0)
            Activate(byUse[0]);
        else
            Activate(byUse[(active + 1) % byUse.Count]);
    }
    internal static void Close(TaskWin w)
    {
        PostMessage(w.Hwnd, 0x10, IntPtr.Zero, IntPtr.Zero);
    }
    internal static void Command(TaskWin w, int sc)
    {
        if (sc == 0xF120 && IsIconic(w.Hwnd))
            ShowWindow(w.Hwnd, 9);
        else
            PostMessage(w.Hwnd, 0x112, new IntPtr(sc), IntPtr.Zero);
    }
    internal static void ShowDesktop()
    {
        OverlayHost.Keys(0x5B, 0x44);
    }
}
