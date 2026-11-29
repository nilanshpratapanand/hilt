using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Windows.Forms;
using System.Collections.Generic;
using System.Linq;
using Microsoft.Win32;

internal sealed class DesktopBar : Form
{
    readonly OverlayHost host;
    readonly List<KeyValuePair<Rectangle, string>> hits = new List<KeyValuePair<Rectangle, string>>();
    readonly Font mono, icons, fine;
    readonly ToolTip tip = new ToolTip();
    readonly float scale;
    readonly ContextMenuStrip menu = new ContextMenuStrip();
    string hover = "";
    Color Ink = Color.FromArgb(230, 232, 235), Muted = Color.FromArgb(168, 177, 190),
          Green = Color.FromArgb(145, 194, 144);
    Color tile = Color.FromArgb(48, 55, 66), pill = Color.FromArgb(11, 14, 18), rim = Color.FromArgb(60, 66, 76);
    readonly bool vertical;
    internal DesktopBar(OverlayHost owner, Screen screen)
    {
        host = owner;
        Text = "Hilt desktop overlay";
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.Manual;
        ShowInTaskbar = false;
        TopMost = true;
        DoubleBuffered = true;
        AutoScaleMode = AutoScaleMode.None;
        using (var g = CreateGraphics()) scale = g.DpiX / 96f;
        // Full screen bounds, not the work area: like Zebar, the bar sits over the taskbar at the screen edge.
        var area = screen.Bounds;
        int height = U(Math.Max(22, Math.Min(60, host.Pref.Height)));
        int margin = U(host.Pref.HorizontalMargin);
        vertical = host.Pref.DesktopPosition == "left" || host.Pref.DesktopPosition == "right";
        if (vertical)
        {
            int width = Math.Min(area.Width, U(42 + (host.Pref.Height - 22) * 2));
            Bounds = new Rectangle(host.Pref.DesktopPosition == "right" ? area.Right - width : area.Left,
                                   area.Top + margin, width, Math.Max(1, area.Height - 2 * margin));
        }
        else
            Bounds = new Rectangle(area.Left + margin, host.Pref.DesktopPosition == "bottom" ? area.Bottom - height : area.Top,
                                   Math.Max(1, area.Width - 2 * margin), height);
        mono = new Font(host.Pref.FontFamily, Math.Max(8, Math.Min(16, host.Pref.FontSize)), FontStyle.Bold);
        icons = new Font("Segoe MDL2 Assets", 11);
        fine = new Font(host.Pref.FontFamily, Math.Max(7, Math.Min(12, host.Pref.FontSize - 2)), FontStyle.Bold);
        try
        {
            BackColor = ColorTranslator.FromHtml(host.Pref.Background);
        }
        catch
        {
            BackColor = Color.FromArgb(32, 37, 43);
        }
        if (host.Pref.FollowWindowsTheme &&
            Convert.ToInt32(Registry.GetValue(
                @"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "AppsUseLightTheme", 0)) == 1)
        {
            BackColor = Color.FromArgb(236, 238, 242);
        }
        Ink = Contrast(BackColor, Color.White) >= Contrast(BackColor, Color.Black) ? Color.White : Color.Black;
        // Every chip sits in a darker well with a thin rim, so icons read as buttons on any bar colour.
        pill = Mix(BackColor, Color.Black, .24);
        rim = Mix(BackColor, Color.Black, .42);
        tile = Mix(BackColor, Ink, .14);
        Muted = Readable(Mix(BackColor, Ink, .72), BackColor);
        Green = Readable(ColorTranslator.FromHtml(host.Pref.AccentColor), BackColor);
        menu.ShowImageMargin = false;
        Ui.StyleMenu(menu);
        // The taskbar is topmost too and jumps above us when clicked; keep winning, like Zebar's top_most.
        var keepTop = new Timer { Interval = 1000 };
        keepTop.Tick += delegate
        {
            if (IsHandleCreated && Visible)
                SetWindowPos(Handle, new IntPtr(-1), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010);
        };
        keepTop.Start();
    }
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint f);
    static double Light(Color c)
    {
        Func<double,double> linear = v => v <= .04045 ? v / 12.92 : Math.Pow((v + .055) / 1.055, 2.4);
        return .2126 * linear(c.R / 255.0) + .7152 * linear(c.G / 255.0) + .0722 * linear(c.B / 255.0);
    }
    static double Contrast(Color a, Color b)
    {
        double x = Light(a), y = Light(b);
        return (Math.Max(x,y) + .05) / (Math.Min(x,y) + .05);
    }
    static Color Mix(Color a, Color b, double t)
    {
        return Color.FromArgb((int)(a.R+(b.R-a.R)*t), (int)(a.G+(b.G-a.G)*t), (int)(a.B+(b.B-a.B)*t));
    }
    static Color Readable(Color ink, Color surface)
    {
        if (Contrast(ink, surface) >= 4.5) return ink;
        Color end = Contrast(Color.White, surface) > Contrast(Color.Black, surface) ? Color.White : Color.Black;
        for (int i=1; i<10; i++) {
            Color step = Mix(ink, end, i / 10.0);
            if (Contrast(step, surface) >= 4.5) return step;
        }
        return end;
    }
    protected override bool ShowWithoutActivation
    {
        get {
            return true;
        }
    }
    protected override CreateParams CreateParams
    {
        get {
            var p = base.CreateParams;
            p.ExStyle |= 0x08000000 | 0x80;
            return p;
        }
    }
    int U(float v)
    {
        return (int)Math.Round(scale * v);
    }
    int WidthOf(string s, Font f)
    {
        return TextRenderer
            .MeasureText(s, f, Size.Empty, TextFormatFlags.NoPadding | TextFormatFlags.SingleLine)
            .Width;
    }
    /// The bar shows one line per title, so long ones are cut to a readable phrase instead of
    /// stealing the middle of the screen. Browser titles also carry noise that means nothing on
    /// a taskbar: an unread counter, the tab suffix and the browser's own name.
    static string Shorten(string s, int max)
    {
        if (String.IsNullOrWhiteSpace(s)) return "";
        s = System.Text.RegularExpressions.Regex.Replace(s, @"\s+", " ").Trim();
        s = System.Text.RegularExpressions.Regex.Replace(s, @"^[\(\[]\d+[\)\]]\s*", "");
        s = System.Text.RegularExpressions.Regex.Replace(s,
            @"\s+[-–—]\s+(YouTube|Google Chrome|Microsoft(?: Edge)?|Mozilla Firefox|Brave|Opera|Vivaldi|Notepad\+\+|Visual Studio Code)\s*$", "",
            System.Text.RegularExpressions.RegexOptions.IgnoreCase);
        if (s.Length <= max) return s;
        int cut = s.LastIndexOf(' ', Math.Min(max, s.Length - 1));
        if (cut < max / 2) cut = max;
        return s.Substring(0, cut).TrimEnd(' ', '-', '–', '—', ':', '|', ',', '.') + "…";
    }
    static GraphicsPath Shape(Rectangle r, int radius)
    {
        var p = new GraphicsPath();
        int d = Math.Max(2, Math.Min(Math.Min(r.Height, r.Width), 2 * radius));
        p.AddArc(r.X, r.Y, d, d, 180, 90);
        p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
        p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
        p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
        p.CloseFigure();
        return p;
    }
    void TextAt(Graphics g, string s, Font f, Rectangle box, Color c)
    {
        TextRenderer.DrawText(g, s, f, box, c,
                              TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter |
                                  TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix |
                                  TextFormatFlags.NoPadding | TextFormatFlags.SingleLine);
    }
    int Chip(Graphics g, int x, int w, string id, string s, Font f, Color color, bool rounded)
    {
        var r = new Rectangle(x, U(4), w, Height - 2 * U(4));
        DrawChip(g, r, id, s, f, color, rounded);
        return r.Right + U(5);
    }
    void DrawChip(Graphics g, Rectangle r, string id, string s, Font f, Color color, bool rounded)
    {
        bool active = id == hover;
        bool well = rounded || f == icons;
        Color surface = active ? tile : well ? pill : BackColor;
        color = Readable(color, surface);
        using (var path = Shape(r, U(host.Pref.CornerRadius)))
        using (var fill = new SolidBrush(surface))
        using (var edge = new Pen(active ? Mix(surface, Ink, .45) : rim, Math.Max(1, U(1))))
        {
            g.FillPath(fill, path);
            if (active || well) g.DrawPath(edge, path);
        }
        if (f == icons)
            DrawIcon(g, id, r, color);
        else
            TextAt(g, s, f, r, color);
        hits.Add(new KeyValuePair<Rectangle, string>(r, id));
    }
    // Overline uses compact, round-ended SVG strokes on a 24-unit grid.
    void DrawIcon(Graphics g, string id, Rectangle box, Color color)
    {
        var state = g.Save();
        float size = Math.Max(1, Math.Min(U(16), Math.Min(box.Width, box.Height) - U(4)));
        g.TranslateTransform(box.X + (box.Width - size) / 2, box.Y + (box.Height - size) / 2);
        g.ScaleTransform(size / 24f, size / 24f);
        using (var pen = new Pen(color, 2f))
        {
            pen.StartCap = pen.EndCap = LineCap.Round;
            pen.LineJoin = LineJoin.Round;
            switch (id)
            {
                case "Start":
                    var roof = new[] {new Point(3,10), new Point(12,3), new Point(21,10),
                        new Point(21,20), new Point(3,20)};
                    if (id == hover)
                    {
                        using (var brush = new SolidBrush(color)) g.FillPolygon(brush, roof);
                        using (var door = new Pen(BackColor, 2f)) g.DrawLine(door, 12, 14, 12, 19);
                    }
                    else
                    {
                        g.DrawPolygon(pen, roof);
                        g.DrawLine(pen, 12, 14, 12, 19);
                    }
                    break;
                case "Task view":
                    g.DrawRectangle(pen, 3, 3, 18, 7);
                    g.DrawRectangle(pen, 3, 14, 9, 7);
                    g.DrawRectangle(pen, 16, 14, 5, 7);
                    break;
                case "Script launcher":
                    for (int x = 3; x <= 14; x += 11)
                        for (int y = 3; y <= 14; y += 11)
                            using (var cell = Shape(new Rectangle(x, y, 7, 7), 2))
                            {
                                if (id == hover)
                                    using (var brush = new SolidBrush(color)) g.FillPath(brush, cell);
                                else g.DrawPath(pen, cell);
                            }
                    break;
                case "Power":
                    g.DrawArc(pen, 3, 3, 18, 18, -52, 284);
                    g.DrawLine(pen, 12, 2, 12, 11);
                    break;
                case "System tray":
                    g.DrawLines(pen, new[] {new Point(6,14), new Point(12,8), new Point(18,14)});
                    break;
                case "Audio":
                    g.DrawPolygon(pen, new[] {new Point(3,9), new Point(7,9), new Point(12,5),
                        new Point(12,19), new Point(7,15), new Point(3,15)});
                    g.DrawArc(pen, 9, 7, 9, 10, -53, 106);
                    g.DrawArc(pen, 6, 3, 16, 18, -55, 110);
                    break;
                case "Location":
                    g.DrawArc(pen, 5, 2, 14, 14, 32, -244);
                    g.DrawLines(pen, new[] {new Point(6,13), new Point(12,22), new Point(18,13)});
                    g.DrawEllipse(pen, 10, 7, 4, 4);
                    break;
                case "Media previous":
                    g.DrawLine(pen, 5, 6, 5, 18);
                    g.DrawPolygon(pen, new[] { new Point(19, 6), new Point(10, 12), new Point(19, 18) });
                    break;
                case "Media play/pause":
                    if (host.Providers.MediaPlaying)
                    {
                        g.DrawLine(pen, 8, 6, 8, 18);
                        g.DrawLine(pen, 16, 6, 16, 18);
                    }
                    else
                    {
                        g.DrawPolygon(pen, new[] { new Point(7, 5), new Point(19, 12), new Point(7, 19) });
                    }
                    break;
                case "Media next":
                    g.DrawPolygon(pen, new[] { new Point(5, 6), new Point(14, 12), new Point(5, 18) });
                    g.DrawLine(pen, 19, 6, 19, 18);
                    break;
            }
        }
        g.Restore(state);
    }
    void Right(Graphics g, ref int right, string id, string s, Font f, Color c, bool round)
    {
        int w = f == icons ? U(30) : Math.Max(U(28), WidthOf(s, f) + U(14));
        right -= w;
        Chip(g, right, w, id, s, f, c, round);
        right -= U(5);
    }
    int MediaTile(Graphics g, int x, int maxW, string track)
    {
        int btnW = U(22);
        int controlsW = 3 * btnW + U(4);
        int textW = track.Length > 0 ? Math.Min(U(host.Pref.MediaWidth), WidthOf(track, mono) + U(14)) : 0;
        int totalW = Math.Min(maxW, textW + controlsW + (textW > 0 ? U(6) : U(4)));
        if (totalW < controlsW + U(4)) return x;
        var r = new Rectangle(x, U(4), totalW, Height - 2 * U(4));
        Color surface = hover == "Media" ? tile : pill;
        using (var path = Shape(r, U(host.Pref.CornerRadius)))
        using (var fill = new SolidBrush(surface))
        using (var edge = new Pen(hover == "Media" ? Mix(surface, Ink, .45) : rim, Math.Max(1, U(1))))
        {
            g.FillPath(fill, path);
            g.DrawPath(edge, path);
        }
        int bx = r.X + U(2);
        if (textW > 0)
        {
            int actualTextW = Math.Max(U(40), totalW - controlsW - U(6));
            var tr = new Rectangle(r.X + U(6), r.Y, actualTextW - U(6), r.Height);
            TextAt(g, track, mono, tr, Readable(Ink, surface));
            hits.Add(new KeyValuePair<Rectangle, string>(new Rectangle(r.X, r.Y, actualTextW, r.Height), "Media"));
            bx = r.X + actualTextW + U(2);
        }
        var buttons = new[] { "Media previous", "Media play/pause", "Media next" };
        foreach (var id in buttons)
        {
            var br = new Rectangle(bx, r.Y + U(2), btnW, r.Height - U(4));
            bool active = hover == id;
            using (var path = Shape(br, Math.Max(2, U(host.Pref.CornerRadius) - U(2))))
            using (var fill = new SolidBrush(active ? tile : surface))
            using (var edge = new Pen(Mix(surface, Ink, .35)))
            {
                g.FillPath(fill, path);
                if (active) g.DrawPath(edge, path);
            }
            Color ic = id == "Media play/pause" && host.Providers.MediaPlaying
                ? Readable(Green, active ? tile : surface)
                : Readable(Ink, active ? tile : surface);
            DrawIcon(g, id, br, ic);
            hits.Add(new KeyValuePair<Rectangle, string>(br, id));
            bx += btnW;
        }
        return r.Right + U(5);
    }
    string ClockText()
    {
        var p = host.Pref;
        try
        {
            return DateTime.Now.ToString(p.ClockFormat,
                                         System.Globalization.CultureInfo.GetCultureInfo(p.ClockLocale));
        }
        catch
        {
            return DateTime.Now.ToString("ddd dd MMM h:mm tt");
        }
    }

    // Two short lines in one tile, with an optional level bar along the bottom edge.
    void DrawStack(Graphics g, Rectangle r, string id, string top, string bottom, Color color, int percent)
    {
        bool active = id == hover;
        Color surface = active ? tile : pill;
        using (var path = Shape(r, U(host.Pref.CornerRadius)))
        using (var fill = new SolidBrush(surface))
        {
            g.FillPath(fill, path);
            using (var edge = new Pen(active ? Mix(surface, Ink, .45) : rim, Math.Max(1, U(1)))) g.DrawPath(edge, path);
        }
        int half = r.Height / 2;
        int barH = percent >= 0 ? Math.Max(2, U(2)) : 0;
        TextAt(g, top, fine, new Rectangle(r.X, r.Y + U(1), r.Width, half - U(1)), Muted);
        TextAt(g, bottom, fine, new Rectangle(r.X, r.Y + half - U(2), r.Width, r.Height - half - barH),
               Readable(color, surface));
        if (percent >= 0)
        {
            int inset = U(6);
            var track = new Rectangle(r.X + inset, r.Bottom - barH - U(3), r.Width - 2 * inset, barH);
            using (var back = new SolidBrush(Mix(surface, Ink, .18))) g.FillRectangle(back, track);
            Color level = percent >= host.Pref.CriticalPercent ? ColorTranslator.FromHtml(host.Pref.CriticalColor)
                          : percent >= host.Pref.WarningPercent ? ColorTranslator.FromHtml(host.Pref.WarningColor)
                                                                : ColorTranslator.FromHtml(host.Pref.AccentColor);
            using (var on = new SolidBrush(Readable(level, surface)))
                g.FillRectangle(on, new Rectangle(track.X, track.Y, track.Width * Math.Min(percent, 100) / 100, track.Height));
        }
        hits.Add(new KeyValuePair<Rectangle, string>(r, id));
    }
    void PaintVertical(Graphics g)
    {
        var p = host.Pref;
        var st = host.Stats;
        var rows = new List<Action<Rectangle>>();
        Action<string,string,Color> text = (id, label, color) =>
            rows.Add(r => DrawChip(g, r, id, label, mono, color, true));
        int padding = Math.Min(U(p.HorizontalPadding), Width / 8);
        int columns = Math.Max(1, (Width - 2 * padding) / U(23));
        Action<string[]> buttons = ids => {
            for (int start = 0; start < ids.Length; start += columns)
            {
                var group = ids.Skip(start).Take(columns).ToArray();
                rows.Add(r => {
                    for (int i = 0; i < group.Length; ++i)
                    {
                        int left = r.Left + i * r.Width / group.Length;
                        int right = r.Left + (i + 1) * r.Width / group.Length;
                        DrawChip(g, new Rectangle(left, r.Top, Math.Max(1, right-left-U(2)), r.Height),
                                 group[i], "", icons, group[i] == "Start" ? Green : Ink, true);
                    }
                });
            }
        };
        buttons(new[] { "Start", "Task view", "Script launcher" });
        if (p.Workspaces) text("Workspaces", host.Workspace, Ink);
        if (p.Media)
        {
            if (!String.IsNullOrWhiteSpace(host.Providers.MediaTitle)) text("Media", host.Providers.MediaTitle, Ink);
            buttons(new[] { "Media previous", "Media play/pause", "Media next" });
        }
        if (!String.IsNullOrWhiteSpace(host.FocusTitle)) text("Focused window", host.FocusTitle, Muted);
        // Narrow bar: label above, value below, and a thin level bar, so nothing has to be cut off.
        if (p.Cpu) rows.Add(r => DrawStack(g, r, "CPU", "CPU", st.Cpu < 0 ? "—" : st.Cpu + "%", Ink, st.Cpu));
        if (p.Memory) rows.Add(r => DrawStack(g, r, "RAM", "RAM", st.Ram < 0 ? "—" : st.Ram + "%", Ink, st.Ram));
        if (p.Gpu) rows.Add(r => DrawStack(g, r, "GPU", "GPU", st.GpuT >= 0 ? st.GpuT + "°" : "—", Ink, -1));
        if (p.Weather)
        {
            var weather = System.Text.RegularExpressions.Regex.Match(host.Providers.WeatherText ?? "", @"-?\d+\s*°\s*[CF]?");
            text("Weather", weather.Success ? weather.Value.Replace(" ", "") : host.Providers.WeatherText, Color.Coral);
        }
        if (p.Battery && st.HasBat) text("Battery", st.Bat + "%", Ink);
        buttons(new[] { "Location", "Audio" });
        if (p.Tray)
        {
            foreach (var pin in p.PinnedTrayIcons.Where(n => !String.IsNullOrWhiteSpace(n)).Take(6))
                text("Pinned: " + pin, pin, Ink);
            buttons(new[] { "System tray" });
        }
        rows.Add(r => {
            string day, time;
            try
            {
                var culture = System.Globalization.CultureInfo.GetCultureInfo(p.ClockLocale);
                day = DateTime.Now.ToString("ddd d", culture);
                time = DateTime.Now.ToString("h:mm tt", culture);
            }
            catch { day = DateTime.Now.ToString("ddd d"); time = DateTime.Now.ToString("h:mm tt"); }
            DrawStack(g, r, "Calendar", day, time, Ink, -1);
        });
        buttons(new[] { "Power" });
        int step = Math.Max(1, Math.Min(U(p.Height + 8), (Height - 2 * U(4)) / rows.Count));
        int y = U(4);
        foreach (var draw in rows)
        {
            draw(new Rectangle(padding, y, Width - 2 * padding, Math.Max(1, step - U(3))));
            y += step;
        }
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        base.OnPaint(e);
        hits.Clear();
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        if (vertical) { PaintVertical(g); return; }
        int x = U(host.Pref.HorizontalPadding), right = Width - U(host.Pref.HorizontalPadding);
        var p = host.Pref;
        var st = host.Stats;
        x = Chip(g, x, U(30), "Start", "\uE782", icons, Green, true);
        x = Chip(g, x, U(30), "Task view", "\uE7C4", icons, Ink, false);
        x = Chip(g, x, U(30), "Script launcher", "\uE76C", icons, Ink, false);
        if (p.Workspaces)
        {
            string name = host.Workspace == " " ? "▦" : host.Workspace;
            x = Chip(g, x, Math.Min(U(95), Math.Max(U(30), WidthOf(name, mono) + U(16))), "Workspaces", name,
                     mono, Ink, true);
        }
        Right(g, ref right, "Power", "\uE7E8", icons, Color.IndianRed, false);
        string date = ClockText();
        int w = WidthOf(date, mono) + U(14);
        right -= w;
        var clock = new Rectangle(right, 0, w, Height);
        TextAt(g, date, mono, clock, Ink);
        hits.Add(new KeyValuePair<Rectangle, string>(clock, "Calendar"));
        right -= U(5);
        if (p.Tray)
        {
            Right(g, ref right, "System tray", "\uE70E", icons, Muted, false);
            foreach (var pin in p.PinnedTrayIcons.Where(n => !String.IsNullOrWhiteSpace(n)).Take(6))
                Right(g, ref right, "Pinned: " + pin, pin.Substring(0, 1), mono, Ink, true);
        }
        Right(g, ref right, "Audio", "\uE767", icons, Ink, true);
        Right(g, ref right, "Location", "\uE707", icons, host.Providers.LocationAllowed ? Ink : Muted, false);
        if (p.Battery && st.HasBat)
            Right(g, ref right, "Battery", st.Bat + "%", mono, Ink, true);
        if (p.Weather)
            Right(g, ref right, "Weather", host.Providers.WeatherText, mono, Color.Coral, true);
        if (p.Gpu)
            Right(g, ref right, "GPU", "GPU " + (st.GpuT >= 0 ? st.GpuT + "°C" : "—"), mono, Ink, true);
        if (p.Memory)
            Meter(g, ref right, "RAM", st.Ram);
        if (p.Cpu)
            Meter(g, ref right, "CPU", st.Cpu);
        var track = host.Providers.MediaTitle.Split(new[]{" · "}, StringSplitOptions.None)[0].Trim();
        if (p.Media && right - x > U(100))
        {
            var media = track.Length > 0 ? track : "";
            x = MediaTile(g, x, Math.Max(U(80), right - x - U(10)), media);
        }
        string focus = Shorten(host.FocusTitle, 20);
        bool repeatedTitle = p.Media && track.Length > 4 && host.FocusTitle.IndexOf(track, StringComparison.OrdinalIgnoreCase) >= 0;
        if (!repeatedTitle && right - x > U(100))
        {
            int width = Math.Min(right - x, Math.Min(U(180), WidthOf(focus, mono) + U(16)));
            int left = Math.Max(x, Math.Min((Width - width) / 2, right - width));
            var r = new Rectangle(left, 0, width, Height);
            TextAt(g, focus, mono, r, Muted);
            hits.Add(new KeyValuePair<Rectangle, string>(r, "Focused window"));
        }
    }
    void Meter(Graphics g, ref int right, string name, int value)
    {
        if (host.Pref.InlineStats)
        {
            Right(g, ref right, name, name + " " + (value < 0 ? "—" : value + "%"), mono, Ink, true);
            return;
        }
        int width = WidthOf(name, mono) + WidthOf("100%", mono) + U(34);
        right -= width;
        var box = new Rectangle(right, U(4), width, Height-2*U(4));
        DrawMeter(g, box, name, value);
        right -= U(3);
    }
    void DrawMeter(Graphics g, Rectangle box, string name, int value)
    {
        if (host.Pref.InlineStats)
        {
            DrawChip(g, box, name, name + " " + (value < 0 ? "—" : value + "%"), mono, Ink, true);
            return;
        }
        using (var path = Shape(box,U(host.Pref.CornerRadius)))
        using (var brush = new SolidBrush(pill))
        using (var edge = new Pen(rim, Math.Max(1, U(1))))
        {
            g.FillPath(brush,path);
            g.DrawPath(edge, path);
        }
        // Ring on the left, then the label and the value, so the number can be read without
        // guessing from the arc.
        int valueW = WidthOf("100%", mono);
        TextAt(g, name, mono, new Rectangle(box.X + U(22), box.Y, box.Width - U(26) - valueW, box.Height), Muted);
        TextAt(g, value < 0 ? "—" : value + "%", mono, new Rectangle(box.Right - valueW - U(8), box.Y, valueW, box.Height),
               Readable(Ink, pill));
        var ring = new Rectangle(box.X + U(8), box.Y + (box.Height - U(12)) / 2, U(12), U(12));
        using (var pen = new Pen(Mix(BackColor, Ink, .3), U(2)))
        {
            g.DrawEllipse(pen, ring);
            if (value > 0)
            {
                pen.Color =
                    value >= host.Pref.CriticalPercent  ? ColorTranslator.FromHtml(host.Pref.CriticalColor)
                    : value >= host.Pref.WarningPercent ? ColorTranslator.FromHtml(host.Pref.WarningColor)
                                                        : ColorTranslator.FromHtml(host.Pref.AccentColor);
                pen.Color = Readable(pen.Color, BackColor);
                g.DrawArc(pen, ring, -90, 360 * Math.Min(value, 100) / 100);
            }
        }
        hits.Add(new KeyValuePair<Rectangle, string>(box, name));
    }
    string Hit(Point point)
    {
        foreach (var hit in hits)
            if (hit.Key.Contains(point))
                return hit.Value;
        return "";
    }
    protected override void OnMouseMove(MouseEventArgs e)
    {
        string id = Hit(e.Location);
        if (id != hover)
        {
            hover = id;
            tip.SetToolTip(this, id == "Media" ? host.Providers.MediaTitle : id);
            Cursor = id == "" ? Cursors.Default : Cursors.Hand;
            Invalidate();
        }
    }
    protected override void OnMouseLeave(EventArgs e)
    {
        hover = "";
        Invalidate();
        base.OnMouseLeave(e);
    }
    protected override void OnMouseWheel(MouseEventArgs e)
    {
        if (Hit(e.Location) == "Audio")
            OverlayHost.Keys((byte)(e.Delta > 0 ? 0xAF : 0xAE));
    }
    void Item(string name, Action action)
    {
        menu.Items.Add(name, null, delegate {
            try
            {
                action();
            }
            catch (Exception ex)
            {
                MessageBox.Show(ex.Message, "Hilt overlay");
            }
        });
    }
    void Popup(Point p)
    {
        menu.Show(this, p);
    }
    protected override void OnMouseClick(MouseEventArgs e)
    {
        string id = Hit(e.Location);
        menu.Items.Clear();
        if (e.Y < 2)
        {
            host.Tray();
            return;
        }
        if (e.Button == MouseButtons.Right)
        {
            Item("Hide overlay", host.ToggleVisibility);
            Item("System stats", () => host.Action(2));
            Item("Scripts", () => host.Action(3));
            Item("Appearance and widgets", () => host.Action(4));
            Popup(e.Location);
            return;
        }
        switch (id)
        {
        case "Start":
            OverlayHost.Keys(0x11, 0x1B);
            return;
        case "Task view":
            OverlayHost.Keys(0x5B, 0x09);
            return;
        case "Workspaces":
            foreach (string ws in host.Pref.WorkspaceNames.Split(','))
            {
                string n = ws.Trim();
                if (n.Length > 0)
                    Item(n, () => AutoTile.Command("focus --workspace " + AutoTile.Quoted(n)));
            }
            Item("Windows task view", () => OverlayHost.Keys(0x5B, 0x09));
            break;
        case "Script launcher":
            host.Action(3);
            return;
        case "Power":
            Item("Lock", () => NativePower.LockWorkStation());
            Item("Sleep",
                 () => Confirm("Sleep", () => Application.SetSuspendState(PowerState.Suspend, false, false)));
            Item("Restart", () => Power("Restart", "/r"));
            Item("Shut down", () => Power("Shut down", "/s"));
            break;
        case "Audio":
            Item("Volume up", () => OverlayHost.Keys(0xAF));
            Item("Volume down", () => OverlayHost.Keys(0xAE));
            Item("Mute / unmute", () => OverlayHost.Keys(0xAD));
            Item("Sound output and mixer", () => OverlayHost.Open("ms-settings:sound"));
            break;
        case "Media":
            Item("Previous", () => host.Providers.ControlMedia("previous"));
            Item("Play / pause", () => host.Providers.ControlMedia("toggle"));
            Item("Next", () => host.Providers.ControlMedia("next"));
            break;
        case "Media previous":
            host.Providers.ControlMedia("previous");
            return;
        case "Media play/pause":
            host.Providers.ControlMedia("toggle");
            return;
        case "Media next":
            host.Providers.ControlMedia("next");
            return;
        case "System tray":
            NativeTray.Menu(menu, host);
            break;
        case "Calendar":
            OverlayHost.Keys(0x5B, 0x4E);
            return;
        case "Location":
            host.Providers.ToggleLocation();
            return;
        case "Weather":
            menu.Items.Add(host.Providers.WeatherDetail).Enabled = false;
            Item("Refresh weather", () => host.Providers.RetryWeather());
            var city = new ToolStripTextBox { Text = host.Pref.WeatherCity, ToolTipText = "City name" };
            menu.Items.Add("Forecast city").Enabled = false;
            menu.Items.Add(city);
            Item("Apply city", () => {
                host.Pref.WeatherCity = city.Text.Trim();
                host.Pref.Save(host.Root);
                host.Providers.RetryWeather();
            });
            Item("Weather settings", () => host.Action(4));
            break;
        case "Battery":
            OverlayHost.Open("ms-settings:powersleep");
            return;
        case "Focused window":
            Item("Copy process name", () => Clipboard.SetText(host.FocusProcess));
            Item("Toggle fullscreen", () => AutoTile.Command("toggle-fullscreen"));
            break;
        case "CPU":
        case "RAM":
        case "GPU":
            host.Action(2);
            return;
        default:
            if (id.StartsWith("Pinned: "))
                NativeTray.OpenPinned(id.Substring(8), host);
            else
                host.Action(4);
            return;
        }
        Popup(e.Location);
    }
    static void Confirm(string label, Action action)
    {
        if (MessageBox.Show(label + " this PC?", "Hilt", MessageBoxButtons.OKCancel,
                            MessageBoxIcon.Question) == DialogResult.OK)
            action();
    }
    static void Power(string label, string flag)
    {
        Confirm(label, () => System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(
                           System.IO.Path.Combine(Environment.SystemDirectory, "shutdown.exe"),
                           flag + " /t 0") { CreateNoWindow = true, UseShellExecute = false }));
    }
    protected override void Dispose(bool disposing)
    {
        if (disposing)
        {
            menu.Dispose();
            tip.Dispose();
            mono.Dispose();
            icons.Dispose();
        }
        base.Dispose(disposing);
    }
    static class NativePower
    {
        [System.Runtime.InteropServices.DllImport("user32.dll")]
        internal static extern bool LockWorkStation();
    }
}
