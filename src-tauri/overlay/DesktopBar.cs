using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.Runtime.InteropServices;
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
    readonly bool vertical, floating;
    Bitmap work;
    bool renderQueued;
    Rectangle vizRect = Rectangle.Empty;
    readonly Timer viz = new Timer { Interval = 45 };
    readonly float[] vizBars = new float[14];
    float vizTop;
    int vizPhase;
    Color island, islandRim, islandHot;
    static readonly StringFormat textFormat = new StringFormat(StringFormatFlags.NoWrap)
    {
        Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center,
        Trimming = StringTrimming.EllipsisCharacter, HotkeyPrefix = HotkeyPrefix.None
    };
    List<PinnedApp> apps = new List<PinnedApp>();
    HashSet<string> running = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
    readonly Timer pulse = new Timer { Interval = 1500 };
    float vol;
    bool volMuted, volKnown;
    int pulses;
    List<TaskGroup> groups = new List<TaskGroup>();
    string dragKey = "", dropBefore;
    Point dragFrom;
    bool dragging, suppress;
    internal DesktopBar(OverlayHost owner, Screen screen)
    {
        host = owner;
        // Decided first: the window style depends on it and the handle is created early (by CreateGraphics below).
        vertical = host.Pref.DesktopPosition == "left" || host.Pref.DesktopPosition == "right";
        floating = !vertical && !host.Pref.SolidBar;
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
        int gap = U(host.Pref.EdgeGap);
        int height = U(Math.Max(16, Math.Min(60, host.Pref.Height)));
        // Windows keeps the hidden taskbar's strip free of windows. Fill that strip so no gap shows between bar and windows.
        if (!vertical && !host.Pref.KeepWindowsTaskbar && !host.Pref.FloatOverWindows && host.Pref.Height >= 34)
        {
            bool bot = host.Pref.DesktopPosition == "bottom";
            int strip = bot ? screen.Bounds.Bottom - screen.WorkingArea.Bottom - U(host.Pref.EdgeGap)
                            : screen.WorkingArea.Top - screen.Bounds.Top - U(host.Pref.EdgeGap);
            if (strip > height && strip < U(90)) height = strip;
        }
        int margin = U(host.Pref.HorizontalMargin);
        if (vertical)
        {
            int width = Math.Min(area.Width, U(42 + (host.Pref.Height - 22) * 2));
            Bounds = new Rectangle(host.Pref.DesktopPosition == "right" ? area.Right - width - gap : area.Left + gap,
                                   area.Top + margin, width, Math.Max(1, area.Height - 2 * margin));
        }
        else
            Bounds = new Rectangle(area.Left + margin, host.Pref.DesktopPosition == "bottom" ? area.Bottom - height - gap : area.Top + gap,
                                   Math.Max(1, area.Width - 2 * margin), height);
        if (!floating) ApplyShape();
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
        island = Mix(BackColor, Color.Black, .55);
        islandRim = Mix(island, Ink, .2);
        islandHot = Mix(island, Ink, .16);
        scr = screen.Bounds;
        handle = new EdgeHandle(host.Pref.DesktopPosition, Bounds, screen.Bounds, scale, BackColor, Ink, host.ToggleCollapsed);
        Disposed += delegate { handle.Dispose(); };
        viz.Tick += delegate { VizTick(); };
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
        PinnedApps.Watch();
        PinnedApps.Changed += ReloadApps;
        TaskList.Root = host.Root;
        TaskList.Changed += RebuildGroups;
        TaskList.Start();
        ReloadApps();
        PollVolume();
        pulse.Tick += delegate
        {
            PollVolume();
        };
        pulse.Start();
    }
    EdgeHandle handle;
    bool handleShown, handleHidden;
    Rectangle scr;
    // Keeps the arrow tab in step with the bar. 'hidden' = the bar is tucked away; 'tab' = whether the arrow shows at all.
    internal void SyncHandle(bool desktop, bool hidden, bool tab)
    {
        if (handle == null || handle.IsDisposed) return;
        if (!desktop || !tab)
        {
            if (handleShown) { handle.Hide(); handleShown = false; }
            return;
        }
        if (!handleShown || handleHidden != hidden)
        {
            handleHidden = hidden;
            handle.Place(hidden);
        }
        if (!handleShown) { handle.Show(); handleShown = true; }
    }
    // Pointer zone that keeps the bar out (shown: the bar and its arrow) or brings it back (hidden: a thin strip on the screen edge).
    internal bool InZone(Point pt, bool shown)
    {
        if (menu.Visible) return true;
        int t = U(shown ? 16 : 3);
        Rectangle strip;
        switch (host.Pref.DesktopPosition)
        {
        case "bottom": strip = new Rectangle(Bounds.Left, scr.Bottom - t, Bounds.Width, t); break;
        case "left": strip = new Rectangle(scr.Left, Bounds.Top, t, Bounds.Height); break;
        case "right": strip = new Rectangle(scr.Right - t, Bounds.Top, t, Bounds.Height); break;
        default: strip = new Rectangle(Bounds.Left, scr.Top, Bounds.Width, t); break;
        }
        var zone = strip;
        if (shown)
        {
            switch (host.Pref.DesktopPosition)
            {
            case "bottom": zone = Rectangle.Union(Bounds, new Rectangle(Bounds.Left, Bounds.Top - t, Bounds.Width, t)); break;
            case "left": zone = Rectangle.Union(Bounds, new Rectangle(Bounds.Right, Bounds.Top, t, Bounds.Height)); break;
            case "right": zone = Rectangle.Union(Bounds, new Rectangle(Bounds.Left - t, Bounds.Top, t, Bounds.Height)); break;
            default: zone = Rectangle.Union(Bounds, new Rectangle(Bounds.Left, Bounds.Bottom, Bounds.Width, t)); break;
            }
            zone = Rectangle.Union(zone, strip);
        }
        if (handleShown) zone = Rectangle.Union(zone, Rectangle.Inflate(handle.Bounds, U(4), U(4)));
        return zone.Contains(pt);
    }
    bool reserved;
    void SyncReserve()
    {
        if (!IsHandleCreated) return;
        if (vertical || host.Pref.FloatOverWindows || host.Pref.KeepWindowsTaskbar || host.AutoHide)
        {
            if (reserved) { TaskbarControl.Unreserve(Handle); reserved = false; }
            return;
        }
        if (Visible && !reserved)
            reserved = TaskbarControl.Reserve(Handle, host.Pref.DesktopPosition == "bottom", Bounds, Screen.FromControl(this).Bounds);
        else if (!Visible && reserved)
        {
            TaskbarControl.Unreserve(Handle);
            reserved = false;
        }
    }
    void ApplyShape()
    {
        int r = U(host.Pref.BarCornerRadius);
        if (r <= 0 || Width < 4 || Height < 4)
        {
            Region = null;
            return;
        }
        using (var path = Shape(new Rectangle(0, 0, Width, Height), r))
            Region = new Region(path);
    }
    void ReloadApps()
    {
        apps = host.Pref.On("pinned-apps") ? PinnedApps.Load(host.Pref) : new List<PinnedApp>();
        RebuildGroups();
    }
    void RebuildGroups()
    {
        groups = host.Pref.On("pinned-apps") ? TaskList.Groups(apps) : new List<TaskGroup>();
        if (IsHandleCreated) Invalidate();
    }
    void PollVolume()
    {
        float l;
        bool m;
        bool ok = Volume.TryGet(out l, out m);
        if (ok != volKnown || (ok && (Math.Abs(l - vol) > .004f || m != volMuted)))
        {
            volKnown = ok;
            vol = l;
            volMuted = m;
            if (IsHandleCreated) Invalidate();
        }
    }
    /// A widget's own colour when the user picked one, otherwise the automatic colour.
    Color T(string widget, Color fallback)
    {
        var c = host.Pref.ColorOf(widget);
        return c.HasValue ? c.Value : fallback;
    }
    static string WidgetOf(string id)
    {
        switch (id)
        {
        case "Start": return "start";
        case "Workspaces": return "workspaces";
        case "Task view": return "task-view";
        case "Script launcher": return "launcher";
        case "Audio": return "audio";
        case "Location": return "location";
        case "Power": return "power";
        case "System tray": return "tray";
        case "Battery": return "battery";
        case "Weather": return "weather";
        case "CPU": return "cpu";
        case "RAM": return "ram";
        case "GPU": return "gpu-temp";
        case "GPUU": return "gpu";
        case "Search": return "search";
        case "Widgets": return "widgets";
        case "Notifications": return "notifications";
        case "Show desktop": return "desktop";
        case "CPUT": return "cpu-temp";
        default: return "";
        }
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
    // Hue in degrees, saturation and value 0..1.
    static Color Hsv(double h, double sat, double val)
    {
        h = ((h % 360) + 360) % 360;
        double c = val * sat, x = c * (1 - Math.Abs((h / 60) % 2 - 1)), m = val - c, r, g, b;
        if (h < 60) { r = c; g = x; b = 0; }
        else if (h < 120) { r = x; g = c; b = 0; }
        else if (h < 180) { r = 0; g = c; b = x; }
        else if (h < 240) { r = 0; g = x; b = c; }
        else if (h < 300) { r = x; g = 0; b = c; }
        else { r = c; g = 0; b = x; }
        return Color.FromArgb((int)((r + m) * 255), (int)((g + m) * 255), (int)((b + m) * 255));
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
            if (floating) p.ExStyle |= 0x80000;
            return p;
        }
    }
    int U(float v)
    {
        return (int)Math.Round(scale * v);
    }
    Graphics measureG;
    int WidthOf(string s, Font f)
    {
        if (floating)
        {
            // Measure the way it is drawn (DrawString), or text spills out of its pill.
            if (measureG == null) measureG = Graphics.FromImage(new Bitmap(1, 1));
            measureG.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
            return (int)Math.Ceiling(measureG.MeasureString(s, f, 10000, textFormat).Width) + 2;
        }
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
        if (floating)
        {
            using (var brush = new SolidBrush(c))
            {
                g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
                g.DrawString(s, f, brush, box, textFormat);
            }
            return;
        }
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
        // A colour the user picked is theirs; only automatic colours are nudged to stay readable.
        if (!host.Pref.ColorOf(WidgetOf(id)).HasValue)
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
                case "Search":
                    g.DrawEllipse(pen, 4, 4, 12, 12);
                    g.DrawLine(pen, 14, 14, 20, 20);
                    break;
                case "Widgets":
                    g.DrawRectangle(pen, 3, 3, 8, 12);
                    g.DrawRectangle(pen, 13, 3, 8, 6);
                    g.DrawRectangle(pen, 13, 11, 8, 10);
                    g.DrawRectangle(pen, 3, 17, 8, 4);
                    break;
                case "Notifications":
                    g.DrawArc(pen, 6, 3, 12, 14, 180, 180);
                    g.DrawLine(pen, 6, 10, 5, 17);
                    g.DrawLine(pen, 18, 10, 19, 17);
                    g.DrawLine(pen, 5, 17, 19, 17);
                    g.DrawArc(pen, 10, 18, 4, 3, 0, 180);
                    break;
                case "Show desktop":
                    g.DrawRectangle(pen, 3, 4, 18, 12);
                    g.DrawLine(pen, 12, 16, 12, 20);
                    g.DrawLine(pen, 8, 20, 16, 20);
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
                    if (volKnown && volMuted)
                    {
                        g.DrawLine(pen, 16, 9, 22, 15);
                        g.DrawLine(pen, 22, 9, 16, 15);
                    }
                    else
                    {
                        if (!volKnown || vol > 0.01f) g.DrawArc(pen, 9, 7, 9, 10, -53, 106);
                        if (!volKnown || vol > 0.45f) g.DrawArc(pen, 6, 3, 16, 18, -55, 110);
                    }
                    break;
                case "Settings":
                    g.DrawEllipse(pen, 5, 5, 14, 14);
                    g.DrawEllipse(pen, 9, 9, 6, 6);
                    for (int tooth = 0; tooth < 8; tooth++)
                    {
                        double a = tooth * Math.PI / 4;
                        g.DrawLine(pen, (float)(12 + 7 * Math.Cos(a)), (float)(12 + 7 * Math.Sin(a)),
                                   (float)(12 + 10 * Math.Cos(a)), (float)(12 + 10 * Math.Sin(a)));
                    }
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
    // Small round-stroke glyphs for the metric chips, drawn on the same 24-unit grid as the other icons.
    void DrawGlyph(Graphics g, string kind, Rectangle box, Color color, int value, bool charging)
    {
        var state = g.Save();
        g.TranslateTransform(box.X, box.Y);
        g.ScaleTransform(box.Width / 24f, box.Height / 24f);
        using (var pen = new Pen(color, 2f))
        {
            pen.StartCap = pen.EndCap = LineCap.Round;
            pen.LineJoin = LineJoin.Round;
            switch (kind)
            {
            case "thermo":
                g.DrawArc(pen, 9f, 2f, 6f, 6f, 180f, 180f);
                g.DrawLine(pen, 9f, 5f, 9f, 12.8f);
                g.DrawLine(pen, 15f, 5f, 15f, 12.8f);
                g.DrawArc(pen, 6f, 12f, 12f, 12f, 300f, 300f);
                float level = value < 0 ? 0.1f : Math.Max(0.1f, Math.Min(1f, (value - 30) / 70f));
                using (var fill = new SolidBrush(color)) g.FillEllipse(fill, 9f, 15f, 6f, 6f);
                using (var mercury = new Pen(color, 3f) { StartCap = LineCap.Round, EndCap = LineCap.Round })
                    g.DrawLine(mercury, 12f, 18f, 12f, 18f - 12f * level);
                break;
            case "battery":
                using (var body = Shape(new Rectangle(2, 6, 18, 12), 3)) g.DrawPath(pen, body);
                g.DrawLine(pen, 22, 10, 22, 14);
                int pct = Math.Max(0, Math.Min(100, value));
                if (pct > 0)
                    using (var fill = new SolidBrush(color))
                    using (var inner = Shape(new Rectangle(4, 8, Math.Max(2, 14 * pct / 100), 8), 1))
                        g.FillPath(fill, inner);
                if (charging)
                {
                    var bolt = new[] { new PointF(12.5f, 7f), new PointF(9f, 12.2f), new PointF(13f, 12.2f), new PointF(10.5f, 17f) };
                    using (var under = new Pen(pill, 3.6f) { StartCap = LineCap.Round, EndCap = LineCap.Round, LineJoin = LineJoin.Round })
                        g.DrawLines(under, bolt);
                    using (var top = new Pen(Ink, 1.6f) { StartCap = LineCap.Round, EndCap = LineCap.Round, LineJoin = LineJoin.Round })
                        g.DrawLines(top, bolt);
                }
                break;
            case "cpu":
                using (var chip = Shape(new Rectangle(6, 6, 12, 12), 2)) g.DrawPath(pen, chip);
                g.DrawRectangle(pen, 10, 10, 4, 4);
                foreach (int k in new[] { 9, 15 })
                {
                    g.DrawLine(pen, k, 3, k, 6);
                    g.DrawLine(pen, k, 18, k, 21);
                    g.DrawLine(pen, 3, k, 6, k);
                    g.DrawLine(pen, 18, k, 21, k);
                }
                break;
            case "ram":
                using (var stick = Shape(new Rectangle(2, 7, 20, 9), 2)) g.DrawPath(pen, stick);
                foreach (int k in new[] { 7, 12, 17 })
                    g.DrawLine(pen, k, 10, k, 13);
                foreach (int k in new[] { 6, 10, 14, 18 })
                    g.DrawLine(pen, k, 16, k, 19);
                break;
            }
        }
        g.Restore(state);
    }
    void DrawIconChip(Graphics g, Rectangle r, string id, string kind, string text, Color textColor, Color glyphColor,
                      int value, bool charging)
    {
        bool active = id == hover;
        Color surface = active ? tile : pill;
        using (var path = Shape(r, U(host.Pref.CornerRadius)))
        using (var fill = new SolidBrush(surface))
        using (var edge = new Pen(active ? Mix(surface, Ink, .45) : rim, Math.Max(1, U(1))))
        {
            g.FillPath(fill, path);
            g.DrawPath(edge, path);
        }
        int gs = Math.Min(U(15), r.Height - U(6));
        var glyph = new Rectangle(r.X + U(7), r.Y + (r.Height - gs) / 2, gs, gs);
        bool picked = host.Pref.ColorOf(WidgetOf(id)).HasValue;
        DrawGlyph(g, kind, glyph, picked ? glyphColor : Readable(glyphColor, surface), value, charging);
        TextAt(g, text, mono, new Rectangle(glyph.Right + U(4), r.Y, r.Right - glyph.Right - U(8), r.Height),
               picked ? textColor : Readable(textColor, surface));
        hits.Add(new KeyValuePair<Rectangle, string>(r, id));
    }
    void IconRight(Graphics g, ref int right, string id, string kind, string text, string widest, Color textColor,
                   Color glyphColor, int value, bool charging)
    {
        int w = U(7) + Math.Min(U(15), Height - 2 * U(4) - U(6)) + U(4) + WidthOf(widest, mono) + U(9);
        right -= w;
        DrawIconChip(g, new Rectangle(right, U(4), w, Height - 2 * U(4)), id, kind, text, textColor, glyphColor, value,
                     charging);
        right -= U(5);
    }
    Color LevelColor(int percent, Color normal)
    {
        return percent >= host.Pref.CriticalPercent ? ColorTranslator.FromHtml(host.Pref.CriticalColor)
               : percent >= host.Pref.WarningPercent ? ColorTranslator.FromHtml(host.Pref.WarningColor) : normal;
    }
    void DrawApp(Graphics g, Rectangle r, PinnedApp app)
    {
        string id = "App: " + app.Link;
        bool active = id == hover;
        bool live = app.Exe.Length > 0 && running.Contains(app.Exe);
        if (active)
            using (var path = Shape(r, U(host.Pref.CornerRadius)))
            using (var fill = new SolidBrush(tile))
            using (var edge = new Pen(Mix(tile, Ink, .3), Math.Max(1, U(1))))
            {
                g.FillPath(fill, path);
                g.DrawPath(edge, path);
            }
        int size = Math.Max(8, Math.Min(U(20), Math.Min(r.Width, r.Height) - U(6)));
        var box = new Rectangle(r.X + (r.Width - size) / 2, r.Y + (r.Height - size) / 2 - (live ? U(1) : 0), size, size);
        var mode = g.InterpolationMode;
        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
        g.DrawImage(app.Icon, box);
        g.InterpolationMode = mode;
        if (live)
            using (var dot = new SolidBrush(Green))
                g.FillEllipse(dot, r.X + r.Width / 2 - U(2), r.Bottom - U(5), U(4), U(4));
        hits.Add(new KeyValuePair<Rectangle, string>(r, id));
    }
    // ---------- Floating pills (layered window: real anti-aliased edges, clicks pass through the gaps) ----------
    sealed class FItem
    {
        internal int W;
        internal Action<Graphics, Rectangle> Draw;
    }
    sealed class FGroup
    {
        internal List<FItem> Items = new List<FItem>();
        internal int Pad, Gap;
        internal bool Bare;
    }
    [StructLayout(LayoutKind.Sequential)] struct WPoint { public int x, y; }
    [StructLayout(LayoutKind.Sequential)] struct WSize { public int cx, cy; }
    [StructLayout(LayoutKind.Sequential, Pack = 1)] struct WBlend { public byte Op, Flags, Alpha, Format; }
    [DllImport("user32.dll")] static extern bool UpdateLayeredWindow(IntPtr hwnd, IntPtr hdcDst, ref WPoint dst, ref WSize size,
                                                                     IntPtr hdcSrc, ref WPoint src, int key, ref WBlend blend, int flags);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr o);

    static FItem Fx(int w, Action<Graphics, Rectangle> draw)
    {
        return new FItem { W = w, Draw = draw };
    }
    new void Invalidate()
    {
        if (!floating)
        {
            base.Invalidate();
            return;
        }
        if (renderQueued || !IsHandleCreated || IsDisposed)
            return;
        renderQueued = true;
        BeginInvoke((Action)Render);
    }
    protected override void OnVisibleChanged(EventArgs e)
    {
        base.OnVisibleChanged(e);
        SyncReserve();
        if (floating && Visible && IsHandleCreated)
            Invalidate();
    }
    void Render()
    {
        renderQueued = false;
        if (!IsHandleCreated || IsDisposed || Width < 4 || Height < 4)
            return;
        if (work == null || work.Width != Width || work.Height != Height)
        {
            if (work != null) work.Dispose();
            work = new Bitmap(Width, Height, PixelFormat.Format32bppArgb);
        }
        hits.Clear();
        using (var g = Graphics.FromImage(work))
        {
            g.Clear(Color.Transparent);
            g.SmoothingMode = SmoothingMode.AntiAlias;
            PaintFloating(g);
        }
        Present();
    }
    void Present()
    {
        if (work == null || !IsHandleCreated)
            return;
        IntPtr screen = GetDC(IntPtr.Zero);
        IntPtr mem = CreateCompatibleDC(screen);
        IntPtr hb = work.GetHbitmap(Color.FromArgb(0));
        IntPtr old = SelectObject(mem, hb);
        try
        {
            var dst = new WPoint { x = Left, y = Top };
            var size = new WSize { cx = work.Width, cy = work.Height };
            var src = new WPoint();
            var blend = new WBlend { Op = 0, Flags = 0, Alpha = 255, Format = 1 };
            UpdateLayeredWindow(Handle, screen, ref dst, ref size, mem, ref src, 0, ref blend, 2);
        }
        finally
        {
            SelectObject(mem, old);
            DeleteObject(hb);
            DeleteDC(mem);
            ReleaseDC(IntPtr.Zero, screen);
        }
    }
    void VizTick()
    {
        float pk = Volume.Peak();
        vizPhase++;
        // Auto-gain: follow the loudest recent level so quiet and loud music both swing the bars through most of their height.
        vizTop = Math.Max(pk, vizTop * 0.985f);
        float level = vizTop > 0.02f ? (float)Math.Sqrt(Math.Min(1f, pk / Math.Max(0.06f, vizTop))) : 0f;
        bool playing = host.Providers.MediaPlaying;
        bool changed = false;
        for (int i = 0; i < vizBars.Length; i++)
        {
            // Two waves at different speeds per bar so the bars move independently, not in step.
            float wave = 0.5f + 0.3f * (float)Math.Sin(vizPhase * 0.33 + i * 0.8) + 0.2f * (float)Math.Sin(vizPhase * 0.61 - i * 1.9);
            float target = Math.Min(1f, 0.12f + 0.95f * level * (0.25f + 0.75f * wave));
            if (!playing) target = 0f;
            float next = target > vizBars[i] ? vizBars[i] + (target - vizBars[i]) * 0.6f : vizBars[i] * 0.84f;
            if (next < 0.04f) next = 0f;
            if (Math.Abs(next - vizBars[i]) > 0.008f) changed = true;
            vizBars[i] = next;
        }
        if (!changed || work == null || vizRect.IsEmpty)
            return;
        using (var g = Graphics.FromImage(work))
        {
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.SetClip(vizRect);
            g.Clear(island);
            DrawViz(g, vizRect);
        }
        Present();
    }
    void DrawViz(Graphics g, Rectangle r)
    {
        // Rounded bars mirrored around the middle line, colour fading from the accent to a lighter tint.
        int n = vizBars.Length;
        int step = Math.Max(4, r.Width / n);
        int bw = Math.Max(2, step - Math.Max(2, U(2)));
        int cy = r.Y + r.Height / 2;
        int x0 = r.X + (r.Width - step * n + (step - bw)) / 2;
        var mode = g.SmoothingMode;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        for (int i = 0; i < n; i++)
        {
            float v = vizBars[i];
            int h = Math.Max(bw, (int)(v * r.Height));
            var bar = new Rectangle(x0 + i * step, cy - h / 2, bw, h);
            Color tint = Hsv(195 - 160.0 * i / Math.Max(1, n - 1), 0.9, 1.0);
            int alpha = v < 0.05f ? 110 : 255;
            using (var path = Shape(bar, bw / 2))
            using (var br = new SolidBrush(Color.FromArgb(alpha, tint)))
            {
                if (v >= 0.25f)
                    using (var halo = Shape(Rectangle.Inflate(bar, 1, 1), bw / 2 + 1))
                    using (var glow = new SolidBrush(Color.FromArgb((int)(70 * v), tint)))
                        g.FillPath(glow, halo);
                g.FillPath(br, path);
            }
        }
        g.SmoothingMode = mode;
    }
    Color Rd(Color c, string id)
    {
        return host.Pref.ColorOf(WidgetOf(id)).HasValue ? c : Readable(c, island);
    }
    // Pill corners follow the "Button corners" setting (full round once it reaches half the pill height).
    int PillRadius(Rectangle r)
    {
        return Math.Max(1, Math.Min(r.Height / 2, U(host.Pref.CornerRadius)));
    }
    void IslandBg(Graphics g, Rectangle r)
    {
        using (var path = Shape(r, PillRadius(r)))
        using (var fill = new SolidBrush(island))
        using (var edge = new Pen(islandRim, Math.Max(1, U(1))))
        {
            g.FillPath(fill, path);
            g.DrawPath(edge, path);
        }
    }
    void Hot(Graphics g, Rectangle r, string id)
    {
        if (id != hover)
            return;
        using (var path = Shape(r, PillRadius(r)))
        using (var fill = new SolidBrush(islandHot))
            g.FillPath(fill, path);
    }
    void IconBtn(Graphics g, Rectangle r, string id, Color c)
    {
        Hot(g, r, id);
        DrawIcon(g, id, r, Rd(c, id));
        hits.Add(new KeyValuePair<Rectangle, string>(r, id));
    }
    FItem IconItem(string id, Color c, int w)
    {
        return Fx(w, (g, r) => IconBtn(g, Rectangle.Inflate(r, 0, -U(2)), id, c));
    }
    FItem TextItem(string id, string text, Color c, int minW)
    {
        int w = Math.Max(minW, WidthOf(text, mono) + U(10));
        return Fx(w, (g, r) =>
        {
            var b = Rectangle.Inflate(r, 0, -U(2));
            Hot(g, b, id);
            TextAt(g, text, mono, b, Rd(c, id));
            hits.Add(new KeyValuePair<Rectangle, string>(b, id));
        });
    }
    FItem RingItem(string id, string label, int value)
    {
        int d = U(14);
        int w = WidthOf(label, mono) + U(6) + d;
        return Fx(w, (g, r) =>
        {
            var hot = Rectangle.Inflate(r, U(4), -U(2));
            Hot(g, hot, id);
            TextAt(g, label, mono, new Rectangle(r.X, r.Y, r.Width - d - U(6), r.Height), Readable(Muted, island));
            var ring = new Rectangle(r.Right - d, r.Y + (r.Height - d) / 2, d, d);
            using (var pen = new Pen(Mix(island, Ink, .25), Math.Max(2f, U(2))))
            {
                g.DrawEllipse(pen, ring);
                if (value > 0)
                {
                    pen.Color = Rd(LevelColor(value, T(WidgetOf(id), ColorTranslator.FromHtml(host.Pref.AccentColor))), id);
                    g.DrawArc(pen, ring, -90, 360f * Math.Min(value, 100) / 100f);
                }
            }
            hits.Add(new KeyValuePair<Rectangle, string>(hot, id));
        });
    }
    void DrawWinLogo(Graphics g, Rectangle r, Color c)
    {
        int sz = U(14), gapPx = Math.Max(1, U(2));
        int q = (sz - gapPx) / 2;
        int x0 = r.X + (r.Width - (2 * q + gapPx)) / 2, y0 = r.Y + (r.Height - (2 * q + gapPx)) / 2;
        var mode = g.SmoothingMode;
        g.SmoothingMode = SmoothingMode.None;
        using (var br = new SolidBrush(c))
        {
            g.FillRectangle(br, x0, y0, q, q);
            g.FillRectangle(br, x0 + q + gapPx, y0, q, q);
            g.FillRectangle(br, x0, y0 + q + gapPx, q, q);
            g.FillRectangle(br, x0 + q + gapPx, y0 + q + gapPx, q, q);
        }
        g.SmoothingMode = mode;
    }
    int GroupWidth(FGroup grp)
    {
        int w = 2 * grp.Pad;
        for (int i = 0; i < grp.Items.Count; i++)
            w += grp.Items[i].W + (i > 0 ? grp.Gap : 0);
        return w;
    }
    void DrawGroup(Graphics g, int x, FGroup grp)
    {
        var r = new Rectangle(x, U(3), GroupWidth(grp), Height - 2 * U(3));
        if (!grp.Bare) IslandBg(g, r);
        int cx = x + grp.Pad;
        foreach (var it in grp.Items)
        {
            it.Draw(g, new Rectangle(cx, r.Y, it.W, r.Height));
            cx += it.W + grp.Gap;
        }
    }
    FGroup Circle(FItem item)
    {
        var grp = new FGroup { Pad = 0, Gap = 0 };
        grp.Items.Add(item);
        return grp;
    }
    void PaintFloating(Graphics g)
    {
        var p = host.Pref;
        var st = host.Stats;
        int ph = Height - 2 * U(3), sp = U(6), pad = U(10), gap = U(8);
        vizRect = Rectangle.Empty;
        // Zebar-style backdrop: one dark translucent strip behind all the pills.
        using (var strip = Shape(new Rectangle(0, 0, Width, Height), Math.Max(1, Math.Min(U(host.Pref.BarCornerRadius), Height / 2))))
        using (var stripFill = new SolidBrush(Color.FromArgb(205, Mix(BackColor, Color.Black, .78))))
            g.FillPath(stripFill, strip);
        // A nearly invisible strip along the top edge keeps the "click the very top" gesture reachable.
        if (p.DesktopPosition == "top")
            using (var edgeBrush = new SolidBrush(Color.FromArgb(1, 0, 0, 0)))
                g.FillRectangle(edgeBrush, 0, 0, Width, 2);
        string track = host.Providers.MediaTitle.Split(new[] { " · " }, StringSplitOptions.None)[0].Trim();
        bool mediaWanted = p.On("media") && track.Length > 0 && Width > U(900);

        // ----- right side, built left to right, placed from the screen edge -----
        var right = new List<FGroup>();
        var stats = new FGroup { Pad = pad, Gap = gap };
        if (p.On("cpu")) stats.Items.Add(RingItem("CPU", "CPU", st.Cpu));
        if (p.On("ram")) stats.Items.Add(RingItem("RAM", "RAM", st.Ram));
        if (p.On("gpu") && st.Gpu >= 0) stats.Items.Add(RingItem("GPUU", "GPU", st.Gpu));
        if (p.On("gpu-temp") && st.GpuT >= 0)
        {
            var custom = p.ColorOf("gpu-temp");
            stats.Items.Add(TextItem("GPU", st.GpuT + "°C", custom.HasValue ? custom.Value : LevelColor(st.GpuT, Ink), 0));
        }
        if (p.On("cpu-temp") && st.CpuT >= 0)
        {
            var custom = p.ColorOf("cpu-temp");
            stats.Items.Add(TextItem("CPUT", "CPU " + st.CpuT + "°C", custom.HasValue ? custom.Value : LevelColor(st.CpuT, Ink), 0));
        }
        if (p.On("weather"))
            stats.Items.Add(TextItem("Weather", host.Providers.WeatherText, T("weather", Color.Coral), 0));
        if (p.On("battery") && st.HasBat)
        {
            var custom = p.ColorOf("battery");
            Color level = custom.HasValue ? custom.Value
                          : (st.Bat <= 20 && !st.OnAc ? ColorTranslator.FromHtml(p.CriticalColor) : Green);
            int gs = Math.Min(U(16), ph - U(8));
            int bw = gs + U(5) + WidthOf("100%", mono);
            int pct = st.Bat;
            bool ac = st.OnAc;
            stats.Items.Add(Fx(bw, (g2, r) =>
            {
                var hot = Rectangle.Inflate(r, U(4), -U(2));
                Hot(g2, hot, "Battery");
                var glyph = new Rectangle(r.X, r.Y + (r.Height - gs) / 2, gs, gs);
                DrawGlyph(g2, "battery", glyph, Rd(level, "Battery"), pct, ac);
                TextAt(g2, pct + "%", mono, new Rectangle(glyph.Right + U(5), r.Y, r.Right - glyph.Right - U(5), r.Height),
                       Rd(custom.HasValue ? custom.Value : Ink, "Battery"));
                hits.Add(new KeyValuePair<Rectangle, string>(hot, "Battery"));
            }));
        }
        if (stats.Items.Count > 0) right.Add(stats);
        if (p.On("location"))
            right.Add(Circle(IconItem("Location", T("location", host.Providers.LocationAllowed ? Ink : Muted), ph)));
        if (p.On("audio") && !mediaWanted)
            right.Add(Circle(IconItem("Audio", T("audio", Ink), ph)));
        if (p.On("tray"))
        {
            var tray = new FGroup { Pad = U(4), Gap = U(2) };
            tray.Items.Add(IconItem("System tray", T("tray", Muted), U(26)));
            foreach (var pin in p.PinnedTrayIcons.Where(n => !String.IsNullOrWhiteSpace(n)).Take(6))
                tray.Items.Add(TextItem("Pinned: " + pin, pin.Substring(0, 1), T("tray", Ink), U(24)));
            right.Add(tray);
        }
        if (p.On("clock"))
        {
            var clock = new FGroup { Pad = U(14), Gap = 0 };
            clock.Items.Add(TextItem("Calendar", ClockText(), T("clock", Ink), 0));
            right.Add(clock);
        }
        if (p.On("power"))
            right.Add(Circle(IconItem("Power", T("power", Color.IndianRed), ph)));
        int edge = Width - U(4);
        for (int i = right.Count - 1; i >= 0; i--)
        {
            int w = GroupWidth(right[i]);
            DrawGroup(g, edge - w, right[i]);
            edge -= w + sp;
        }
        int limit = edge;

        // ----- left side, placed from the screen edge -----
        int x = U(4);
        if (p.On("start"))
        {
            var r = new Rectangle(x, U(3), ph, ph);
            IslandBg(g, r);
            Hot(g, Rectangle.Inflate(r, -U(2), -U(2)), "Start");
            DrawWinLogo(g, r, Rd(T("start", Ink), "Start"));
            hits.Add(new KeyValuePair<Rectangle, string>(r, "Start"));
            x += ph + sp;
        }
        var tools = new FGroup { Pad = U(6), Gap = U(2) };
        tools.Items.Add(IconItem("Settings", Ink, U(28)));
        if (p.On("task-view")) tools.Items.Add(IconItem("Task view", T("task-view", Ink), U(28)));
        if (p.On("launcher")) tools.Items.Add(IconItem("Script launcher", T("launcher", Ink), U(28)));
        if (p.On("workspaces"))
        {
            string name = host.Workspace == " " ? "▦" : host.Workspace;
            tools.Items.Add(TextItem("Workspaces", name, T("workspaces", Ink), U(28)));
        }
        if (p.On("search")) tools.Items.Add(IconItem("Search", T("search", Ink), U(28)));
        if (p.On("widgets")) tools.Items.Add(IconItem("Widgets", T("widgets", Ink), U(28)));
        if (p.On("notifications")) tools.Items.Add(IconItem("Notifications", T("notifications", Ink), U(28)));
        if (p.On("desktop")) tools.Items.Add(IconItem("Show desktop", T("desktop", Ink), U(28)));
        int toolsW = GroupWidth(tools);
        if (x + toolsW <= limit)
        {
            DrawGroup(g, x, tools);
            x += toolsW + sp;
        }
        int mediaMin = mediaWanted ? U(200) : 0;
        if (p.On("pinned-apps") && groups.Count > 0)
        {
            int slot = U(34), tpad = U(6);
            int n = Math.Min(groups.Count, (limit - x - 2 * tpad - mediaMin) / slot);
            if (n > 0)
            {
                var tasks = new FGroup { Pad = tpad, Gap = 0, Bare = true };
                for (int i = 0; i < n; i++)
                {
                    var grp = groups[i];
                    bool last = i == n - 1;
                    tasks.Items.Add(Fx(slot, (g2, r) =>
                    {
                        if (dragging && dropBefore == grp.Key)
                            using (var mark = new SolidBrush(Green))
                                g2.FillRectangle(mark, r.X - U(1), r.Y + U(3), U(2), r.Height - U(6));
                        DrawTask(g2, new Rectangle(r.X, r.Y + U(1), U(32), r.Height - U(2)), grp);
                        if (last && dragging && dropBefore == "")
                            using (var mark = new SolidBrush(Green))
                                g2.FillRectangle(mark, r.Right - U(1), r.Y + U(3), U(2), r.Height - U(6));
                    }));
                }
                int tw = GroupWidth(tasks);
                DrawGroup(g, x, tasks);
                x += tw + sp;
            }
        }
        if (mediaWanted && limit - x > U(150))
        {
            var media = new FGroup { Pad = U(10), Gap = U(6) };
            int vizW = U(70), btn = U(24);
            media.Items.Add(Fx(vizW, (g2, r) =>
            {
                vizRect = new Rectangle(r.X, r.Y + (r.Height - U(26)) / 2, r.Width, U(26));
                DrawViz(g2, vizRect);
            }));
            int fixedW = 2 * media.Pad + vizW + 3 * btn + (p.On("audio") ? U(26) : 0) + media.Gap * (p.On("audio") ? 5 : 4);
            int titleW = Math.Min(Math.Min(Math.Min(U(p.MediaWidth), U(190)), WidthOf(track, mono) + U(10)), limit - x - fixedW);
            if (titleW >= U(40))
            {
                media.Items.Add(Fx(titleW, (g2, r) =>
                {
                    var b = Rectangle.Inflate(r, 0, -U(2));
                    Hot(g2, b, "Media");
                    TextAt(g2, track, mono, b, Readable(Ink, island));
                    hits.Add(new KeyValuePair<Rectangle, string>(b, "Media"));
                }));
                foreach (string id in new[] { "Media previous", "Media play/pause", "Media next" })
                {
                    string bid = id;
                    media.Items.Add(Fx(btn, (g2, r) =>
                        IconBtn(g2, Rectangle.Inflate(r, 0, -U(2)), bid,
                                bid == "Media play/pause" && host.Providers.MediaPlaying ? Green : Ink)));
                }
                if (p.On("audio")) media.Items.Add(IconItem("Audio", T("audio", Ink), U(26)));
                DrawGroup(g, x, media);
            }
        }
        viz.Enabled = host.Providers.MediaPlaying && !vizRect.IsEmpty;
    }
    string Tip(string id)
    {
        var st = host.Stats;
        switch (id)
        {
        case "CPU": return "Processor " + st.Cpu + "%";
        case "RAM": return "Memory " + st.Ram + "%";
        case "GPUU": return "Graphics usage " + st.Gpu + "%";
        case "GPU": return "Graphics temperature";
        case "CPUT": return "Processor temperature";
        case "Battery": return "Battery " + st.Bat + "%" + (st.OnAc ? ", charging" : "");
        case "Calendar": return DateTime.Now.ToString("dddd, d MMMM yyyy");
        }
        return id;
    }
    void DrawTask(Graphics g, Rectangle r, TaskGroup grp)
    {
        string id = "Task: " + grp.Key;
        bool hot = id == hover, live = grp.Wins.Count > 0;
        Color fillColor = grp.Flash ? Mix(tile, Color.Orange, .55) : grp.Active ? tile : Mix(pill, Ink, .12);
        if (grp.Active || hot || grp.Flash)
            using (var path = Shape(r, U(host.Pref.CornerRadius)))
            using (var fill = new SolidBrush(fillColor))
            using (var edge = new Pen(Mix(fillColor, Ink, .3), Math.Max(1, U(1))))
            {
                g.FillPath(fill, path);
                g.DrawPath(edge, path);
            }
        int size = Math.Max(8, Math.Min(U(20), Math.Min(r.Width, r.Height) - U(6)));
        var box = new Rectangle(r.X + (r.Width - size) / 2, r.Y + (r.Height - size) / 2 - (live ? U(1) : 0), size, size);
        var mode = g.InterpolationMode;
        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
        g.DrawImage(grp.Icon, box);
        g.InterpolationMode = mode;
        if (live)
        {
            Color dotColor = grp.Flash ? Color.Orange : Green;
            using (var dot = new SolidBrush(dotColor))
            {
                int y = r.Bottom - U(5);
                if (grp.Wins.Count > 1)
                {
                    g.FillEllipse(dot, r.X + r.Width / 2 - U(5), y, U(4), U(4));
                    g.FillEllipse(dot, r.X + r.Width / 2 + U(1), y, U(4), U(4));
                }
                else if (grp.Active)
                    g.FillRectangle(dot, r.X + r.Width / 2 - U(5), y + U(1), U(10), U(3));
                else
                    g.FillEllipse(dot, r.X + r.Width / 2 - U(2), y, U(4), U(4));
            }
        }
        hits.Add(new KeyValuePair<Rectangle, string>(r, id));
    }
    Rectangle HitRect(string id)
    {
        foreach (var hit in hits)
            if (hit.Value == id)
                return hit.Key;
        return Rectangle.Empty;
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
            Color level = LevelColor(percent, T(WidgetOf(id), ColorTranslator.FromHtml(host.Pref.AccentColor)));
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
                                 group[i], "", icons, T(WidgetOf(group[i]), group[i] == "Start" ? Green : Ink), true);
                    }
                });
            }
        };
        var top = new List<string>();
        if (p.On("start")) top.Add("Start");
        if (p.On("task-view")) top.Add("Task view");
        if (p.On("launcher")) top.Add("Script launcher");
        top.Add("Settings");
        buttons(top.ToArray());
        if (p.On("pinned-apps") && apps.Count > 0)
            for (int start = 0; start < apps.Count; start += columns)
            {
                var group = apps.Skip(start).Take(columns).ToList();
                rows.Add(r => {
                    for (int i = 0; i < group.Count; ++i)
                    {
                        int left = r.Left + i * r.Width / group.Count;
                        int right = r.Left + (i + 1) * r.Width / group.Count;
                        DrawApp(g, new Rectangle(left, r.Top, Math.Max(1, right - left - U(2)), r.Height), group[i]);
                    }
                });
            }
        if (p.On("workspaces")) text("Workspaces", host.Workspace, T("workspaces", Ink));
        if (p.On("media"))
        {
            if (!String.IsNullOrWhiteSpace(host.Providers.MediaTitle)) text("Media", host.Providers.MediaTitle, Ink);
            buttons(new[] { "Media previous", "Media play/pause", "Media next" });
        }
        if (!String.IsNullOrWhiteSpace(host.FocusTitle)) text("Focused window", host.FocusTitle, Muted);
        // Narrow bar: label above, value below, and a thin level bar, so nothing has to be cut off.
        if (p.On("cpu")) rows.Add(r => DrawStack(g, r, "CPU", "CPU", st.Cpu < 0 ? "—" : st.Cpu + "%", T("cpu", Ink), st.Cpu));
        if (p.On("ram")) rows.Add(r => DrawStack(g, r, "RAM", "RAM", st.Ram < 0 ? "—" : st.Ram + "%", T("ram", Ink), st.Ram));
        if (p.On("cpu-temp")) rows.Add(r => DrawStack(g, r, "CPUT", "CPU°", st.CpuT >= 0 ? st.CpuT + "°" : "—", T("cpu-temp", Ink), -1));
        if (p.On("gpu") && st.Gpu >= 0) rows.Add(r => DrawStack(g, r, "GPUU", "GPU", st.Gpu + "%", T("gpu", Ink), st.Gpu));
        if (p.On("gpu-temp")) rows.Add(r => DrawStack(g, r, "GPU", "GPU°", st.GpuT >= 0 ? st.GpuT + "°" : "—", T("gpu-temp", Ink), -1));
        if (p.On("weather"))
        {
            var weather = System.Text.RegularExpressions.Regex.Match(host.Providers.WeatherText ?? "", @"-?\d+\s*°\s*[CF]?");
            text("Weather", weather.Success ? weather.Value.Replace(" ", "") : host.Providers.WeatherText, T("weather", Color.Coral));
        }
        if (p.On("battery") && st.HasBat) text("Battery", st.Bat + "%", T("battery", Ink));
        var side = new List<string>();
        if (p.On("location")) side.Add("Location");
        if (p.On("audio")) side.Add("Audio");
        if (side.Count > 0) buttons(side.ToArray());
        if (p.On("tray"))
        {
            foreach (var pin in p.PinnedTrayIcons.Where(n => !String.IsNullOrWhiteSpace(n)).Take(6))
                text("Pinned: " + pin, pin, T("tray", Ink));
            buttons(new[] { "System tray" });
        }
        if (p.On("clock")) rows.Add(r => {
            string day, time;
            try
            {
                var culture = System.Globalization.CultureInfo.GetCultureInfo(p.ClockLocale);
                day = DateTime.Now.ToString("ddd d", culture);
                time = DateTime.Now.ToString("h:mm tt", culture);
            }
            catch { day = DateTime.Now.ToString("ddd d"); time = DateTime.Now.ToString("h:mm tt"); }
            DrawStack(g, r, "Calendar", day, time, T("clock", Ink), -1);
        });
        if (p.On("power")) buttons(new[] { "Power" });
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
        if (floating)
        {
            Render();
            return;
        }
        base.OnPaint(e);
        hits.Clear();
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        if (vertical) { PaintVertical(g); return; }
        int x = U(host.Pref.HorizontalPadding), right = Width - U(host.Pref.HorizontalPadding);
        var p = host.Pref;
        var st = host.Stats;
        if (p.On("start"))
            x = Chip(g, x, U(30), "Start", "\uE782", icons, T("start", Green), true);
        if (p.On("task-view"))
            x = Chip(g, x, U(30), "Task view", "\uE7C4", icons, T("task-view", Ink), false);
        if (p.On("launcher"))
            x = Chip(g, x, U(30), "Script launcher", "\uE76C", icons, T("launcher", Ink), false);
        x = Chip(g, x, U(30), "Settings", "\uE713", icons, Ink, false);
        if (p.On("workspaces"))
        {
            string name = host.Workspace == " " ? "\u25A6" : host.Workspace;
            x = Chip(g, x, Math.Min(U(95), Math.Max(U(30), WidthOf(name, mono) + U(16))), "Workspaces", name,
                     mono, T("workspaces", Ink), true);
        }
        if (p.On("power"))
            Right(g, ref right, "Power", "\uE7E8", icons, T("power", Color.IndianRed), false);
        if (p.On("clock"))
        {
            string date = ClockText();
            int w = WidthOf(date, mono) + U(14);
            right -= w;
            var clock = new Rectangle(right, 0, w, Height);
            TextAt(g, date, mono, clock, host.Pref.ColorOf("clock").HasValue ? T("clock", Ink) : Readable(Ink, BackColor));
            hits.Add(new KeyValuePair<Rectangle, string>(clock, "Calendar"));
            right -= U(5);
        }
        if (p.On("tray"))
        {
            Right(g, ref right, "System tray", "\uE70E", icons, T("tray", Muted), false);
            foreach (var pin in p.PinnedTrayIcons.Where(n => !String.IsNullOrWhiteSpace(n)).Take(6))
                Right(g, ref right, "Pinned: " + pin, pin.Substring(0, 1), mono, T("tray", Ink), true);
        }
        if (p.On("audio"))
            Right(g, ref right, "Audio", "\uE767", icons, T("audio", Ink), true);
        if (p.On("location"))
            Right(g, ref right, "Location", "\uE707", icons,
                  T("location", host.Providers.LocationAllowed ? Ink : Muted), false);
        if (p.On("battery") && st.HasBat)
        {
            var custom = p.ColorOf("battery");
            Color level = custom.HasValue ? custom.Value : (st.Bat <= 20 && !st.OnAc ? ColorTranslator.FromHtml(p.CriticalColor) : Green);
            IconRight(g, ref right, "Battery", "battery", st.Bat + "%", "100%", custom.HasValue ? custom.Value : Ink, level,
                      st.Bat, st.OnAc);
        }
        if (p.On("weather"))
            Right(g, ref right, "Weather", host.Providers.WeatherText, mono, T("weather", Color.Coral), true);
        if (p.On("cpu-temp"))
        {
            var custom = p.ColorOf("cpu-temp");
            Color heat = custom.HasValue ? custom.Value : LevelColor(st.CpuT, Green);
            IconRight(g, ref right, "CPUT", "thermo", "CPU " + (st.CpuT >= 0 ? st.CpuT + "\u00B0C" : "\u2014"),
                      "CPU 100\u00B0C", custom.HasValue ? custom.Value : Ink, heat, st.CpuT, false);
        }
        if (p.On("gpu-temp"))
        {
            var custom = p.ColorOf("gpu-temp");
            Color heat = custom.HasValue ? custom.Value : LevelColor(st.GpuT, Green);
            IconRight(g, ref right, "GPU", "thermo", "GPU " + (st.GpuT >= 0 ? st.GpuT + "\u00B0C" : "\u2014"),
                      "GPU 100\u00B0C", custom.HasValue ? custom.Value : Ink, heat, st.GpuT, false);
        }
        if (p.On("gpu") && st.Gpu >= 0)
            Meter(g, ref right, "GPUU", st.Gpu);
        if (p.On("ram"))
            Meter(g, ref right, "RAM", st.Ram);
        if (p.On("cpu"))
            Meter(g, ref right, "CPU", st.Cpu);
        if (p.On("pinned-apps"))
        {
            foreach (var grp in groups)
            {
                if (x + U(32) > right - U(150))
                    break;
                if (dragging && dropBefore == grp.Key)
                    using (var mark = new SolidBrush(Green))
                        g.FillRectangle(mark, x - U(2), U(6), U(2), Height - U(12));
                DrawTask(g, new Rectangle(x, U(4), U(32), Height - 2 * U(4)), grp);
                x += U(34);
            }
            if (dragging && dropBefore == "")
                using (var mark = new SolidBrush(Green))
                    g.FillRectangle(mark, x - U(2), U(6), U(2), Height - U(12));
        }
        var track = host.Providers.MediaTitle.Split(new[]{" \u00B7 "}, StringSplitOptions.None)[0].Trim();
        if (p.On("media") && right - x > U(100))
        {
            var media = track.Length > 0 ? track : "";
            x = MediaTile(g, x, Math.Max(U(80), right - x - U(10)), media);
        }
        string focus = Shorten(host.FocusTitle, 20);
        bool repeatedTitle = p.On("media") && track.Length > 4 && host.FocusTitle.IndexOf(track, StringComparison.OrdinalIgnoreCase) >= 0;
        if (p.On("focused-title") && !repeatedTitle && right - x > U(100))
        {
            int width = Math.Min(right - x, Math.Min(U(180), WidthOf(focus, mono) + U(16)));
            int left = Math.Max(x, Math.Min((Width - width) / 2, right - width));
            var r = new Rectangle(left, 0, width, Height);
            TextAt(g, focus, mono, r, T("focused-title", Muted));
            hits.Add(new KeyValuePair<Rectangle, string>(r, "Focused window"));
        }
        if (p.BarCornerRadius > 0)
            using (var outline = Shape(new Rectangle(0, 0, Width - 1, Height - 1), U(p.BarCornerRadius)))
            using (var edge = new Pen(rim, Math.Max(1, U(1))))
                g.DrawPath(edge, outline);
    }
    static string Lbl(string id) { return id == "GPUU" ? "GPU" : id; }
    void Meter(Graphics g, ref int right, string name, int value)
    {
        if (host.Pref.InlineStats)
        {
            Right(g, ref right, name, Lbl(name) + " " + (value < 0 ? "—" : value + "%"), mono, Ink, true);
            return;
        }
        int width = WidthOf(Lbl(name), mono) + WidthOf("100%", mono) + U(34);
        right -= width;
        var box = new Rectangle(right, U(4), width, Height-2*U(4));
        DrawMeter(g, box, name, value);
        right -= U(3);
    }
    void DrawMeter(Graphics g, Rectangle box, string name, int value)
    {
        if (host.Pref.InlineStats)
        {
            DrawChip(g, box, name, Lbl(name) + " " + (value < 0 ? "—" : value + "%"), mono, Ink, true);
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
        TextAt(g, Lbl(name), mono, new Rectangle(box.X + U(22), box.Y, box.Width - U(26) - valueW, box.Height), Muted);
        TextAt(g, value < 0 ? "—" : value + "%", mono, new Rectangle(box.Right - valueW - U(8), box.Y, valueW, box.Height),
               Readable(Ink, pill));
        var ring = new Rectangle(box.X + U(8), box.Y + (box.Height - U(12)) / 2, U(12), U(12));
        using (var pen = new Pen(Mix(BackColor, Ink, .3), U(2)))
        {
            g.DrawEllipse(pen, ring);
            if (value > 0)
            {
                pen.Color = LevelColor(value, T(WidgetOf(name), ColorTranslator.FromHtml(host.Pref.AccentColor)));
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
    protected override void OnMouseDown(MouseEventArgs e)
    {
        base.OnMouseDown(e);
        string id = Hit(e.Location);
        dragKey = e.Button == MouseButtons.Left && id.StartsWith("Task: ") ? id.Substring(6) : "";
        dragFrom = e.Location;
        dragging = false;
        suppress = false;
    }
    protected override void OnMouseUp(MouseEventArgs e)
    {
        base.OnMouseUp(e);
        if (dragging && dragKey.Length > 0)
        {
            TaskList.Move(dragKey, dropBefore == "" ? null : dropBefore);
            RebuildGroups();
            suppress = true;
        }
        dragging = false;
        dragKey = "";
        Invalidate();
    }
    protected override void OnMouseMove(MouseEventArgs e)
    {
        if (dragKey.Length > 0 && e.Button == MouseButtons.Left)
        {
            if (!dragging && Math.Abs(e.X - dragFrom.X) > U(8))
                dragging = true;
            if (dragging)
            {
                string before = "";
                foreach (var hit in hits)
                    if (hit.Value.StartsWith("Task: ") && e.X < hit.Key.X + hit.Key.Width / 2)
                    {
                        before = hit.Value.Substring(6);
                        break;
                    }
                if (before != dropBefore)
                {
                    dropBefore = before;
                    Invalidate();
                }
                return;
            }
        }
        string id = Hit(e.Location);
        if (id != hover)
        {
            hover = id;
            tip.SetToolTip(this, id == "Media" ? host.Providers.MediaTitle : id.StartsWith("Task: ") ? TaskTip(id.Substring(6)) : Tip(id));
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
        if (Hit(e.Location) != "Audio")
            return;
        float level;
        bool muted;
        if (Volume.TryGet(out level, out muted))
        {
            Volume.SetLevel(level + (e.Delta > 0 ? .02f : -.02f));
            if (muted) Volume.SetMuted(false);
            PollVolume();
        }
        else
            OverlayHost.Keys((byte)(e.Delta > 0 ? 0xAF : 0xAE));
    }
    string TaskTip(string key)
    {
        var grp = groups.FirstOrDefault(x => x.Key == key);
        if (grp == null) return "";
        if (grp.Wins.Count == 0) return grp.Pin != null ? grp.Pin.Name : key;
        return grp.Wins.Count == 1 ? grp.Wins[0].Title : grp.Wins[0].Title + "  (+" + (grp.Wins.Count - 1) + ")";
    }
    void TaskMenu(TaskGroup grp)
    {
        var shown = grp.Wins.OrderByDescending(w => w.Seen).ToList();
        if (shown.Count > 1)
        {
            foreach (var w in shown)
            {
                var win = w;
                string label = win.Title.Length > 48 ? win.Title.Substring(0, 47) + "\u2026" : win.Title;
                Item(label, () => TaskList.Activate(win));
            }
            menu.Items.Add(new ToolStripSeparator());
        }
        if (shown.Count > 0)
        {
            var cur = shown[0];
            Item("Restore", () => TaskList.Command(cur, 0xF120));
            Item("Minimize", () => TaskList.Command(cur, 0xF020));
            Item("Maximize", () => TaskList.Command(cur, 0xF030));
            Item(shown.Count > 1 ? "Close all windows" : "Close window", () => { foreach (var w in shown) TaskList.Close(w); });
            menu.Items.Add(new ToolStripSeparator());
        }
        string target = grp.Pin != null ? grp.Pin.Link : grp.Path;
        if (target.Length > 0 && System.IO.File.Exists(target))
        {
            Item(shown.Count > 0 ? "New window" : "Open", () => PinnedApps.Launch(target));
            if (grp.Pin == null)
                Item("Pin to bar", () => {
                    host.Pref.ExtraApps = host.Pref.ExtraApps.Concat(new[] { target }).ToArray();
                    host.Pref.Save(host.Root);
                    host.SettingsChanged();
                });
            else
            {
                var pin = grp.Pin;
                Item("Hide from bar", () => {
                    host.Pref.HiddenApps = host.Pref.HiddenApps.Concat(new[] { pin.Name }).ToArray();
                    host.Pref.Save(host.Root);
                    host.SettingsChanged();
                });
            }
            Item("Show in folder", () => System.Diagnostics.Process.Start("explorer.exe", "/select,\"" + target + "\""));
        }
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
        // Clicking the top-most pixel row hides the bar for a few seconds and shows the Windows taskbar.
        if (e.Button == MouseButtons.Left && !vertical && host.Pref.DesktopPosition == "top" && e.Y < 2)
        {
            host.Tray();
            return;
        }
        string id = Hit(e.Location);
        menu.Items.Clear();
        if (e.Button == MouseButtons.Right)
        {
            // Nothing opens by itself: only the gear and a pinned app have a right-click menu.
            if (id == "Settings")
            {
                Item("Appearance and widgets", () => host.Action(4));
                Item("System stats", () => host.Action(2));
                Item("Scripts", () => host.Action(3));
                Item("Hide bar", host.ToggleCollapsed);
                Item("Auto-hide bar", host.ToggleAutoHide);
                ((ToolStripMenuItem)menu.Items[menu.Items.Count - 1]).Checked = host.AutoHide;
                Item("Hide arrow", host.ToggleHideArrow);
                ((ToolStripMenuItem)menu.Items[menu.Items.Count - 1]).Checked = host.HideArrow;
                Item("Hide overlay", host.ToggleVisibility);
                Popup(e.Location);
            }
            else if (id.StartsWith("Task: "))
            {
                var grp = groups.FirstOrDefault(x => x.Key == id.Substring(6));
                if (grp != null)
                {
                    TaskMenu(grp);
                    Popup(e.Location);
                }
            }
            return;
        }
        if (suppress)
        {
            suppress = false;
            return;
        }
        if (id.StartsWith("Task: "))
        {
            var grp = groups.FirstOrDefault(x => x.Key == id.Substring(6));
            if (grp == null)
                return;
            try
            {
                if (e.Button == MouseButtons.Middle)
                {
                    string target = grp.Pin != null ? grp.Pin.Link : grp.Path;
                    if (target.Length > 0) PinnedApps.Launch(target);
                }
                else
                    TaskList.Click(grp);
            }
            catch (Exception ex)
            {
                MessageBox.Show(ex.Message, "Hilt overlay");
            }
            return;
        }
        switch (id)
        {
        case "Settings":
            host.Action(4);
            return;
        case "Start":
            OverlayHost.Keys(0x11, 0x1B);
            return;
        case "Task view":
            OverlayHost.Keys(0x5B, 0x09);
            return;
        case "Search":
            OverlayHost.Keys(0x5B, 0x53);
            return;
        case "Widgets":
            OverlayHost.Keys(0x5B, 0x57);
            return;
        case "Notifications":
            OverlayHost.Keys(0x5B, 0x4E);
            return;
        case "Show desktop":
            TaskList.ShowDesktop();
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
            float now;
            bool silent;
            if (Volume.TryGet(out now, out silent))
            {
                VolumePopup.Toggle(RectangleToScreen(HitRect("Audio")), BackColor, Ink, T("audio", Green), rim,
                                   host.Pref.FontFamily);
                return;
            }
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
        default:
            if (id.StartsWith("Pinned: "))
                NativeTray.OpenPinned(id.Substring(8), host);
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
            PinnedApps.Changed -= ReloadApps;
            TaskList.Changed -= RebuildGroups;
            pulse.Dispose();
            viz.Dispose();
            if (work != null) work.Dispose();
            menu.Dispose();
            tip.Dispose();
            mono.Dispose();
            icons.Dispose();
        }
        if (reserved) { try { TaskbarControl.Unreserve(Handle); } catch { } reserved = false; }
        base.Dispose(disposing);
    }
    static class NativePower
    {
        [System.Runtime.InteropServices.DllImport("user32.dll")]
        internal static extern bool LockWorkStation();
    }
}
