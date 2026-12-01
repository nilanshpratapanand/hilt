using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Windows.Forms;

internal sealed class OverlayHost : Form
{
    internal readonly string Root;
    internal Preferences Pref;
    internal MediaWeather Providers;
    readonly List<DesktopBar> bars = new List<DesktopBar>();
    readonly NotifyIcon restoreIcon = new NotifyIcon();
    readonly Timer timer = new Timer();
    readonly Stopwatch clock = Stopwatch.StartNew();
    readonly Process parent;
    readonly int ownPid = System.Diagnostics.Process.GetCurrentProcess().Id;
    long nextConfig, nextSample, revealUntil;

    internal Telemetry.Stats Stats;
    internal string FocusTitle = "Hilt", FocusProcess = "Hilt";
    internal IntPtr FocusWindow;
    internal string Workspace = "1";
    internal static readonly System.Web.Script.Serialization.JavaScriptSerializer Json =
        new System.Web.Script.Serialization.JavaScriptSerializer();
    [DllImport("user32.dll")]
    static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int GetWindowText(IntPtr hwnd, System.Text.StringBuilder text, int length);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);
    [DllImport("user32.dll")]
    internal static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")]
    internal static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr info);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")]
    static extern bool ShowWindowAsync(IntPtr hwnd, int cmd);

    [STAThread]
    static int Main(string[] args)
    {
        if (args.Length != 2)
            return 2;
        using (var singleton = new System.Threading.Mutex(false, @"Local\Hilt.NativeOverlay"))
        {
            try
            {
                if (!singleton.WaitOne(0))
                    return 0;
            }
            catch (System.Threading.AbandonedMutexException)
            {
            }
            try
            {
                Telemetry.TrySetDpiAware();
                string errorLog = Path.Combine(args[0], "overlay-ui-error.txt");
                Application.SetUnhandledExceptionMode(UnhandledExceptionMode.CatchException);
                Application.ThreadException += delegate(object s, System.Threading.ThreadExceptionEventArgs ev)
                {
                    try { File.AppendAllText(errorLog, DateTime.Now + "\r\n" + ev.Exception + "\r\n\r\n"); } catch { }
                };
                Application.EnableVisualStyles();
                Application.SetCompatibleTextRenderingDefault(false);
                using (var host = new OverlayHost(args[0], Int32.Parse(args[1]))) Application.Run();
                TaskbarControl.Restore();
                return 0;
            }
            catch (Exception e)
            {
                TaskbarControl.Restore();
                File.WriteAllText(Path.Combine(args[0], "overlay-error.txt"), e.ToString());
                return 1;
            }
        }
    }
    OverlayHost(string root, int pid)
    {
        Root = root;
        Directory.CreateDirectory(root);
        Telemetry.ConfigPath = Path.Combine(root, "game-mode.txt");
        Telemetry.FontPath = Path.Combine(root, "GeistMono-Medium.ttf");
        Telemetry.LoadConfig(true);
        Pref = Preferences.Read(root);
        Text = "Hilt desktop controller";
        ShowInTaskbar = false;
        var handle = Handle;
        if (pid > 0)
        {
            parent = Process.GetProcessById(pid);
            parent.EnableRaisingEvents = true;
            parent.Exited += delegate
            {
                if (IsHandleCreated)
                    BeginInvoke((Action)Application.ExitThread);
            };
            if (parent.HasExited)
                throw new InvalidOperationException("Hilt closed during overlay startup.");
        }
        Providers = new MediaWeather(this);

        restoreIcon.Icon = SystemIcons.Application;
        restoreIcon.Text = "Show Hilt overlay";
        restoreIcon.MouseClick += delegate(object sender, MouseEventArgs e) {
            if (e.Button == MouseButtons.Left) ToggleVisibility();
        };
        TaskbarControl.Repair(root);
        if (!Pref.KeepWindowsTaskbar) TaskbarControl.Hide();
        BuildBars();
        AutoTile.Start();
        timer.Interval = 750;
        timer.Tick += delegate
        {
            Tick();
        };
        timer.Start();
        Microsoft.Win32.SystemEvents.DisplaySettingsChanged += DisplayChanged;
    }
    void DisplayChanged(object sender, EventArgs e)
    {
        if (IsHandleCreated)
            BeginInvoke((Action)BuildBars);
    }
    void BuildBars()
    {
        foreach (var b in bars)
            b.Dispose();
        bars.Clear();
        foreach (var screen in Screen.AllScreens)
        {
            var b = new DesktopBar(this, screen);
            bars.Add(b);
            if ((OverlayFlags() & 1) == 0 && clock.ElapsedMilliseconds >= revealUntil) b.Show();
        }
    }
    [DllImport("user32.dll")]
    static extern IntPtr SendMessage(IntPtr window, int message, IntPtr w, IntPtr l);
    internal int OverlayFlags()
    {
        return SendMessage(FindWindow("HiltOverlayController", null), 0x8008, IntPtr.Zero, IntPtr.Zero).ToInt32();
    }
    internal void ToggleVisibility()
    {
        SendMessage(FindWindow("HiltOverlayController", null), 0x8007, IntPtr.Zero, IntPtr.Zero);
    }
    internal void RefreshBars()
    {
        foreach (var b in bars)
            if (b.Visible)
                b.Invalidate();
    }
    internal void SettingsChanged()
    {
        Providers.ResetWeather();
        BuildBars();
        nextSample = 0;
    }
    void Tick()
    {
        long now = clock.ElapsedMilliseconds;
        if (now >= nextConfig)
        {
            Telemetry.LoadConfig(false);
            nextConfig = now + 5000;
        }
        int flags = OverlayFlags();
        restoreIcon.Visible = (flags & 4) != 0;
        bool desktop = now >= revealUntil && (flags & 1) == 0;
        foreach (var b in bars)
        {
            if (desktop && !b.Visible)
                b.Show();
            else if (!desktop && b.Visible)
                b.Hide();
        }
        if (desktop) Providers.RefreshMedia();
        if (now >= nextSample)
        {
            nextSample = now + (desktop ? Math.Max(2, Math.Min(30, Pref.SampleSeconds)) * 1000 : 1500);
            if (desktop)
            {
                Stats = Telemetry.Sample();
                Providers.Refresh();
                RefreshBars();
            }
        }
        if (desktop)
        {
            var h = GetForegroundWindow();
            int pid;
            GetWindowThreadProcessId(h, out pid);
            if (h != IntPtr.Zero && pid != ownPid)
            {
                var title = new System.Text.StringBuilder(300);
                GetWindowText(h, title, title.Capacity);
                if (h != FocusWindow || title.ToString() != FocusTitle)
                {
                    FocusWindow = h;
                    FocusTitle = title.ToString();
                    try
                    {
                        using (var p = Process.GetProcessById(pid)) FocusProcess = p.ProcessName;
                    }
                    catch
                    {
                        FocusProcess = "";
                    }
                    RefreshBars();
                }
            }
            if (AutoTile.Workspace != Workspace)
            {
                Workspace = AutoTile.Workspace;
                RefreshBars();
            }
        }
    }
    internal static void Keys(params byte[] keys)
    {
        foreach (byte key in keys)
            keybd_event(key, 0, 0, UIntPtr.Zero);
        for (int i = keys.Length - 1; i >= 0; i--)
            keybd_event(keys[i], 0, 2, UIntPtr.Zero);
    }
    internal static void Open(string path)
    {
        Process.Start(new ProcessStartInfo(path) { UseShellExecute = true });
    }
    internal void Tray()
    {
        revealUntil = clock.ElapsedMilliseconds + 4000;
        foreach (var b in bars)
            b.Hide();
        ShowWindowAsync(FindWindow("Shell_TrayWnd", null), 8);
        Keys(0x5B, 0x42);
    }
    internal void Action(int action)
    {
        switch (action)
        {
        case 1:
            Application.ExitThread();
            break;
        case 2:
            Panels.Stats(this);
            break;
        case 3:
            Panels.Launcher(this);
            break;
        case 4:
            Panels.Settings(this);
            break;

        case 7:
            Tick();
            break;
        case 6:
            Telemetry.LoadConfig(true);
            var nextPref = Preferences.Read(Root);
            bool weatherChanged = nextPref.Weather != Pref.Weather ||
                nextPref.WeatherCity != Pref.WeatherCity ||
                nextPref.Fahrenheit != Pref.Fahrenheit ||
                nextPref.EstimateWeatherByIP != Pref.EstimateWeatherByIP;
            Pref = nextPref;
            if (weatherChanged)
                Providers.ResetWeather();
            BuildBars();
            nextSample = 0;
            Tick();
            break;
        }
    }
    protected override void WndProc(ref Message m)
    {
        if (m.Msg == 0x8009)
        {
            var bar = bars.FirstOrDefault(b => Screen.FromControl(b).Primary) ?? bars.FirstOrDefault();
            if (bar == null) return;
            try
            {
                using (var image = new Bitmap(bar.Width, bar.Height))
                {
                    bar.DrawToBitmap(image, new Rectangle(Point.Empty, bar.Size));
                    image.Save(Path.Combine(Root, "desktop-preview.png"), System.Drawing.Imaging.ImageFormat.Png);
                }
                m.Result = new IntPtr(1);
            }
            catch (IOException) {}
            catch (System.Runtime.InteropServices.ExternalException) {}
            return;
        }
        if (m.Msg > 0x8000 && m.Msg <= 0x8007)
        {
            int id = m.Msg - 0x8000;
            BeginInvoke((Action)(() => Action(id)));
            return;
        }
        base.WndProc(ref m);
    }
    protected override void Dispose(bool disposing)
    {
        if (disposing)
        {
            Microsoft.Win32.SystemEvents.DisplaySettingsChanged -= DisplayChanged;
            restoreIcon.Dispose();
            timer.Dispose();
            AutoTile.Stop();
            Telemetry.Release();
            Providers.Dispose();
            foreach (var b in bars)
                b.Dispose();
            if (parent != null)
                parent.Dispose();
        }
        base.Dispose(disposing);
    }
}
