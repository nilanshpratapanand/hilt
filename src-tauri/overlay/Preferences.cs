using System;
using System.IO;
using System.ComponentModel;
using System.Collections.Generic;

public class Preferences
{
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
        Height = Math.Max(22, Math.Min(60, Height));
        var edge = (DesktopPosition ?? "").Trim().ToLowerInvariant();
        DesktopPosition = edge == "bottom" || edge == "left" || edge == "right" ? edge : "top";
        MediaWidth = Math.Max(50, Math.Min(600, MediaWidth));
        if (PinnedTrayIcons == null)
            PinnedTrayIcons = new string[0];
        CornerRadius = Math.Max(1, Math.Min(25, CornerRadius));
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
