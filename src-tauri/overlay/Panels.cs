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

internal static class Panels
{
    static Form Panel(string title, int w, int h)
    {
        var form = new Form { Text = title,
                              Width = w,
                              Height = h,
                              StartPosition = FormStartPosition.CenterScreen,
                              ShowInTaskbar = true,
                              Font = SystemFonts.MessageBoxFont,
                              MinimumSize = new Size(360, 240),
                              AutoScaleMode = AutoScaleMode.Dpi };
        return form;
    }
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
    static FlowLayoutPanel Tools(Form f)
    {
        var row = new FlowLayoutPanel { Dock = DockStyle.Bottom, AutoSize = true, Padding = new Padding(4) };
        f.Controls.Add(row);
        return row;
    }
    static void Button(FlowLayoutPanel row, string label, Action run)
    {
        var b = new Button { Text = label, AutoSize = true, FlatStyle = FlatStyle.System };
        b.Click += delegate
        {
            try
            {
                run();
            }
            catch (Exception ex)
            {
                MessageBox.Show(ex.Message, "Hilt");
            }
        };
        row.Controls.Add(b);
    }
    internal static void Settings(OverlayHost h)
    {
        const string title = "Hilt · Appearance and widgets";
        if (Activate(title))
            return;
        var form = Panel(title, 580, 620);
        var edited = OverlayHost.Json.Deserialize<Preferences>(OverlayHost.Json.Serialize(h.Pref));
        var tabs = new TabControl { Dock = DockStyle.Fill };
        var basic = new TabPage("Customize");
        var advanced = new TabPage("Advanced");
        tabs.TabPages.Add(basic);
        tabs.TabPages.Add(advanced);
        var grid = new PropertyGrid { Dock = DockStyle.Fill, SelectedObject = edited, ToolbarVisible = false };
        advanced.Controls.Add(grid);
        var list = new FlowLayoutPanel { Dock = DockStyle.Fill, FlowDirection = FlowDirection.TopDown,
            WrapContents = false, AutoScroll = true, Padding = new Padding(12) };
        basic.Controls.Add(list);
        var feedback = new Label { Text = "Changes appear on your desktop bar and save automatically.",
            Dock = DockStyle.Bottom, AutoSize = true, Padding = new Padding(8) };
        var sample = new Label { Dock = DockStyle.Top, TextAlign = ContentAlignment.MiddleCenter,
            AccessibleName = "Sample desktop bar", AutoEllipsis = true };
        form.Controls.Add(tabs);
        form.Controls.Add(sample);
        form.Controls.Add(feedback);
        Action preview = delegate {
            sample.Height = edited.Height + 12;
            sample.BackColor = ColorTranslator.FromHtml(edited.Background);
            if (edited.FollowWindowsTheme) sample.BackColor = SystemColors.Control;
            sample.ForeColor = sample.BackColor.GetBrightness() > .55 ? Color.Black : Color.White;
            var oldFont = sample.Font;
            sample.Font = new Font(edited.FontFamily, Math.Max(8, Math.Min(16, edited.FontSize)), FontStyle.Bold);
            if (oldFont != form.Font && oldFont != SystemFonts.DefaultFont) oldFont.Dispose();
            sample.Text = "Preview   " + (edited.Cpu ? "CPU 32%   " : "") +
                (edited.Memory ? "RAM 48%   " : "") + DateTime.Now.ToString(edited.ClockFormat,
                System.Globalization.CultureInfo.GetCultureInfo(edited.ClockLocale));
        };
        Action apply = delegate {
            try {
                edited.Validate();
                edited.Save(h.Root);
                h.Pref = OverlayHost.Json.Deserialize<Preferences>(OverlayHost.Json.Serialize(edited));
                h.SettingsChanged();
                preview();
                feedback.Text = "Saved · Desktop bar updated";
            } catch (Exception ex) { feedback.Text = "Check this setting: " + ex.Message; }
        };
        Action rebuild = delegate {
            while (list.Controls.Count > 0) list.Controls[0].Dispose();
            var toggle = new Button { AutoSize = true };
            Action sync = delegate {
                int flags = h.OverlayFlags();
                toggle.Text = ((flags & 1) == 0 ? "Hide overlay" : "Show overlay") +
                    ((flags & 2) == 0 ? "  (keyboard shortcut unavailable)" : "  (Ctrl + Alt + H)");
            };
            sync();
            toggle.Click += delegate { h.ToggleVisibility(); sync(); };
            list.Controls.Add(toggle);
            var poll = new Timer { Interval = 700 };
            poll.Tick += delegate { sync(); };
            poll.Start();
            toggle.Disposed += delegate { poll.Dispose(); };
            Action<string, bool, Action<bool>> check = (text, value, change) => {
                var box = new CheckBox { Text = text, Checked = value, AutoSize = true };
                box.CheckedChanged += delegate { change(box.Checked); apply(); grid.Refresh(); };
                list.Controls.Add(box);
            };
            var height = new NumericUpDown { Minimum = 22, Maximum = 60, Value = edited.Height, Width = 72 };
            list.Controls.Add(new Label {Text = "Bar size (smaller values narrow the side bar)", AutoSize = true});
            list.Controls.Add(height);
            height.ValueChanged += delegate { edited.Height = (int)height.Value; apply(); grid.Refresh(); };
            check("Use Windows theme", edited.FollowWindowsTheme, v => edited.FollowWindowsTheme = v);
            var colors = new FlowLayoutPanel { AutoSize = true };
            list.Controls.Add(colors);
            Action<string, Func<string>, Action<string>> swatch = (name, get, set) => {
                Button(colors, name, () => {
                    using (var picker = new ColorDialog { Color = ColorTranslator.FromHtml(get()), FullOpen = true })
                        if (picker.ShowDialog(form) == DialogResult.OK) {
                            set(ColorTranslator.ToHtml(picker.Color)); apply(); grid.Refresh();
                        }
                });
            };
            swatch("Bar color", () => edited.Background, v => edited.Background = v);
            swatch("Meter color", () => edited.AccentColor, v => edited.AccentColor = v);
            list.Controls.Add(new Label {Text = "Show on the desktop bar", AutoSize = true, Padding = new Padding(0,8,0,2)});
            check("Processor usage", edited.Cpu, v => edited.Cpu = v);
            check("Memory usage", edited.Memory, v => edited.Memory = v);
            check("Graphics temperature", edited.Gpu, v => edited.Gpu = v);
            check("Battery level", edited.Battery, v => edited.Battery = v);
            check("System tray", edited.Tray, v => edited.Tray = v);
            check("Workspaces", edited.Workspaces, v => edited.Workspaces = v);
            check("Now playing", edited.Media, v => edited.Media = v);
            check("Weather", edited.Weather, v => edited.Weather = v);
        };
        grid.PropertyValueChanged += delegate { apply(); };
        tabs.SelectedIndexChanged += delegate { if (tabs.SelectedTab == basic) rebuild(); };
        rebuild();
        preview();
        var row = Tools(form);
        Button(row, "Import",
               () =>
               {
                   using (var d = new OpenFileDialog {
                       Filter = "Hilt widget settings|*.json"
                   }) if (d.ShowDialog(form) == DialogResult.OK)
                   {
                       var p = OverlayHost.Json.Deserialize<Preferences>(File.ReadAllText(d.FileName));
                       p.Validate();
                       edited = p;
                       grid.SelectedObject = p; apply(); rebuild();
                   }
               });
        Button(row, "Export",
               () =>
               {
                   using (var d =
                              new SaveFileDialog { Filter = "Hilt widget settings|*.json",
                                                   FileName = "hilt-widgets.json" }) if (d.ShowDialog(form) ==
                                                                                         DialogResult.OK)
                       File.WriteAllText(d.FileName, OverlayHost.Json.Serialize(edited));
               });
        Button(row, "Defaults",
               () =>
               {
                   edited = new Preferences();
                   grid.SelectedObject = edited; apply(); rebuild();
               });
        Button(row, "Game detection", () => OverlayHost.Open(Telemetry.ConfigPath));
        form.Show();
    }
    internal static void Stats(OverlayHost h)
    {
        const string title = "Hilt · System stats";
        if (Activate(title))
            return;
        var f = Panel(title, 530, 510);
        var box = new TextBox { ReadOnly = true,
                                Multiline = true,
                                Dock = DockStyle.Fill,
                                ScrollBars = ScrollBars.Vertical,
                                Font = new Font("Consolas", 10),
                                BackColor = Color.FromArgb(26, 30, 36),
                                ForeColor = Color.Gainsboro };
        f.Controls.Add(box);
        var row = Tools(f);
        Button(row, "Copy", () => Clipboard.SetText(box.Text));
        Button(row, "Task Manager",
               () => OverlayHost.Open(Path.Combine(Environment.SystemDirectory, "Taskmgr.exe")));
        var last = new Dictionary<string, long[]>();
        var previous = DateTime.UtcNow;
        Action refresh = delegate
        {
            var s = h.Stats;
            var sb = new StringBuilder();
            sb.AppendFormat("CPU     {0}   ·   {1} logical processors\r\n", Percent(s.Cpu),
                            Environment.ProcessorCount);
            using (var cpu = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(
                       @"HARDWARE\DESCRIPTION\System\CentralProcessor\0")) if (cpu != null)
                sb.AppendFormat("{0}   {1} MHz\r\n", cpu.GetValue("ProcessorNameString"), cpu.GetValue("~MHz"));
            sb.AppendFormat("RAM     {0}   ·   {1}\r\n", Percent(s.Ram), Telemetry.MemoryDetails());
            sb.AppendFormat("GPU     {0}   ·   {1}\r\n", Percent(s.Gpu),
                            s.GpuT < 0 ? "Temperature unavailable" : s.GpuT + " °C");
            if (s.VramTotal > 0)
                sb.AppendFormat("VRAM    {0:F1} / {1:F1} GiB\r\n", s.VramUsed, s.VramTotal);
            if (s.HasBat)
                sb.AppendFormat("Battery {0}%  {1}\r\n", s.Bat, s.OnAc ? "on AC" : "on battery");
            var now = DateTime.UtcNow;
            double dt = Math.Max(.1, (now - previous).TotalSeconds);
            previous = now;
            foreach (var nic in NetworkInterface.GetAllNetworkInterfaces().Where(
                         n => n.OperationalStatus == OperationalStatus.Up &&
                              n.NetworkInterfaceType != NetworkInterfaceType.Loopback))
            {
                try
                {
                    var info = nic.GetIPProperties();
                    var traffic = nic.GetIPStatistics();
                    sb.AppendFormat("\r\n{0}\r\n", nic.Name);
                    sb.AppendLine(
                        String.Join("  ", info.UnicastAddresses.Select(a => a.Address.ToString()).ToArray()));
                    sb.AppendLine("MAC " + nic.GetPhysicalAddress() + "   DNS " +
                                  String.Join(", ", info.DnsAddresses.Select(a => a.ToString()).ToArray()));
                    long[] old;
                    if (last.TryGetValue(nic.Id, out old))
                        sb.AppendFormat("Receive {0:N1} KiB/s   Transmit {1:N1} KiB/s\r\n",
                                        (traffic.BytesReceived - old[0]) / dt / 1024,
                                        (traffic.BytesSent - old[1]) / dt / 1024);
                    last[nic.Id] = new[] { traffic.BytesReceived, traffic.BytesSent };
                    sb.AppendFormat("Total   ↓ {0:N1} MiB   ↑ {1:N1} MiB\r\n", traffic.BytesReceived / 1048576d,
                                    traffic.BytesSent / 1048576d);
                }
                catch (NetworkInformationException)
                {
                }
            }
            if (box.Text != sb.ToString())
                box.Text = sb.ToString();
        };
        var timer = new Timer { Interval = 3000 };
        timer.Tick += delegate
        {
            if (f.WindowState != FormWindowState.Minimized)
                refresh();
        };
        f.FormClosed += delegate
        {
            timer.Dispose();
            box.Font.Dispose();
        };
        refresh();
        timer.Start();
        f.Show();
    }
    static string Percent(int n)
    {
        return n < 0 ? "Unavailable" : n + "%";
    }
    internal static void Launcher(OverlayHost h)
    {
        const string title = "Hilt · Script launcher";
        if (Activate(title))
            return;
        var f = Panel(title, 540, 400);
        var file = Path.Combine(h.Root, "scripts.json");
        var scripts = File.Exists(file)
                          ? OverlayHost.Json.Deserialize<List<ScriptEntry>>(File.ReadAllText(file))
                          : new List<ScriptEntry>();
        var list = new ListBox { Dock = DockStyle.Fill, IntegralHeight = false };
        f.Controls.Add(list);
        var search = new TextBox { Dock = DockStyle.Top, AccessibleName = "Filter scripts" };
        f.Controls.Add(search);
        Action render = delegate
        {
            list.Items.Clear();
            foreach (var s in scripts)
                if ((s.Name ?? "").IndexOf(search.Text, StringComparison.CurrentCultureIgnoreCase) >= 0)
                    list.Items.Add(s);
            if (list.Items.Count > 0)
                list.SelectedIndex = 0;
        };
        Action save = delegate
        {
            Preferences.Atomic(file, OverlayHost.Json.Serialize(scripts));
            render();
        };
        search.TextChanged += delegate
        {
            render();
        };
        Action run = delegate
        {
            var s = list.SelectedItem as ScriptEntry;
            if (s == null)
                return;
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
        };
        var row = Tools(f);
        Button(row, "Run", run);
        Button(row, "Add",
               () =>
               {
                   var item = EditScript(null);
                   if (item != null)
                   {
                       scripts.Add(item);
                       save();
                   }
               });
        Button(row, "Edit",
               () =>
               {
                   var original = list.SelectedItem as ScriptEntry;
                   if (original == null)
                       return;
                   var edited = EditScript(original);
                   if (edited != null)
                   {
                       scripts[scripts.IndexOf(original)] = edited;
                       save();
                   }
               });
        Button(row, "Remove",
               () =>
               {
                   var item = list.SelectedItem as ScriptEntry;
                   if (item != null && MessageBox.Show("Remove " + item.Name + " from the launcher?", title,
                                                       MessageBoxButtons.OKCancel) == DialogResult.OK)
                   {
                       scripts.Remove(item);
                       save();
                   }
               });
        list.DoubleClick += delegate
        {
            try
            {
                run();
            }
            catch (Exception ex)
            {
                MessageBox.Show(ex.Message, title);
            }
        };
        render();
        f.Show();
        search.Focus();
    }
    static ScriptEntry EditScript(ScriptEntry initial)
    {
        using (var f = Panel("Hilt · Script", 470, 300))
        {
            var grid =
                new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 2, Padding = new Padding(10) };
            grid.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
            grid.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
            f.Controls.Add(grid);
            var name = Field(grid, "Name", initial == null ? "" : initial.Name, 0);
            var file = Field(grid, "File", initial == null ? "" : initial.File, 1);
            var args = Field(grid, "Arguments", initial == null ? "" : initial.Arguments, 2);
            var row = Tools(f);
            Button(row, "Browse",
                   () =>
                   {
                       using (var d = new OpenFileDialog {
                           Title = "Choose a script or application"
                       }) if (d.ShowDialog(f) == DialogResult.OK)
                       {
                           file.Text = d.FileName;
                           if (name.Text == "")
                               name.Text = Path.GetFileNameWithoutExtension(file.Text);
                       }
                   });
            Button(row, "Save",
                   () =>
                   {
                       if (!File.Exists(file.Text) || name.Text.Trim() == "")
                           throw new InvalidOperationException("Choose a file and enter a name.");
                       f.DialogResult = DialogResult.OK;
                   });
            return f.ShowDialog() == DialogResult.OK
                       ? new ScriptEntry { Name = name.Text.Trim(), File = Path.GetFullPath(file.Text),
                                           Arguments = args.Text }
                       : null;
        }
    }
    static TextBox Field(TableLayoutPanel grid, string label, string value, int row)
    {
        grid.Controls.Add(new Label { Text = label, AutoSize = true }, 0, row);
        var box = new TextBox { Text = value, Dock = DockStyle.Top };
        grid.Controls.Add(box, 1, row);
        return box;
    }
}
