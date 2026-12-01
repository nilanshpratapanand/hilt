using System;
using System.Drawing;
using System.Windows.Forms;
using System.IO;
using System.Linq;
using System.Diagnostics;
using System.Net.NetworkInformation;
using System.Collections.Generic;
using System.Text;

public class ScriptEntry
{
    public string Name { get; set; }
    public string File { get; set; }
    public string Arguments { get; set; }
    public override string ToString()
    {
        return Name;
    }
}

// The three panels the desktop bar opens. They share the dark kit in Ui.cs.
internal static class Panels
{
    static bool Activate(string title)
    {
        foreach (Form f in Application.OpenForms)
            if (f.Text == title)
            {
                f.Activate();
                return true;
            }
        return false;
    }
    static void Guard(Action run, string title)
    {
        try
        {
            run();
        }
        catch (Exception ex)
        {
            Notice(null, title, ex.Message);
        }
    }
    // A small dark message box.
    internal static void Notice(HiltForm owner, string title, string text)
    {
        using (var d = new HiltForm(title, 380, 190, false))
        {
            var label = new Label { Text = text, Dock = DockStyle.Fill, ForeColor = Ui.Ink, BackColor = Ui.Bg,
                                    Font = Ui.F(10f, false) };
            d.Body.Controls.Add(label);
            var ok = new Btn("OK", true) { Dock = DockStyle.Bottom };
            ok.Click += delegate { d.Close(); };
            d.Body.Controls.Add(ok);
            d.StartPosition = FormStartPosition.CenterScreen;
            if (owner != null)
                owner.Dialog(d);
            else
                d.ShowDialog();
        }
    }
    static bool Ask(HiltForm owner, string title, string text, string yes)
    {
        using (var d = new HiltForm(title, 400, 190, false))
        {
            d.StartPosition = FormStartPosition.CenterScreen;
            d.Body.Controls.Add(new Label { Text = text, Dock = DockStyle.Fill, ForeColor = Ui.Ink,
                                            BackColor = Ui.Bg, Font = Ui.F(10f, false) });
            var row = new FlowLayoutPanel { Dock = DockStyle.Bottom, Height = Ui.U(44), BackColor = Ui.Bg,
                                            FlowDirection = FlowDirection.RightToLeft };
            var ok = new Btn(yes, true);
            var no = new Btn("Cancel", false);
            row.Controls.Add(ok);
            row.Controls.Add(no);
            d.Body.Controls.Add(row);
            d.AcceptButton = null;
            ok.Click += delegate { d.DialogResult = DialogResult.OK; };
            no.Click += delegate { d.DialogResult = DialogResult.Cancel; };
            return owner.Dialog(d) == DialogResult.OK;
        }
    }
    static FlowLayoutPanel Buttons(Control parent)
    {
        var row = new FlowLayoutPanel { Dock = DockStyle.Bottom, Height = Ui.U(52), BackColor = Ui.Bg,
                                        Padding = new Padding(0, Ui.U(10), 0, 0), WrapContents = false };
        parent.Controls.Add(row);
        return row;
    }
    static Btn Button(FlowLayoutPanel row, string label, bool primary, Action run, string title)
    {
        var b = new Btn(label, primary);
        b.Margin = new Padding(0, 0, Ui.U(8), 0);
        b.Click += delegate { Guard(run, title); };
        row.Controls.Add(b);
        return b;
    }

