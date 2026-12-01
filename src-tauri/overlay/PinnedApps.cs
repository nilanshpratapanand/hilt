using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Windows.Forms;

internal sealed class PinnedApp
{
    internal string Name, Link, Exe;
    internal Bitmap Icon;
    internal bool Extra;
}

// The apps pinned to the Windows taskbar are shortcuts in one folder. Read them, keep them in sync with
// that folder, and add the user's own extra apps.
internal static class PinnedApps
{
    internal static readonly string Folder = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
        @"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    static readonly Dictionary<string, Bitmap> icons = new Dictionary<string, Bitmap>(StringComparer.OrdinalIgnoreCase);
    static FileSystemWatcher watcher;
    static Timer debounce;
    internal static event Action Changed;

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    static extern uint ExtractIconEx(string file, int index, IntPtr[] large, IntPtr[] small, uint count);
    [DllImport("user32.dll")]
    static extern bool DestroyIcon(IntPtr icon);

    internal static void Watch()
    {
        if (watcher != null || !Directory.Exists(Folder))
            return;
        try
        {
            debounce = new Timer { Interval = 600 };
            debounce.Tick += delegate
            {
                debounce.Stop();
                lock (icons) icons.Clear();
                if (Changed != null) Changed();
            };
            watcher = new FileSystemWatcher(Folder) { NotifyFilter = NotifyFilters.FileName | NotifyFilters.LastWrite | NotifyFilters.CreationTime };
            FileSystemEventHandler h = (s, e) => Poke();
            watcher.Created += h;
            watcher.Deleted += h;
            watcher.Changed += h;
            watcher.Renamed += (s, e) => Poke();
            watcher.EnableRaisingEvents = true;
        }
        catch
        {
        }
    }
    static void Poke()
    {
        // FileSystemWatcher raises on a pool thread; the timer must be touched on the UI thread.
        var form = Application.OpenForms.Cast<Form>().FirstOrDefault(f => f.IsHandleCreated);
        if (form != null)
            form.BeginInvoke((Action)(() => { debounce.Stop(); debounce.Start(); }));
    }
    static string Resolve(string link, out string args, out string iconLocation)
    {
        args = "";
        iconLocation = "";
        try
        {
            var shell = Type.GetTypeFromProgID("WScript.Shell");
            object sh = Activator.CreateInstance(shell);
            object sc = shell.InvokeMember("CreateShortcut", System.Reflection.BindingFlags.InvokeMethod, null, sh, new object[] { link });
            var t = sc.GetType();
            string target = (string)t.InvokeMember("TargetPath", System.Reflection.BindingFlags.GetProperty, null, sc, null);
            args = (string)t.InvokeMember("Arguments", System.Reflection.BindingFlags.GetProperty, null, sc, null);
            iconLocation = (string)t.InvokeMember("IconLocation", System.Reflection.BindingFlags.GetProperty, null, sc, null);
            Marshal.ReleaseComObject(sc);
            Marshal.ReleaseComObject(sh);
            return target ?? "";
        }
        catch
        {
            return "";
        }
    }
    static Bitmap Shrink(Icon icon)
    {
        var bmp = new Bitmap(32, 32);
        using (var g = Graphics.FromImage(bmp))
        {
            g.InterpolationMode = InterpolationMode.HighQualityBicubic;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.DrawIcon(icon, new Rectangle(0, 0, 32, 32));
        }
        return bmp;
    }
    static Bitmap LoadIcon(string link, string target, string iconLocation)
    {
        try
        {
            if (!String.IsNullOrWhiteSpace(iconLocation))
            {
                string file = Environment.ExpandEnvironmentVariables(iconLocation);
                int index = 0;
                int comma = file.LastIndexOf(',');
                if (comma > 0 && int.TryParse(file.Substring(comma + 1), out index))
                    file = file.Substring(0, comma);
                file = file.Trim('"');
                if (File.Exists(file))
                {
                    var large = new IntPtr[1];
                    if (ExtractIconEx(file, index, large, null, 1) > 0 && large[0] != IntPtr.Zero)
                    {
                        try
                        {
                            using (var icon = Icon.FromHandle(large[0])) return Shrink(icon);
                        }
                        finally
                        {
                            DestroyIcon(large[0]);
                        }
                    }
                }
            }
            string source = !String.IsNullOrEmpty(target) && File.Exists(target) ? target : link;
            using (var icon = Icon.ExtractAssociatedIcon(source))
                return icon == null ? null : Shrink(icon);
        }
        catch
        {
            return null;
        }
    }
    static PinnedApp Read(string path, bool extra)
    {
        string args = "", iconLocation = "", target = path;
        if (path.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase))
            target = Resolve(path, out args, out iconLocation);
        Bitmap bmp;
        lock (icons)
        {
            if (!icons.TryGetValue(path, out bmp))
            {
                bmp = LoadIcon(path, target, iconLocation);
                icons[path] = bmp;
            }
        }
        return new PinnedApp
        {
            Name = Path.GetFileNameWithoutExtension(path),
            Link = path,
            Exe = target.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) ? Path.GetFileNameWithoutExtension(target) : "",
            Icon = bmp,
            Extra = extra
        };
    }
    /// Apps for the bar: Windows taskbar pins (if syncing), then the user's extras, minus hidden ones.
    internal static List<PinnedApp> Load(Preferences p)
    {
        var apps = new List<PinnedApp>();
        try
        {
            if (p.SyncTaskbar && Directory.Exists(Folder))
                foreach (var f in new DirectoryInfo(Folder).GetFiles("*.lnk").OrderBy(x => x.CreationTimeUtc))
                    apps.Add(Read(f.FullName, false));
            foreach (var extra in p.ExtraApps)
                if (File.Exists(extra) && !apps.Any(a => string.Equals(a.Link, extra, StringComparison.OrdinalIgnoreCase)))
                    apps.Add(Read(extra, true));
        }
        catch
        {
        }
        return apps.Where(a => a.Icon != null && !p.HiddenApps.Contains(a.Name)).ToList();
    }
    /// Every app the settings page can list, hidden ones included.
    internal static List<PinnedApp> All(Preferences p)
    {
        var q = new Preferences { SyncTaskbar = p.SyncTaskbar, ExtraApps = p.ExtraApps, HiddenApps = new string[0] };
        return Load(q);
    }
    internal static HashSet<string> Running()
    {
        var set = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        try
        {
            foreach (var proc in Process.GetProcesses())
            {
                set.Add(proc.ProcessName);
                proc.Dispose();
            }
        }
        catch
        {
        }
        return set;
    }
    internal static void Launch(string link)
    {
        Process.Start(new ProcessStartInfo(link) { UseShellExecute = true });
    }
}
