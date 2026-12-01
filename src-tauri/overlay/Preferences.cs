using System;
using System.IO;
using System.ComponentModel;
using System.Collections.Generic;
using System.Linq;
using System.Drawing;

public class WidgetStyle
{
    public string Id { get; set; }
    public bool Show { get; set; }
    public string Color { get; set; }
}

public class Preferences
{
    internal static readonly string[] WidgetIds = {
        "start", "task-view", "launcher", "search", "widgets", "notifications", "desktop", "pinned-apps", "workspaces", "media", "focused-title",
        "cpu", "ram", "gpu", "gpu-temp", "cpu-temp", "weather", "battery", "location", "audio", "tray", "power", "clock"
    };
    internal static readonly string[] WidgetNames = {
        "Start button", "Task view button", "Script launcher button", "Search button", "Widgets button", "Notification centre button", "Show desktop button", "Taskbar buttons (pinned and running)", "Workspaces", "Now playing",
        "Focused window title", "Processor usage", "Memory usage", "Graphics usage", "Graphics temperature", "Processor temperature",
        "Weather", "Battery level", "Location button", "Volume button", "System tray", "Power button", "Clock"
    };
    [Category("Desktop widgets")]
    public WidgetStyle[] Widgets { get; set; }
    [Category("Appearance")]
    public int BarCornerRadius { get; set; }
    [Category("Appearance")]
    public int EdgeGap { get; set; }
    // Off by default: the bar is a set of floating pills. On brings back one solid full-width bar.
    [Category("Appearance")]
    public bool SolidBar { get; set; }
    // Off by default: Hilt hides the Windows taskbar and reserves the screen edge itself.
    [Category("Pinned apps")]
    public bool KeepWindowsTaskbar { get; set; }
    [Category("Pinned apps")]
    public bool FloatOverWindows { get; set; }
    [Category("Pinned apps")]
    public bool SyncTaskbar { get; set; }
    [Category("Pinned apps")]
    public string[] ExtraApps { get; set; }
    [Category("Pinned apps")]
    public string[] HiddenApps { get; set; }
    WidgetStyle Find(string id)
    {
        return Widgets == null ? null : Widgets.FirstOrDefault(w => w.Id == id);
    }
    internal bool On(string id)
    {
        var w = Find(id);
        return w == null || w.Show;
    }
    internal Color? ColorOf(string id)
    {
        var w = Find(id);
        if (w == null || String.IsNullOrWhiteSpace(w.Color))
            return null;
        try
        {
            return ColorTranslator.FromHtml(w.Color);
        }
        catch
        {
            return null;
        }
    }
    internal void SetWidget(string id, bool show, string color)
    {
        EnsureWidgets();
        var w = Find(id);
        w.Show = show;
        w.Color = color ?? "";
        SyncLegacy();
    }
    bool Legacy(string id)
    {
        switch (id)
        {
        case "cpu": return Cpu;
        case "ram": return Memory;
        case "gpu-temp": return Gpu;
        case "battery": return Battery;
        case "tray": return Tray;
        case "workspaces": return Workspaces;
        case "media": return Media;
        case "weather": return Weather;
        case "cpu-temp":
        case "search":
        case "widgets":
        case "notifications":
        case "desktop": return false;
        default: return true;
        }
    }
    void SyncLegacy()
    {
        Cpu = On("cpu");
        Memory = On("ram");
        Gpu = On("gpu-temp");
        Battery = On("battery");
        Tray = On("tray");
        Workspaces = On("workspaces");
        Media = On("media");
        Weather = On("weather");
    }
    void EnsureWidgets()
    {
        var list = new List<WidgetStyle>();
        if (Widgets != null)
            foreach (var w in Widgets)
                if (w != null && !String.IsNullOrEmpty(w.Id) && WidgetIds.Contains(w.Id) && !list.Any(x => x.Id == w.Id))
                    list.Add(w);
        foreach (var id in WidgetIds)
            if (!list.Any(x => x.Id == id))
                list.Add(new WidgetStyle { Id = id, Show = Legacy(id), Color = "" });
        foreach (var w in list)
        {
            if (w.Color == null)
                w.Color = "";
            if (w.Color.Length > 0)
                try
                {
                    ColorTranslator.FromHtml(w.Color);
                }
                catch
                {
                    w.Color = "";
                }
        }
        Widgets = list.OrderBy(w => Array.IndexOf(WidgetIds, w.Id)).ToArray();
        SyncLegacy();
    }
    [Category("Appearance")]
    public string Background { get; set; }
    [Category("Appearance")]
    public string FontFamily { get; set; }
    [Category("Appearance")]
    public int FontSize { get; set; }
    [Category("Appearance")]
    public int Height { get; set; }
    [Category("Appearance")]
    public int CornerRadius { get; set; }
    [Category("Appearance")]
    public string DesktopPosition { get; set; }
    [Category("Appearance")]
    public int HorizontalMargin { get; set; }
    [Category("Appearance")]
    public int HorizontalPadding { get; set; }
    [Category("Appearance")]
    public string AccentColor { get; set; }
    [Category("Appearance")]
    public string WarningColor { get; set; }
    [Category("Appearance")]
    public string CriticalColor { get; set; }
    [Category("Appearance")]
    public bool FollowWindowsTheme { get; set; }
    [Category("Desktop widgets")]
    public string[] PinnedTrayIcons { get; set; }
    [Category("Clock")]
    public string ClockFormat { get; set; }
    [Category("Clock")]
    public string ClockLocale { get; set; }
    [Category("Desktop widgets")]
    public bool Cpu { get; set; }
    [Category("Desktop widgets")]
    public bool Memory { get; set; }
    [Category("Desktop widgets")]
    public bool Gpu { get; set; }
    [Category("Desktop widgets")]
    public bool Battery { get; set; }
    [Category("Desktop widgets")]
    public bool Tray { get; set; }
    [Category("Desktop widgets")]
    public bool Workspaces { get; set; }
    [Category("Desktop widgets")]
    public string WorkspaceNames { get; set; }
    [Category("Desktop widgets")]
    public bool Media { get; set; }
    [Category("Desktop widgets")]
    public int MediaWidth { get; set; }
    [Category("System stats")]
    public bool InlineStats { get; set; }
    [Category("System stats")]
    public int WarningPercent { get; set; }
    [Category("System stats")]
    public int CriticalPercent { get; set; }
    [Category("System stats"), Description("Desktop sampling interval, from 2 to 30 seconds.")]
    public int SampleSeconds { get; set; }
    [Category("Weather")]
    public bool Weather { get; set; }
    [Category("Weather"), Description("Leave empty to use the Windows location setting.")]
    public string WeatherCity { get; set; }
    [Category("Weather"),
     Description("Use ipapi.co for approximate weather location if Windows location is unavailable.")]
    public bool EstimateWeatherByIP { get; set; }
    [Category("Weather")]
    public bool Fahrenheit { get; set; }
    public Preferences()
    {
        DesktopPosition = "top";
        CornerRadius = 7;
        BarCornerRadius = 0;
        EdgeGap = 0;
        SyncTaskbar = true;
        ExtraApps = new string[0];
        HiddenApps = new string[0];
        HorizontalPadding = 5;
        AccentColor = "#91c290";
        WarningColor = "#F0AD4E";
        CriticalColor = "#DE676A";
        PinnedTrayIcons = new string[0];
        Background = "#20252b";
        FontFamily = "Consolas";
        FontSize = 10;
        Height = 36;
        ClockFormat = "ddd dd MMM h:mm tt";
        ClockLocale = "en-GB";
        SampleSeconds = 3;
        Cpu = Memory = Gpu = Battery = Tray = Workspaces = Media = Weather = true;
        WorkspaceNames = "1,2,3,4,5,6,7,8,9";
        MediaWidth = 240;
        WeatherCity = "";
        EstimateWeatherByIP = true;
        WarningPercent = 75;
        CriticalPercent = 90;
    }
    internal void Validate()
    {
        if (String.IsNullOrWhiteSpace(FontFamily))
            FontFamily = "Consolas";
        if (WorkspaceNames == null)
            WorkspaceNames = "1";
        Height = Math.Max(16, Math.Min(60, Height));
        var edge = (DesktopPosition ?? "").Trim().ToLowerInvariant();
        DesktopPosition = edge == "bottom" || edge == "left" || edge == "right" ? edge : "top";
        MediaWidth = Math.Max(50, Math.Min(600, MediaWidth));
        if (PinnedTrayIcons == null)
            PinnedTrayIcons = new string[0];
        CornerRadius = Math.Max(1, Math.Min(25, CornerRadius));
        BarCornerRadius = Math.Max(0, Math.Min(30, BarCornerRadius));
        EdgeGap = Math.Max(0, Math.Min(30, EdgeGap));
        ExtraApps = (ExtraApps ?? new string[0]).Where(a => !String.IsNullOrWhiteSpace(a)).Distinct().ToArray();
        HiddenApps = (HiddenApps ?? new string[0]).Where(a => !String.IsNullOrWhiteSpace(a)).Distinct().ToArray();
        EnsureWidgets();
        HorizontalPadding = Math.Max(1, Math.Min(40, HorizontalPadding));
        HorizontalMargin = Math.Max(0, Math.Min(80, HorizontalMargin));
        foreach (var color in new[] { Background, AccentColor, WarningColor, CriticalColor })
            System.Drawing.ColorTranslator.FromHtml(color);
        DateTime.Now.ToString(ClockFormat, System.Globalization.CultureInfo.GetCultureInfo(ClockLocale));
    }
    internal static Preferences Read(string root)
    {
        try
        {
            var p =
                OverlayHost.Json.Deserialize<Preferences>(File.ReadAllText(Path.Combine(root, "widgets.json")));
            p.Validate();
            return p;
        }
        catch
        {
            return new Preferences();
        }
    }
    internal void Save(string root)
    {
        Validate();
        Atomic(Path.Combine(root, "widgets.json"), OverlayHost.Json.Serialize(this));
    }
    internal static void Atomic(string file, string value)
    {
        string tmp = file + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            File.WriteAllText(tmp, value);
            if (File.Exists(file))
                File.Replace(tmp, file, null);
            else
                File.Move(tmp, file);
        }
        finally
        {
            File.Delete(tmp);
        }
    }
}
