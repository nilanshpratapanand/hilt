using System;
using System.Collections.Generic;
using System.Diagnostics;

using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

internal static class Telemetry
{
    [StructLayout(LayoutKind.Sequential)]
    struct MEMORYSTATUSEX
    {
        public uint dwLength, dwMemoryLoad;
        public ulong ullTotalPhys, ullAvailPhys, ullTotalPageFile, ullAvailPageFile, ullTotalVirtual,
            ullAvailVirtual, ullAvailExtendedVirtual;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct SYSTEM_POWER_STATUS
    {
        public byte ACLineStatus, BatteryFlag, BatteryLifePercent, SystemStatusFlag;
        public uint BatteryLifeTime, BatteryFullLifeTime;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct NvUtil
    {
        public uint gpu, memory;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct NvMem
    {
        public ulong total, free, used;
    }
    [DllImport("kernel32.dll")]
    static extern bool GetSystemTimes(out ulong idle, out ulong kernel, out ulong user);
    [DllImport("kernel32.dll")]
    static extern bool GlobalMemoryStatusEx(ref MEMORYSTATUSEX m);
    [DllImport("kernel32.dll")]
    static extern bool GetSystemPowerStatus(out SYSTEM_POWER_STATUS s);

    [DllImport("nvml.dll")]
    static extern int nvmlInit_v2();
    [DllImport("nvml.dll")]
    static extern int nvmlShutdown();
    [DllImport("nvml.dll")]
    static extern int nvmlDeviceGetHandleByIndex_v2(uint i, out IntPtr dev);
    [DllImport("nvml.dll")]
    static extern int nvmlDeviceGetUtilizationRates(IntPtr dev, out NvUtil u);
    [DllImport("nvml.dll")]
    static extern int nvmlDeviceGetTemperature(IntPtr dev, int sensor, out uint t);
    [DllImport("nvml.dll")]
    static extern int nvmlDeviceGetMemoryInfo(IntPtr dev, out NvMem m);

    internal struct Stats
    {
        public int Cpu, CpuT, Gpu, GpuT, Ram, Bat;
        public float VramUsed, VramTotal;
        public bool HasBat, OnAc;
        public string Time;
    }

    [DllImport("user32.dll")]
    static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    internal static void TrySetDpiAware()
    {
        SetProcessDpiAwarenessContext(new IntPtr(-4));
    }
    internal static string ConfigPath, FontPath;
    internal static volatile bool AutoTileOn = true;

    static DateTime stamp, nextGpuProbe;
    static bool nvOk;
    static IntPtr nvDev;
    static ulong pIdle, pKernel, pUser;
    internal static void LoadConfig(bool first)
    {
        var time = File.GetLastWriteTimeUtc(ConfigPath);
        if (!first && time == stamp)
            return;
        stamp = time;
        AutoTileOn = true;
        if (File.Exists(ConfigPath))
            foreach (string line in File.ReadAllLines(ConfigPath))
            {
                var fields = line.Split('#') [0].Split(':');
                if (fields.Length == 2 &&
                    fields[0].Trim().Equals("autotile", StringComparison.OrdinalIgnoreCase))
                    AutoTileOn = !fields[1].Trim().Equals("off", StringComparison.OrdinalIgnoreCase);
            }
    }
    internal static void Release()
    {
        if (nvOk)
        {
            nvmlShutdown();
            nvOk = false;
        }
    }
    internal static string MemoryDetails()
    {
        var m = new MEMORYSTATUSEX();
        m.dwLength = (uint)Marshal.SizeOf(typeof(MEMORYSTATUSEX));
        if (!GlobalMemoryStatusEx(ref m))
            return "";
        return String.Format("{0:F1} / {1:F1} GiB · commit {2:F1} / {3:F1} GiB",
                             (m.ullTotalPhys - m.ullAvailPhys) / 1073741824d, m.ullTotalPhys / 1073741824d,
                             (m.ullTotalPageFile - m.ullAvailPageFile) / 1073741824d,
                             m.ullTotalPageFile / 1073741824d);
    }
    internal static Stats Sample()
    {
        var s = new Stats();
        s.CpuT = -1;
        s.GpuT = -1;
        s.Gpu = -1;
        s.Cpu = -1;
        s.Ram = -1;
        s.VramTotal = 0;
        try
        {
            ulong i, k, u;
            if (GetSystemTimes(out i, out k, out u))
            {
                ulong dI = i - pIdle, dT = (k - pKernel) + (u - pUser);
                if (dT > 0)
                    s.Cpu = (int)Math.Round(100.0 * (dT - dI) / dT);
                pIdle = i;
                pKernel = k;
                pUser = u;
            }
        }
        catch
        {
        }
        try
        {
            var m = new MEMORYSTATUSEX();
            m.dwLength = (uint)Marshal.SizeOf(typeof(MEMORYSTATUSEX));
            if (GlobalMemoryStatusEx(ref m))
                s.Ram = (int)m.dwMemoryLoad;
        }
        catch
        {
        }
        try
        {
            if (!nvOk && DateTime.UtcNow >= nextGpuProbe)
            {
                nextGpuProbe = DateTime.UtcNow.AddMinutes(2);
                nvOk = nvmlInit_v2() == 0 && nvmlDeviceGetHandleByIndex_v2(0, out nvDev) == 0;
                if (!nvOk)
                {
                    try
                    {
                        nvmlShutdown();
                    }
                    catch
                    {
                    }
                }
            }
            if (nvOk)
            {
                NvUtil nu;
                uint t;
                NvMem nm;
                if (nvmlDeviceGetUtilizationRates(nvDev, out nu) == 0)
                    s.Gpu = (int)nu.gpu;
                if (nvmlDeviceGetTemperature(nvDev, 0, out t) == 0)
                    s.GpuT = (int)t;
                if (nvmlDeviceGetMemoryInfo(nvDev, out nm) == 0)
                {
                    s.VramUsed = nm.used / 1073741824f;
                    s.VramTotal = nm.total / 1073741824f;
                }
            }
        }
        catch
        {
        }
        try
        {
            SYSTEM_POWER_STATUS ps;
            if (GetSystemPowerStatus(out ps) && (ps.BatteryFlag & 128) == 0 && ps.BatteryLifePercent <= 100)
            {
                s.HasBat = true;
                s.Bat = ps.BatteryLifePercent;
                s.OnAc = ps.ACLineStatus == 1;
            }
        }
        catch
        {
        }
        s.Time = DateTime.Now.ToString("h:mm tt", System.Globalization.CultureInfo.InvariantCulture);
        return s;
    }
}
// Dwindle autotiler for GlazeWM (Hyprland / i3-autotiling style).
// Subscribes to GlazeWM's IPC (ws://127.0.0.1:6123). Whenever focus moves or a window is
// managed, it looks at the focused tiling window and sets the split direction from its
// shape: wider than tall -> horizontal (next window goes to the right), otherwise vertical
// (next window goes below). Each new window therefore splits the last one, alternating,
// instead of piling up as more and more columns. Blocks on the socket, so it costs nothing idle.
public static class AutoTile
{
    static Thread th;
    static volatile bool stop;
    static System.Net.WebSockets.ClientWebSocket cur;
    public static string LastInfo = "";
    internal static volatile string Workspace = " ";
    internal static string Quoted(string name)
    {
        return "\"" + name.Replace("\\", "\\\\").Replace("\"", "\\\"") + "\"";
    }
    internal static void Command(string cmd)
    {
        System.Threading.Tasks.Task.Run(delegate {
            try
            {
                using (var socket = new System.Net.WebSockets.ClientWebSocket())
                {
                    using (var timeout = new CancellationTokenSource(1500))
                        socket.ConnectAsync(new Uri("ws://127.0.0.1:6123"), timeout.Token)
                            .GetAwaiter()
                            .GetResult();
                    Send(socket, "command " + cmd);
                }
            }
            catch
            {
            }
        });
    }
    static void ReadWorkspace(string message)
    {
        var data = OverlayHost.Json.Deserialize<Dictionary<string, object>>(message);
        var body = data["data"] as Dictionary<string, object>;
        if (body == null || !body.ContainsKey("workspaces"))
            return;
        foreach (Dictionary<string, object> w in (System.Collections.ArrayList)body["workspaces"])
        {
            if (Object.Equals(w["hasFocus"], true))
            {
                Workspace = Convert.ToString(w["name"]);
                return;
            }
        }
    }
    [DllImport("user32.dll")]
    static extern short GetAsyncKeyState(int vk);
    static long lastDownTick;
    // True while the left button is held (drag/resize in progress) and for 800 ms after release.
    // Re-splitting the layout mid-drag is what made manual resizing jump around.
    static bool MouseBusy()
    {
        if ((GetAsyncKeyState(0x01) & 0x8000) != 0)
        {
            lastDownTick = Environment.TickCount;
            return true;
        }
        return lastDownTick != 0 && unchecked(Environment.TickCount - lastDownTick) < 800;
    }
    static readonly System.Text.RegularExpressions.Regex RxSize =
        new System.Text.RegularExpressions.Regex("\"width\":(\\d+),\"height\":(\\d+)");
    static readonly System.Text.RegularExpressions.Regex RxState =
        new System.Text.RegularExpressions.Regex("\"state\":\\{\"type\":\"(\\w+)\"");

    public static void Start()
    {
        if (th != null)
            return;
        stop = false;
        th = new Thread(Loop);
        th.IsBackground = true;
        th.Name = "autotile";
        th.Start();
    }
    public static void Stop()
    {
        stop = true;
        try
        {
            if (cur != null)
                cur.Abort();
        }
        catch
        {
        }
    }

    static void Loop()
    {
        while (!stop)
        {
            try
            {
                Session();
            }
            catch (Exception e)
            {
                LastInfo = e.GetType().Name + ": " + e.Message;
            }
            Thread.Sleep(3000); // GlazeWM not up (or restarted): retry every 3s
        }
    }

    static void Send(System.Net.WebSockets.ClientWebSocket ws, string text)
    {
        byte[] b = Encoding.UTF8.GetBytes(text);
        if (!ws.SendAsync(new ArraySegment<byte>(b), System.Net.WebSockets.WebSocketMessageType.Text, true,
                          CancellationToken.None)
                 .Wait(2000))
            throw new TimeoutException("send");
    }
    static string Recv(System.Net.WebSockets.ClientWebSocket ws, byte[] buf)
    {
        var ms = new MemoryStream();
        while (true)
        {
            var r = ws.ReceiveAsync(new ArraySegment<byte>(buf), CancellationToken.None).Result;
            if (r.MessageType == System.Net.WebSockets.WebSocketMessageType.Close)
                return null;
            ms.Write(buf, 0, r.Count);
            if (r.EndOfMessage)
                break;
        }
        return Encoding.UTF8.GetString(ms.ToArray());
    }

    static void Session()
    {
        using (var ws = new System.Net.WebSockets.ClientWebSocket())
        {
            cur = ws;
            if (!ws.ConnectAsync(new Uri("ws://127.0.0.1:6123"), CancellationToken.None).Wait(3000))
                throw new TimeoutException("connect");
            Send(ws, "sub --events focus_changed window_managed");
            Send(ws, "query workspaces");
            LastInfo = "connected";
            byte[] buf = new byte[65536];
            while (!stop)
            {
                string msg = Recv(ws, buf);
                if (msg == null)
                    return;
                if (msg.Contains("\"clientMessage\":\"query workspaces\""))
                {
                    ReadWorkspace(msg);
                    continue;
                }
                if (msg.IndexOf("\"clientMessage\":\"query focused\"", StringComparison.Ordinal) >= 0)
                {
                    Apply(ws, msg);
                    continue;
                }
                if (msg.IndexOf("\"messageType\":\"client_response\"", StringComparison.Ordinal) >= 0)
                    continue; // ack of sub / our own commands
                Send(ws, "query workspaces");
                if (!Telemetry.AutoTileOn)
                    continue; // an event: look at what is focused
                if (MouseBusy())
                    continue; // user is dragging/resizing: hands off
                Thread.Sleep(
                    90); // GlazeWM raises the event before it has resized the new window; let the layout settle
                Send(ws, "query focused");
            }
        }
    }

    static void Apply(System.Net.WebSockets.ClientWebSocket ws, string msg)
    {
        if (!Telemetry.AutoTileOn || MouseBusy())
            return;
        var st = RxState.Match(msg);
        if (!st.Success || st.Groups[1].Value != "tiling")
            return; // floating / fullscreen / minimized windows: leave alone
        var sz = RxSize.Match(msg);
        if (!sz.Success)
            return;
        int w = int.Parse(sz.Groups[1].Value), h = int.Parse(sz.Groups[2].Value);
        string dir = w > h ? "horizontal" : "vertical";
        Send(ws, "command set-tiling-direction " + dir);
        LastInfo = "last " + w + "x" + h + " -> " + dir;
    }
}