    // ---------------------------------------------------------------- Appearance and widgets
    internal static void Settings(OverlayHost h)
    {
        const string title = "Appearance and widgets";
        if (Activate(title))
            return;
        Ui.Theme(h.Pref);
        var f = new HiltForm(title, 500, 720, false);
        f.Place(h.Pref);
        var edited = OverlayHost.Json.Deserialize<Preferences>(OverlayHost.Json.Serialize(h.Pref));
        var note = new Label { Dock = DockStyle.Bottom, Height = Ui.U(26), ForeColor = Ui.Muted, BackColor = Ui.Bg,
                               Font = Ui.F(9f, false), TextAlign = ContentAlignment.MiddleLeft,
                               Text = "Changes appear on your desktop bar and save automatically." };
        var tools = Buttons(f.Body);
        f.Body.Controls.Add(note);
        var col = Ui.Column(f.Body);
        col.BringToFront();
        ToggleRow visible = null;
        Action apply = delegate
        {
            try
            {
                edited.Validate();
                edited.Save(h.Root);
                h.Pref = OverlayHost.Json.Deserialize<Preferences>(OverlayHost.Json.Serialize(edited));
                h.SettingsChanged();
                note.ForeColor = Ui.Muted;
                note.Text = "Saved · desktop bar updated";
            }
            catch (Exception ex)
            {
                note.ForeColor = Ui.Hot;
                note.Text = "Check this setting: " + ex.Message;
            }
        };
        Action build = null;
        build = delegate
        {
            col.SuspendLayout();
            while (col.Controls.Count > 0)
                col.Controls[0].Dispose();
            Func<string, bool, Action<bool>, ToggleRow> toggle = (text, value, set) =>
            {
                var t = Ui.Add(col, new ToggleRow(text, value), Ui.U(6));
                t.Changed += delegate { set(t.Checked); apply(); };
                return t;
            };
            Ui.Add(col, new Head("Overlay"), 0);
            visible = Ui.Add(col, new ToggleRow("Show the desktop bar  (Ctrl + Alt + H)", (h.OverlayFlags() & 1) == 0),
                             Ui.U(6));
            visible.Changed += delegate { h.ToggleVisibility(); };
            var edge = Ui.Add(col, new SegRow("Position", new[] { "Top", "Bottom", "Left", "Right" },
                                              Math.Max(0, Array.IndexOf(new[] { "top", "bottom", "left", "right" },
                                                                        edited.DesktopPosition))),
                              Ui.U(6));
            edge.Changed += delegate
            {
                edited.DesktopPosition = new[] { "top", "bottom", "left", "right" }[edge.Index];
                apply();
            };
            var size = Ui.Add(col, new SliderRow("Bar size", 16, 60, edited.Height, "px"), Ui.U(6));
            size.Committed += delegate { edited.Height = size.Value; apply(); };
            var font = Ui.Add(col, new SliderRow("Font size", 8, 16, edited.FontSize, "pt"), Ui.U(6));
            font.Committed += delegate { edited.FontSize = font.Value; apply(); };
            var margin = Ui.Add(col, new SliderRow("Side margin", 0, 80, edited.HorizontalMargin, "px"), Ui.U(6));
            margin.Committed += delegate { edited.HorizontalMargin = margin.Value; apply(); };
            var barCorners = Ui.Add(col, new SliderRow("Bar corners", 0, 30, edited.BarCornerRadius, "px"), Ui.U(6));
            barCorners.Committed += delegate { edited.BarCornerRadius = barCorners.Value; apply(); };
            var edgeGap = Ui.Add(col, new SliderRow("Gap from screen edge", 0, 30, edited.EdgeGap, "px"), Ui.U(6));
            edgeGap.Committed += delegate { edited.EdgeGap = edgeGap.Value; apply(); };
            var chipCorners = Ui.Add(col, new SliderRow("Button corners", 1, 25, edited.CornerRadius, "px"), Ui.U(6));
            chipCorners.Committed += delegate { edited.CornerRadius = chipCorners.Value; apply(); };
            toggle("Follow the Windows light / dark theme", edited.FollowWindowsTheme, v => edited.FollowWindowsTheme = v);
            Func<string, Func<string>, Action<string>, ColorRow> swatch = (name, get, set) =>
            {
                var row = Ui.Add(col, new ColorRow(name, get()), Ui.U(6));
                row.Clicked += delegate
                {
                    using (var picker = new ColorDialog { Color = ColorTranslator.FromHtml(get()), FullOpen = true })
                        if (f.Dialog(picker) == DialogResult.OK)
                        {
                            set(ColorTranslator.ToHtml(picker.Color));
                            row.Hex = get();
                            row.Invalidate();
                            apply();
                            Ui.Theme(edited);
                        }
                };
                return row;
            };
            swatch("Bar color", () => edited.Background, v => edited.Background = v);
            swatch("Meter color", () => edited.AccentColor, v => edited.AccentColor = v);
            Ui.Add(col, new Head("Widgets"), 0);
            Ui.Add(col, new Label { Height = Ui.U(40), ForeColor = Ui.Muted, BackColor = Ui.Bg, Font = Ui.F(9f, false),
                                    Text = "Switch to show or hide. Click the dot to pick a colour; right-click it to go back to automatic (A)." }, 0);
            for (int index = 0; index < Preferences.WidgetIds.Length; index++)
            {
                string id = Preferences.WidgetIds[index];
                var style = edited.Widgets.First(w => w.Id == id);
                var row = Ui.Add(col, new WidgetRow(Preferences.WidgetNames[index], style.Show, style.Color), Ui.U(6));
                row.Changed += delegate { edited.SetWidget(id, row.Checked, row.Hex); apply(); };
                row.ColorClicked += delegate
                {
                    Color start = Color.White;
                    try { if (row.Hex.Length > 0) start = ColorTranslator.FromHtml(row.Hex); } catch { }
                    using (var picker = new ColorDialog { Color = start, FullOpen = true })
                        if (f.Dialog(picker) == DialogResult.OK)
                        {
                            row.Hex = ColorTranslator.ToHtml(picker.Color);
                            row.Invalidate();
                            edited.SetWidget(id, row.Checked, row.Hex);
                            apply();
                        }
                };
                row.ColorReset += delegate
                {
                    row.Hex = "";
                    row.Invalidate();
                    edited.SetWidget(id, row.Checked, "");
                    apply();
                };
            }
            Ui.Add(col, new Head("Pinned apps"), 0);
            var sync = Ui.Add(col, new ToggleRow("Sync with the Windows taskbar", edited.SyncTaskbar), Ui.U(6));
            sync.Changed += delegate
            {
                edited.SyncTaskbar = sync.Checked;
                apply();
                f.BeginInvoke((Action)build);
            };
            foreach (var app in PinnedApps.All(edited))
            {
                var pinned = app;
                var line = Ui.Add(col, new ToggleRow(pinned.Name + (pinned.Extra ? "  (added by you)" : ""),
                                                     !edited.HiddenApps.Contains(pinned.Name)), Ui.U(6));
                line.Changed += delegate
                {
                    var hidden = edited.HiddenApps.Where(n => n != pinned.Name).ToList();
                    if (!line.Checked) hidden.Add(pinned.Name);
                    edited.HiddenApps = hidden.ToArray();
                    apply();
                };
            }
            var add = Ui.Add(col, new ActionRow("Add an app to the bar"), Ui.U(6));
            add.Clicked += delegate
            {
                using (var d = new OpenFileDialog { Filter = "Apps and shortcuts|*.exe;*.lnk", Title = "Add an app to the bar" })
                    if (f.Dialog(d) == DialogResult.OK)
                    {
                        edited.ExtraApps = edited.ExtraApps.Concat(new[] { d.FileName }).ToArray();
                        apply();
                        f.BeginInvoke((Action)build);
                    }
            };
            col.ResumeLayout();
        };
        var poll = new Timer { Interval = 700 };
        poll.Tick += delegate
        {
            if (visible != null && !visible.IsDisposed)
                visible.Set((h.OverlayFlags() & 1) == 0);
        };
        f.FormClosed += delegate { poll.Dispose(); };
        build();
        poll.Start();
        Button(tools, "Import", false, () =>
        {
            using (var d = new OpenFileDialog { Filter = "Hilt widget settings|*.json" })
                if (f.Dialog(d) == DialogResult.OK)
                {
                    var p = OverlayHost.Json.Deserialize<Preferences>(File.ReadAllText(d.FileName));
                    p.Validate();
                    edited = p;
                    apply();
                    build();
                }
        }, title);
        Button(tools, "Export", false, () =>
        {
            using (var d = new SaveFileDialog { Filter = "Hilt widget settings|*.json", FileName = "hilt-widgets.json" })
                if (f.Dialog(d) == DialogResult.OK)
                    File.WriteAllText(d.FileName, OverlayHost.Json.Serialize(edited));
        }, title);
        Button(tools, "Defaults", false, () =>
        {
            edited = new Preferences();
            apply();
            build();
        }, title);
        Button(tools, "Game detection", false, () => OverlayHost.Open(Telemetry.ConfigPath), title);
        f.Show();
    }

    // ---------------------------------------------------------------- System stats
    sealed class Reading
    {
        public string Label, Value, Sub;
        public int Percent; // -1 = no bar
    }
    sealed class StatsView : Control
    {
        internal List<Reading> Cards = new List<Reading>();
        internal List<string[]> Nics = new List<string[]>();
        internal string Cpu = "";
        readonly Font small = Ui.F(8.5f, true), big = Ui.F(19f, true), body = Ui.F(9.5f, false), mono = new Font("Consolas", 9f);
        internal StatsView()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer |
                         ControlStyles.ResizeRedraw,
                     true);
            Dock = DockStyle.Fill;
        }
        static Color Level(int p)
        {
            return p >= 90 ? Ui.Hot : p >= 70 ? Ui.Warm : Ui.Accent;
        }
        protected override void OnPaint(PaintEventArgs e)
        {
            var g = e.Graphics;
            g.Clear(Ui.Bg);
            Ui.Smooth(g);
            int gap = Ui.U(10), cw = (Width - gap) / 2, ch = Ui.U(92), y = 0;
            for (int i = 0; i < Cards.Count; i++)
            {
                var c = Cards[i];
                var r = new Rectangle((i % 2) * (cw + gap), y + (i / 2) * (ch + gap), cw, ch);
                Ui.Fill(g, r, Ui.U(14), Ui.Card, Ui.Line);
                Ui.Text(g, c.Label.ToUpperInvariant(), small, Ui.Muted, new Rectangle(r.X + Ui.U(14), r.Y + Ui.U(10), r.Width, Ui.U(16)),
                        TextFormatFlags.Left);
                Ui.Text(g, c.Value, big, c.Percent >= 0 ? Level(c.Percent) : Ui.Ink,
                        new Rectangle(r.X + Ui.U(14), r.Y + Ui.U(26), r.Width - Ui.U(20), Ui.U(34)), TextFormatFlags.Left);
                if (c.Sub.Length > 0)
                    Ui.Text(g, c.Sub, body, Ui.Muted, new Rectangle(r.X + Ui.U(14), r.Y + Ui.U(26), r.Width - Ui.U(28), Ui.U(34)),
                            TextFormatFlags.Right | TextFormatFlags.VerticalCenter);
                if (c.Percent >= 0)
                {
                    var bar = new Rectangle(r.X + Ui.U(14), r.Bottom - Ui.U(18), r.Width - Ui.U(28), Ui.U(6));
                    Ui.Fill(g, bar, bar.Height / 2f, Ui.Well, Color.Transparent);
                    int w = Math.Max(bar.Height, bar.Width * Math.Min(100, c.Percent) / 100);
                    Ui.Fill(g, new Rectangle(bar.X, bar.Y, w, bar.Height), bar.Height / 2f, Level(c.Percent), Color.Transparent);
                }
            }
            y += ((Cards.Count + 1) / 2) * (ch + gap);
            if (Cpu.Length > 0)
            {
                Ui.Text(g, Cpu, body, Ui.Muted, new Rectangle(Ui.U(4), y, Width - Ui.U(8), Ui.U(24)),
                        TextFormatFlags.Left | TextFormatFlags.VerticalCenter);
                y += Ui.U(32);
            }
            foreach (var nic in Nics)
            {
                int h = Ui.U(22) * nic.Length + Ui.U(22);
                if (y + h > Height)
                    break;
                var r = new Rectangle(0, y, Width, h);
                Ui.Fill(g, r, Ui.U(14), Ui.Card, Ui.Line);
                Ui.Text(g, nic[0], Ui.F(9.5f, true), Ui.Ink, new Rectangle(r.X + Ui.U(14), r.Y + Ui.U(8), r.Width - Ui.U(28), Ui.U(20)),
                        TextFormatFlags.Left);
                for (int i = 1; i < nic.Length; i++)
                    Ui.Text(g, nic[i], mono, Ui.Muted, new Rectangle(r.X + Ui.U(14), r.Y + Ui.U(8) + Ui.U(22) * i, r.Width - Ui.U(28), Ui.U(20)),
                            TextFormatFlags.Left);
                y += h + gap;
            }
        }
    }
    internal static void Stats(OverlayHost h)
    {
        const string title = "System stats";
        if (Activate(title))
            return;
        Ui.Theme(h.Pref);
        var f = new HiltForm(title, 480, 640, true);
        f.Place(h.Pref);
        var view = new StatsView();
        var tools = Buttons(f.Body);
        f.Body.Controls.Add(view);
        view.BringToFront();
        var last = new Dictionary<string, long[]>();
        var previous = DateTime.UtcNow;
        Action refresh = delegate
        {
            var s = h.Stats;
            var cards = new List<Reading>();
            cards.Add(new Reading { Label = "Processor", Value = Percent(s.Cpu), Percent = s.Cpu,
                                    Sub = Environment.ProcessorCount + " threads" });
            cards.Add(new Reading { Label = "Memory", Value = Percent(s.Ram), Percent = s.Ram, Sub = "" });
            cards.Add(new Reading { Label = "Graphics", Value = Percent(s.Gpu), Percent = s.Gpu,
                                    Sub = s.GpuT < 0 ? "" : s.GpuT + " °C" });
            if (s.VramTotal > 0)
                cards.Add(new Reading { Label = "Video memory",
                                        Value = String.Format("{0:F1} GB", s.VramUsed),
                                        Percent = (int)Math.Round(100 * s.VramUsed / Math.Max(.1, s.VramTotal)),
                                        Sub = "of " + s.VramTotal.ToString("F1") + " GB" });
            if (s.HasBat)
                cards.Add(new Reading { Label = "Battery", Value = s.Bat + "%", Percent = 100 - s.Bat > 80 ? -1 : -1,
                                        Sub = s.OnAc ? "on AC" : "on battery" });
            view.Cards = cards;
            string cpu = "";
            using (var key = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(
                       @"HARDWARE\DESCRIPTION\System\CentralProcessor\0")) if (key != null)
                cpu = (key.GetValue("ProcessorNameString") + "").Trim() + "  ·  " + key.GetValue("~MHz") + " MHz  ·  " + Telemetry.MemoryDetails();
            view.Cpu = cpu;
            var now = DateTime.UtcNow;
            double dt = Math.Max(.1, (now - previous).TotalSeconds);
            previous = now;
            var nics = new List<string[]>();
            foreach (var nic in NetworkInterface.GetAllNetworkInterfaces().Where(
                         n => n.OperationalStatus == OperationalStatus.Up &&
                              n.NetworkInterfaceType != NetworkInterfaceType.Loopback &&
                              n.NetworkInterfaceType != NetworkInterfaceType.Tunnel))
            {
                try
                {
                    var info = nic.GetIPProperties();
                    var traffic = nic.GetIPStatistics();
                    var lines = new List<string>();
                    lines.Add(nic.Name);
                    var addrs = info.UnicastAddresses.Select(a => a.Address.ToString()).Where(a => a.IndexOf(':') < 0).ToArray();
                    if (addrs.Length > 0)
                        lines.Add(String.Join("  ", addrs));
                    long[] old;
                    if (last.TryGetValue(nic.Id, out old))
                        lines.Add(String.Format("↓ {0:N1} KiB/s   ↑ {1:N1} KiB/s",
                                                (traffic.BytesReceived - old[0]) / dt / 1024,
                                                (traffic.BytesSent - old[1]) / dt / 1024));
                    last[nic.Id] = new[] { traffic.BytesReceived, traffic.BytesSent };
                    lines.Add(String.Format("Total  ↓ {0:N1} MiB   ↑ {1:N1} MiB", traffic.BytesReceived / 1048576d,
                                            traffic.BytesSent / 1048576d));
                    nics.Add(lines.ToArray());
                }
                catch (NetworkInformationException)
                {
                }
            }
            view.Nics = nics;
            view.Invalidate();
        };
        Button(tools, "Copy", false, () =>
        {
            var sb = new StringBuilder();
            foreach (var c in view.Cards)
                sb.AppendLine(c.Label + ": " + c.Value + (c.Sub.Length > 0 ? "  (" + c.Sub + ")" : ""));
            sb.AppendLine(view.Cpu);
            foreach (var n in view.Nics)
                sb.AppendLine(String.Join("\r\n", n));
            Clipboard.SetText(sb.ToString());
        }, title);
        Button(tools, "Task Manager", false,
               () => OverlayHost.Open(Path.Combine(Environment.SystemDirectory, "Taskmgr.exe")), title);
        var timer = new Timer { Interval = 2000 };
        timer.Tick += delegate
        {
            if (f.WindowState != FormWindowState.Minimized)
                refresh();
        };
        f.FormClosed += delegate { timer.Dispose(); };
        refresh();
        timer.Start();
        f.Show();
    }
    static string Percent(int n)
    {
        return n < 0 ? "–" : n + "%";
    }

    // ---------------------------------------------------------------- Script launcher
    sealed class ScriptList : Control
    {
        internal List<ScriptEntry> Items = new List<ScriptEntry>();
        internal int Selected = -1, Offset;
        int hover = -1;
        internal event EventHandler Run, Changed;
        readonly Font name = Ui.F(10.5f, true), path = Ui.F(8.5f, false);
        internal ScriptList()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer |
                         ControlStyles.ResizeRedraw | ControlStyles.Selectable,
                     true);
            Dock = DockStyle.Fill;
            TabStop = true;
        }
        int Row { get { return Ui.U(54); } }
        protected override bool IsInputKey(Keys k)
        {
            return k == Keys.Up || k == Keys.Down || k == Keys.Enter || base.IsInputKey(k);
        }
        void Select(int i)
        {
            if (Items.Count == 0)
                return;
            Selected = Math.Max(0, Math.Min(Items.Count - 1, i));
            int visible = Math.Max(1, Height / Row);
            if (Selected < Offset)
                Offset = Selected;
            if (Selected >= Offset + visible)
                Offset = Selected - visible + 1;
            Invalidate();
            if (Changed != null)
                Changed(this, EventArgs.Empty);
        }
        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Down) Select(Selected + 1);
            else if (e.KeyCode == Keys.Up) Select(Selected - 1);
            else if (e.KeyCode == Keys.Enter && Run != null) Run(this, EventArgs.Empty);
            base.OnKeyDown(e);
        }
        protected override void OnMouseWheel(MouseEventArgs e)
        {
            Offset = Math.Max(0, Math.Min(Math.Max(0, Items.Count - Height / Row), Offset - Math.Sign(e.Delta)));
            Invalidate();
            base.OnMouseWheel(e);
        }
        protected override void OnMouseMove(MouseEventArgs e)
        {
            int i = Offset + e.Y / Row;
            i = i < Items.Count ? i : -1;
            if (i != hover)
            {
                hover = i;
                Invalidate();
            }
            base.OnMouseMove(e);
        }
        protected override void OnMouseLeave(EventArgs e) { hover = -1; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnMouseDown(MouseEventArgs e)
        {
            Focus();
            int i = Offset + e.Y / Row;
            if (i < Items.Count)
                Select(i);
            base.OnMouseDown(e);
        }
        protected override void OnDoubleClick(EventArgs e)
        {
            if (Selected >= 0 && Run != null)
                Run(this, EventArgs.Empty);
            base.OnDoubleClick(e);
        }
        protected override void OnPaint(PaintEventArgs e)
        {
            var g = e.Graphics;
            g.Clear(Ui.Bg);
            Ui.Smooth(g);
            if (Items.Count == 0)
            {
                Ui.Text(g, "Nothing here yet. Add a script or app to launch it from the bar.", Ui.F(10f, false), Ui.Muted,
                        ClientRectangle, TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.WordBreak);
                return;
            }
            for (int i = Offset; i < Items.Count && (i - Offset) * Row < Height; i++)
            {
                var r = new Rectangle(0, (i - Offset) * Row, Width, Row - Ui.U(6));
                bool sel = i == Selected;
                Ui.Fill(g, r, Ui.U(12), sel ? Ui.Raised : i == hover ? Ui.Card : Ui.Bg, sel ? Ui.Accent : (i == hover ? Ui.Line : Color.Transparent));
                var s = Items[i];
                int d = Ui.U(30);
                var badge = new Rectangle(r.X + Ui.U(12), r.Y + (r.Height - d) / 2, d, d);
                Ui.Fill(g, badge, Ui.U(9), Ui.Well, Ui.Line);
                string initial = String.IsNullOrEmpty(s.Name) ? "?" : s.Name.Substring(0, 1).ToUpperInvariant();
                Ui.Text(g, initial, Ui.F(10f, true), Ui.Accent, badge, TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter);
                Ui.Text(g, s.Name ?? "", name, Ui.Ink, new Rectangle(badge.Right + Ui.U(12), r.Y + Ui.U(6), r.Width - d - Ui.U(40), Ui.U(22)),
                        TextFormatFlags.Left);
                Ui.Text(g, s.File ?? "", path, Ui.Muted, new Rectangle(badge.Right + Ui.U(12), r.Y + Ui.U(26), r.Width - d - Ui.U(40), Ui.U(18)),
                        TextFormatFlags.Left | TextFormatFlags.PathEllipsis);
            }
        }
    }
    internal static void Launcher(OverlayHost h)
    {
        const string title = "Script launcher";
        if (Activate(title))
            return;
        Ui.Theme(h.Pref);
        var f = new HiltForm(title, 480, 560, true);
        f.Place(h.Pref);
        var file = Path.Combine(h.Root, "scripts.json");
        var scripts = File.Exists(file) ? OverlayHost.Json.Deserialize<List<ScriptEntry>>(File.ReadAllText(file))
                                        : new List<ScriptEntry>();
        var search = new Field("", "Filter scripts");
        search.Dock = DockStyle.Top;
        var list = new ScriptList();
        var tools = Buttons(f.Body);
        f.Body.Controls.Add(list);
        var spacer = new Panel { Dock = DockStyle.Top, Height = Ui.U(10), BackColor = Ui.Bg };
        f.Body.Controls.Add(spacer);
        f.Body.Controls.Add(search);
        list.BringToFront();
        Action render = delegate
        {
            list.Items = scripts.Where(s => (s.Name ?? "").IndexOf(search.Box.Text, StringComparison.CurrentCultureIgnoreCase) >= 0).ToList();
            list.Offset = 0;
            list.Selected = list.Items.Count > 0 ? 0 : -1;
            list.Invalidate();
        };
        Action save = delegate
        {
            Preferences.Atomic(file, OverlayHost.Json.Serialize(scripts));
            render();
        };
        search.Box.TextChanged += delegate { render(); };
        search.Box.KeyDown += delegate(object s, KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Down)
            {
                list.Focus();
                e.Handled = true;
            }
            else if (e.KeyCode == Keys.Enter)
                list.Focus();
        };
        EventHandler run = delegate
        {
            Guard(delegate
            {
                if (list.Selected < 0 || list.Selected >= list.Items.Count)
                    return;
                var s = list.Items[list.Selected];
                if (!File.Exists(s.File))
                    throw new FileNotFoundException("The selected script or application has moved.", s.File);
                string exe = s.File, args = s.Arguments ?? "";
                if (String.Equals(Path.GetExtension(exe), ".ps1", StringComparison.OrdinalIgnoreCase))
                {
                    args = "-NoProfile -File \"" + exe + "\" " + args;
                    exe = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe");
                }
                Process.Start(new ProcessStartInfo(exe, args) { UseShellExecute = true,
                                                                WorkingDirectory = Path.GetDirectoryName(s.File) });
                f.Close();
            }, title);
        };
        list.Run += run;
        Button(tools, "Run", true, () => run(null, EventArgs.Empty), title);
        Button(tools, "Add", false, () =>
        {
            var item = EditScript(f, null);
            if (item != null)
            {
                scripts.Add(item);
                save();
            }
        }, title);
        Button(tools, "Edit", false, () =>
        {
            if (list.Selected < 0)
                return;
            var original = list.Items[list.Selected];
            var edited = EditScript(f, original);
            if (edited != null)
            {
                scripts[scripts.IndexOf(original)] = edited;
                save();
            }
        }, title);
        var remove = Button(tools, "Remove", false, () =>
        {
            if (list.Selected < 0)
                return;
            var item = list.Items[list.Selected];
            if (Ask(f, "Remove script", "Remove " + item.Name + " from the launcher?", "Remove"))
            {
                scripts.Remove(item);
                save();
            }
        }, title);
        remove.Danger = true;
        render();
        f.Shown += delegate { search.Box.Focus(); };
        f.Show();
    }
    static ScriptEntry EditScript(HiltForm owner, ScriptEntry initial)
    {
        using (var d = new HiltForm(initial == null ? "Add script" : "Edit script", 460, 380, false))
        {
            d.StartPosition = FormStartPosition.CenterScreen;
            var col = Ui.Column(d.Body);
            var name = new Field(initial == null ? "" : initial.Name, "");
            var file = new Field(initial == null ? "" : initial.File, "");
            var args = new Field(initial == null ? "" : initial.Arguments, "");
            Ui.Add(col, new Head("Name"), 0);
            Ui.Add(col, name, Ui.U(4));
            Ui.Add(col, new Head("File"), 0);
            Ui.Add(col, file, Ui.U(4));
            Ui.Add(col, new Head("Arguments (optional)"), 0);
            Ui.Add(col, args, Ui.U(4));
            var row = Buttons(d.Body);
            col.BringToFront();
                var warn = new Label { Dock = DockStyle.Bottom, Height = Ui.U(22), ForeColor = Ui.Hot, BackColor = Ui.Bg, Font = Ui.F(9f, false) };
            d.Body.Controls.Add(warn);
            Button(row, "Save", true, () =>
            {
                if (!File.Exists(file.Box.Text) || name.Box.Text.Trim() == "")
                {
                    warn.Text = "Choose a file and enter a name.";
                    return;
                }
                d.DialogResult = DialogResult.OK;
            }, "Script");
            Button(row, "Browse", false, () =>
            {
                using (var pick = new OpenFileDialog { Title = "Choose a script or application" })
                    if (d.Dialog(pick) == DialogResult.OK)
                    {
                        file.Box.Text = pick.FileName;
                        if (name.Box.Text == "")
                            name.Box.Text = Path.GetFileNameWithoutExtension(pick.FileName);
                    }
            }, "Script");
            Button(row, "Cancel", false, () => d.DialogResult = DialogResult.Cancel, "Script");
            return owner.Dialog(d) == DialogResult.OK
                       ? new ScriptEntry { Name = name.Box.Text.Trim(), File = Path.GetFullPath(file.Box.Text),
                                           Arguments = args.Box.Text }
                       : null;
        }
    }
}
