using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Runtime.InteropServices;
using System.Windows.Forms;

// Small dark UI kit for the desktop panels (stats, launcher, settings). Everything is painted by hand so the
// panels match the bar instead of looking like stock Windows dialogs. Kept to C# 5 for the bundled compiler.
internal static class Ui
{
    internal static Color Bg = Color.FromArgb(21, 23, 26), Card = Color.FromArgb(30, 33, 37),
                          Raised = Color.FromArgb(40, 44, 50), Hover = Color.FromArgb(52, 57, 64),
                          Well = Color.FromArgb(13, 15, 17), Line = Color.FromArgb(46, 50, 57),
                          Ink = Color.FromArgb(233, 235, 238), Muted = Color.FromArgb(154, 161, 171),
                          Accent = Color.FromArgb(200, 240, 49), AccentInk = Color.FromArgb(18, 20, 8),
                          Hot = Color.FromArgb(242, 84, 91), Warm = Color.FromArgb(242, 184, 75);
    internal static float Scale = 1f;
    [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr h, int attr, ref int value, int size);
    [DllImport("uxtheme.dll", CharSet = CharSet.Unicode)] static extern int SetWindowTheme(IntPtr h, string a, string b);

    static double Light(Color c)
    {
        Func<double, double> lin = v => v <= .04045 ? v / 12.92 : Math.Pow((v + .055) / 1.055, 2.4);
        return .2126 * lin(c.R / 255.0) + .7152 * lin(c.G / 255.0) + .0722 * lin(c.B / 255.0);
    }
    internal static void Theme(Preferences p)
    {
        try
        {
            Accent = ColorTranslator.FromHtml(p.AccentColor);
        }
        catch
        {
        }
        AccentInk = Light(Accent) > .3 ? Color.FromArgb(18, 20, 8) : Color.White;
        using (var g = Graphics.FromHwnd(IntPtr.Zero))
            Scale = g.DpiX / 96f;
    }
    internal static int U(float v)
    {
        return (int)Math.Round(v * Scale);
    }
    internal static Font F(float pt, bool bold)
    {
        return new Font("Segoe UI", pt, bold ? FontStyle.Bold : FontStyle.Regular, GraphicsUnit.Point);
    }
    internal static Color Mix(Color a, Color b, double t)
    {
        return Color.FromArgb((int)(a.R + (b.R - a.R) * t), (int)(a.G + (b.G - a.G) * t),
                              (int)(a.B + (b.B - a.B) * t));
    }
    internal static GraphicsPath Round(RectangleF r, float rad)
    {
        var p = new GraphicsPath();
        float d = Math.Min(rad * 2, Math.Min(r.Width, r.Height));
        if (d <= 0)
        {
            p.AddRectangle(r);
            return p;
        }
        p.AddArc(r.X, r.Y, d, d, 180, 90);
        p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
        p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
        p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
        p.CloseFigure();
        return p;
    }
    internal static void Fill(Graphics g, RectangleF r, float rad, Color fill, Color line)
    {
        using (var path = Round(r, rad))
        {
            using (var b = new SolidBrush(fill))
                g.FillPath(b, path);
            if (line.A > 0)
                using (var pen = new Pen(line, 1f))
                    g.DrawPath(pen, path);
        }
    }
    internal static void Smooth(Graphics g)
    {
        g.SmoothingMode = SmoothingMode.AntiAlias;
        g.PixelOffsetMode = PixelOffsetMode.Half;
    }
    internal static void Text(Graphics g, string s, Font f, Color c, Rectangle r, TextFormatFlags fl)
    {
        TextRenderer.DrawText(g, s, f, r, c, fl | TextFormatFlags.NoPrefix | TextFormatFlags.EndEllipsis);
    }
    internal static void DarkWindow(IntPtr h)
    {
        try
        {
            int on = 1, round = 2, border = Line.R | (Line.G << 8) | (Line.B << 16);
            DwmSetWindowAttribute(h, 20, ref on, 4);     // dark title/scroll chrome
            DwmSetWindowAttribute(h, 33, ref round, 4);  // rounded corners (Windows 11)
            DwmSetWindowAttribute(h, 34, ref border, 4); // border colour
        }
        catch
        {
        }
    }
    internal static void DarkScroll(Control c)
    {
        try
        {
            SetWindowTheme(c.Handle, "DarkMode_Explorer", null);
        }
        catch
        {
        }
    }
    // Dark look for the bar's right-click and chip menus (the stock one is plain white).
    internal sealed class MenuColors : ProfessionalColorTable
    {
        public override Color ToolStripDropDownBackground { get { return Card; } }
        public override Color MenuBorder { get { return Line; } }
        public override Color MenuItemBorder { get { return Hover; } }
        public override Color MenuItemSelected { get { return Hover; } }
        public override Color MenuItemSelectedGradientBegin { get { return Hover; } }
        public override Color MenuItemSelectedGradientEnd { get { return Hover; } }
        public override Color ImageMarginGradientBegin { get { return Card; } }
        public override Color ImageMarginGradientMiddle { get { return Card; } }
        public override Color ImageMarginGradientEnd { get { return Card; } }
        public override Color SeparatorDark { get { return Line; } }
        public override Color SeparatorLight { get { return Line; } }
    }
    internal sealed class MenuRenderer : ToolStripProfessionalRenderer
    {
        internal MenuRenderer() : base(new MenuColors()) { RoundedEdges = false; }
        protected override void OnRenderToolStripBackground(ToolStripRenderEventArgs e)
        {
            using (var b = new SolidBrush(Card))
                e.Graphics.FillRectangle(b, e.AffectedBounds);
        }
        protected override void OnRenderToolStripBorder(ToolStripRenderEventArgs e)
        {
            using (var pen = new Pen(Line))
                e.Graphics.DrawRectangle(pen, 0, 0, e.ToolStrip.Width - 1, e.ToolStrip.Height - 1);
        }
        protected override void OnRenderMenuItemBackground(ToolStripItemRenderEventArgs e)
        {
            if (!e.Item.Selected || !e.Item.Enabled)
                return;
            Smooth(e.Graphics);
            Fill(e.Graphics, new RectangleF(3, 1, e.Item.Width - 6, e.Item.Height - 2), 5, Hover, Color.Transparent);
        }
        protected override void OnRenderItemText(ToolStripItemTextRenderEventArgs e)
        {
            e.TextColor = e.Item.Enabled ? Ink : Muted;
            base.OnRenderItemText(e);
        }
        protected override void OnRenderArrow(ToolStripArrowRenderEventArgs e)
        {
            e.ArrowColor = Muted;
            base.OnRenderArrow(e);
        }
        protected override void OnRenderSeparator(ToolStripSeparatorRenderEventArgs e)
        {
            using (var pen = new Pen(Line))
                e.Graphics.DrawLine(pen, 8, e.Item.Height / 2, e.Item.Width - 8, e.Item.Height / 2);
        }
    }
    internal static void StyleMenu(ContextMenuStrip m)
    {
        m.Renderer = new MenuRenderer();
        m.BackColor = Card;
        m.ForeColor = Ink;
        m.Font = F(9.5f, false);
        m.Opened += delegate { DarkWindow(m.Handle); };
    }
    // A vertical stack that resizes its children to its width.
    internal static FlowLayoutPanel Column(Control parent)
    {
        var col = new FlowLayoutPanel { Dock = DockStyle.Fill, FlowDirection = FlowDirection.TopDown,
                                        WrapContents = false, AutoScroll = true, BackColor = Bg,
                                        Padding = new Padding(0) };
        Action fit = delegate
        {
            foreach (Control c in col.Controls)
                c.Width = Math.Max(10, col.ClientSize.Width - c.Margin.Horizontal);
        };
        col.Resize += delegate { fit(); };
        col.ControlAdded += delegate(object s, ControlEventArgs e) { e.Control.Width =
            Math.Max(10, col.ClientSize.Width - e.Control.Margin.Horizontal); };
        parent.Controls.Add(col);
        col.HandleCreated += delegate { DarkScroll(col); };
        return col;
    }
    internal static T Add<T>(FlowLayoutPanel col, T c, int gap) where T : Control
    {
        c.Margin = new Padding(0, 0, 0, gap);
        col.Controls.Add(c);
        return c;
    }
}

internal class HiltForm : Form
{
    readonly bool blur;
    Rectangle close;
    bool closeHot;
    internal bool Quiet;
    internal readonly Panel Body;
    int head;
    internal HiltForm(string title, int w, int h, bool dismissOnBlur)
    {
        blur = dismissOnBlur;
        Text = title;
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.Manual;
        ShowInTaskbar = false;
        TopMost = true;
        DoubleBuffered = true;
        KeyPreview = true;
        AutoScaleMode = AutoScaleMode.None;
        BackColor = Ui.Bg;
        ForeColor = Ui.Ink;
        Font = Ui.F(9.5f, false);
        head = Ui.U(52);
        ClientSize = new Size(Ui.U(w), Ui.U(h));
        Body = new Panel { Dock = DockStyle.Fill, BackColor = Ui.Bg,
                           Padding = new Padding(Ui.U(16), 0, Ui.U(16), Ui.U(16)) };
        Padding = new Padding(0, head, 0, 0);
        Controls.Add(Body);
        close = new Rectangle(ClientSize.Width - Ui.U(44), Ui.U(10), Ui.U(32), Ui.U(32));
    }
    protected override CreateParams CreateParams
    {
        get
        {
            var cp = base.CreateParams;
            cp.ClassStyle |= 0x20000; // soft drop shadow
            return cp;
        }
    }
    // Opens beside the bar: under it when the bar is on top, above it when it is at the bottom.
    internal void Place(Preferences pref)
    {
        var area = Screen.FromPoint(Cursor.Position).WorkingArea;
        int bar = Ui.U(Math.Max(22, Math.Min(60, pref.Height)) + 14);
        int x = Math.Max(area.Left + 8, Math.Min(Cursor.Position.X - Width / 2, area.Right - Width - 8));
        int y = pref.DesktopPosition == "bottom" ? area.Bottom - bar - Height : area.Top + bar;
        if (pref.DesktopPosition == "left")
        {
            x = area.Left + bar + 8;
            y = Math.Max(area.Top + 8, Math.Min(Cursor.Position.Y - Height / 2, area.Bottom - Height - 8));
        }
        else if (pref.DesktopPosition == "right")
        {
            x = area.Right - bar - Width - 8;
            y = Math.Max(area.Top + 8, Math.Min(Cursor.Position.Y - Height / 2, area.Bottom - Height - 8));
        }
        y = Math.Max(area.Top + 8, Math.Min(y, area.Bottom - Height - 8));
        Location = new Point(x, y);
    }
    protected override void OnShown(EventArgs e)
    {
        Ui.DarkWindow(Handle);
        base.OnShown(e);
        Activate();
        Opacity = 0;
        var t = new Timer { Interval = 15 };
        t.Tick += delegate
        {
            Opacity = Math.Min(1, Opacity + .2);
            if (Opacity >= 1)
            {
                t.Stop();
                t.Dispose();
            }
        };
        t.Start();
    }
    protected override void OnDeactivate(EventArgs e)
    {
        base.OnDeactivate(e);
        if (blur && !Quiet)
            BeginInvoke(new Action(delegate
            {
                if (!Quiet && !IsDisposed && !ContainsFocus && ActiveForm == null)
                    Close();
            }));
    }
    protected override bool ProcessCmdKey(ref Message msg, Keys keyData)
    {
        if (keyData == Keys.Escape)
        {
            Close();
            return true;
        }
        return base.ProcessCmdKey(ref msg, keyData);
    }
    protected override void WndProc(ref Message m)
    {
        if (m.Msg == 0x84) // WM_NCHITTEST: the header drags the panel
        {
            var p = PointToClient(new Point((short)(m.LParam.ToInt64() & 0xFFFF),
                                            (short)((m.LParam.ToInt64() >> 16) & 0xFFFF)));
            if (p.Y >= 0 && p.Y < head && !close.Contains(p))
            {
                m.Result = (IntPtr)2;
                return;
            }
        }
        base.WndProc(ref m);
    }
    protected override void OnMouseMove(MouseEventArgs e)
    {
        bool over = close.Contains(e.Location);
        if (over != closeHot)
        {
            closeHot = over;
            Invalidate(close);
        }
        base.OnMouseMove(e);
    }
    protected override void OnMouseLeave(EventArgs e)
    {
        closeHot = false;
        Invalidate(close);
        base.OnMouseLeave(e);
    }
    protected override void OnMouseClick(MouseEventArgs e)
    {
        if (close.Contains(e.Location))
            Close();
        base.OnMouseClick(e);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        Ui.Smooth(g);
        using (var pen = new Pen(Ui.Line))
            g.DrawRectangle(pen, 0, 0, Width - 1, Height - 1);
        using (var b = new SolidBrush(Ui.Accent))
            g.FillEllipse(b, Ui.U(18), head / 2 - Ui.U(4), Ui.U(8), Ui.U(8));
        using (var f = Ui.F(11f, true))
            Ui.Text(g, Text, f, Ui.Ink, new Rectangle(Ui.U(34), 0, Width - Ui.U(90), head),
                    TextFormatFlags.VerticalCenter | TextFormatFlags.Left);
        if (closeHot)
            Ui.Fill(g, close, Ui.U(8), Ui.Hover, Color.Transparent);
        using (var f = new Font("Segoe MDL2 Assets", 10f))
            Ui.Text(g, "", f, closeHot ? Ui.Ink : Ui.Muted, close,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter);
        using (var pen = new Pen(Ui.Line))
            g.DrawLine(pen, 0, head - 1, Width, head - 1);
        base.OnPaint(e);
    }
    // Runs a dialog from this panel without the panel treating the focus loss as a click outside.
    internal DialogResult Dialog(Form dialog)
    {
        Quiet = true;
        try
        {
            return dialog.ShowDialog(this);
        }
        finally
        {
            Quiet = false;
        }
    }
    internal DialogResult Dialog(CommonDialog dialog)
    {
        Quiet = true;
        try
        {
            return dialog.ShowDialog(this);
        }
        finally
        {
            Quiet = false;
        }
    }
}

internal class Btn : Control
{
    bool hot, down;
    internal bool Primary, Danger;
    internal Btn(string text, bool primary)
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer |
                     ControlStyles.ResizeRedraw | ControlStyles.Selectable | ControlStyles.StandardClick,
                 true);
        Text = text;
        Primary = primary;
        Font = Ui.F(9.5f, true);
        Cursor = Cursors.Hand;
        TabStop = true;
        Size = new Size(TextRenderer.MeasureText(text, Font).Width + Ui.U(36), Ui.U(38));
    }
    protected override void OnMouseEnter(EventArgs e) { hot = true; Invalidate(); base.OnMouseEnter(e); }
    protected override void OnMouseLeave(EventArgs e) { hot = down = false; Invalidate(); base.OnMouseLeave(e); }
    protected override void OnMouseDown(MouseEventArgs e) { down = true; Focus(); Invalidate(); base.OnMouseDown(e); }
    protected override void OnMouseUp(MouseEventArgs e) { down = false; Invalidate(); base.OnMouseUp(e); }
    protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
    protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }
    protected override bool IsInputKey(Keys k) { return k == Keys.Enter || k == Keys.Space || base.IsInputKey(k); }
    protected override void OnKeyDown(KeyEventArgs e)
    {
        if (e.KeyCode == Keys.Space || e.KeyCode == Keys.Enter)
        {
            OnClick(EventArgs.Empty);
            e.Handled = true;
        }
        base.OnKeyDown(e);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.Clear(Parent != null ? Parent.BackColor : Ui.Bg);
        Ui.Smooth(g);
        Color fill = Primary ? (down ? Ui.Mix(Ui.Accent, Color.Black, .2) : hot ? Ui.Mix(Ui.Accent, Color.White, .15) : Ui.Accent)
                             : Danger ? (hot ? Color.FromArgb(70, 34, 37) : Color.FromArgb(52, 28, 30))
                                      : (down ? Ui.Card : hot ? Ui.Hover : Ui.Raised);
        Color ink = Primary ? Ui.AccentInk : Danger ? Color.FromArgb(255, 155, 155) : Ui.Ink;
        Ui.Fill(g, new RectangleF(.5f, .5f, Width - 1, Height - 1), Height / 2f, fill,
                Primary ? Color.Transparent : Ui.Line);
        if (Focused && ShowFocusCues)
            using (var pen = new Pen(Ui.Accent, 2f))
            using (var path = Ui.Round(new RectangleF(2, 2, Width - 4, Height - 4), Height / 2f))
                g.DrawPath(pen, path);
        Ui.Text(g, Text, Font, ink, ClientRectangle, TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter);
    }
}

internal class ToggleRow : Control
{
    bool hot;
    internal bool Checked;
    internal event EventHandler Changed;
    internal ToggleRow(string text, bool on)
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer |
                     ControlStyles.ResizeRedraw | ControlStyles.Selectable,
                 true);
        Text = text;
        Checked = on;
        Font = Ui.F(10f, false);
        Cursor = Cursors.Hand;
        TabStop = true;
        Height = Ui.U(44);
    }
    internal void Set(bool on)
    {
        if (on == Checked)
            return;
        Checked = on;
        Invalidate();
    }
    protected override void OnMouseEnter(EventArgs e) { hot = true; Invalidate(); base.OnMouseEnter(e); }
    protected override void OnMouseLeave(EventArgs e) { hot = false; Invalidate(); base.OnMouseLeave(e); }
    protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
    protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }
    protected override bool IsInputKey(Keys k) { return k == Keys.Space || k == Keys.Enter || base.IsInputKey(k); }
    void Flip()
    {
        Checked = !Checked;
        Invalidate();
        if (Changed != null)
            Changed(this, EventArgs.Empty);
    }
    protected override void OnClick(EventArgs e) { Flip(); base.OnClick(e); }
    protected override void OnKeyDown(KeyEventArgs e)
    {
        if (e.KeyCode == Keys.Space || e.KeyCode == Keys.Enter)
        {
            Flip();
            e.Handled = true;
        }
        base.OnKeyDown(e);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.Clear(Parent != null ? Parent.BackColor : Ui.Bg);
        Ui.Smooth(g);
        Ui.Fill(g, new RectangleF(.5f, .5f, Width - 1, Height - 1), Ui.U(12), hot ? Ui.Raised : Ui.Card,
                Focused && ShowFocusCues ? Ui.Accent : Ui.Line);
        Ui.Text(g, Text, Font, Ui.Ink, new Rectangle(Ui.U(16), 0, Width - Ui.U(90), Height),
                TextFormatFlags.VerticalCenter | TextFormatFlags.Left);
        int tw = Ui.U(40), th = Ui.U(22), tx = Width - tw - Ui.U(16), ty = (Height - th) / 2;
        Ui.Fill(g, new RectangleF(tx, ty, tw, th), th / 2f, Checked ? Ui.Accent : Color.FromArgb(62, 67, 75),
                Color.Transparent);
        int k = th - Ui.U(8);
        using (var b = new SolidBrush(Checked ? Ui.AccentInk : Color.FromArgb(205, 208, 214)))
            g.FillEllipse(b, tx + (Checked ? tw - k - Ui.U(4) : Ui.U(4)), ty + Ui.U(4), k, k);
    }
}

internal class SliderRow : Control
{
    readonly int min, max;
    readonly string unit;
    bool drag;
    internal int Value;
    internal event EventHandler Changed, Committed;
    internal SliderRow(string label, int lo, int hi, int value, string unitText)
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer |
                     ControlStyles.ResizeRedraw,
                 true);
        Text = label;
        min = lo;
        max = hi;
        unit = unitText;
        Value = Math.Max(lo, Math.Min(hi, value));
        Font = Ui.F(10f, false);
        Cursor = Cursors.Hand;
        Height = Ui.U(60);
    }
    Rectangle Track
    {
        get { return new Rectangle(Ui.U(18), Height - Ui.U(18), Width - Ui.U(36), Ui.U(6)); }
    }
    void Pick(int x)
    {
        var t = Track;
        int v = min + (int)Math.Round((max - min) * Math.Max(0, Math.Min(1, (x - t.Left) / (double)t.Width)));
        if (v == Value)
            return;
        Value = v;
        Invalidate();
        if (Changed != null)
            Changed(this, EventArgs.Empty);
    }
    protected override void OnMouseDown(MouseEventArgs e) { drag = true; Capture = true; Pick(e.X); base.OnMouseDown(e); }
    protected override void OnMouseMove(MouseEventArgs e) { if (drag) Pick(e.X); base.OnMouseMove(e); }
    protected override void OnMouseUp(MouseEventArgs e)
    {
        if (drag && Committed != null)
            Committed(this, EventArgs.Empty);
        drag = false;
        Capture = false;
        base.OnMouseUp(e);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.Clear(Parent != null ? Parent.BackColor : Ui.Bg);
        Ui.Smooth(g);
        Ui.Fill(g, new RectangleF(.5f, .5f, Width - 1, Height - 1), Ui.U(12), Ui.Card, Ui.Line);
        Ui.Text(g, Text, Font, Ui.Ink, new Rectangle(Ui.U(16), Ui.U(6), Width / 2, Ui.U(26)),
                TextFormatFlags.VerticalCenter | TextFormatFlags.Left);
        Ui.Text(g, Value + " " + unit, Font, Ui.Muted, new Rectangle(Width / 2, Ui.U(6), Width / 2 - Ui.U(16), Ui.U(26)),
                TextFormatFlags.VerticalCenter | TextFormatFlags.Right);
        var t = Track;
        Ui.Fill(g, t, t.Height / 2f, Ui.Well, Color.Transparent);
        int w = (int)(t.Width * (Value - min) / (double)Math.Max(1, max - min));
        if (w > 0)
            Ui.Fill(g, new RectangleF(t.Left, t.Top, w, t.Height), t.Height / 2f, Ui.Accent, Color.Transparent);
        int k = Ui.U(16);
        using (var b = new SolidBrush(Ui.Ink))
            g.FillEllipse(b, t.Left + w - k / 2, t.Top + t.Height / 2 - k / 2, k, k);
    }
}

internal class SegRow : Control
{
    readonly string[] items;
    int[] edges = new int[0];
    internal int Index;
    internal event EventHandler Changed;
    internal SegRow(string label, string[] choices, int selected)
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer |
                     ControlStyles.ResizeRedraw,
                 true);
        Text = label;
        items = choices;
        Index = selected;
        Font = Ui.F(10f, false);
        Cursor = Cursors.Hand;
        Height = Ui.U(52);
    }
    Rectangle Slot(int i)
    {
        int total = Ui.U(66) * items.Length, left = Width - total - Ui.U(10);
        return new Rectangle(left + i * Ui.U(66), Ui.U(8), Ui.U(66), Height - Ui.U(16));
    }
    protected override void OnMouseDown(MouseEventArgs e)
    {
        for (int i = 0; i < items.Length; i++)
            if (Slot(i).Contains(e.Location) && i != Index)
            {
                Index = i;
                Invalidate();
                if (Changed != null)
                    Changed(this, EventArgs.Empty);
            }
        base.OnMouseDown(e);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.Clear(Parent != null ? Parent.BackColor : Ui.Bg);
        Ui.Smooth(g);
        Ui.Fill(g, new RectangleF(.5f, .5f, Width - 1, Height - 1), Ui.U(12), Ui.Card, Ui.Line);
        Ui.Text(g, Text, Font, Ui.Ink, new Rectangle(Ui.U(16), 0, Width / 3, Height),
                TextFormatFlags.VerticalCenter | TextFormatFlags.Left);
        var all = Rectangle.Union(Slot(0), Slot(items.Length - 1));
        Ui.Fill(g, all, all.Height / 2f, Ui.Well, Color.Transparent);
        for (int i = 0; i < items.Length; i++)
        {
            var s = Slot(i);
            s.Inflate(-Ui.U(2), -Ui.U(2));
            if (i == Index)
                Ui.Fill(g, s, s.Height / 2f, Ui.Accent, Color.Transparent);
            Ui.Text(g, items[i], Font, i == Index ? Ui.AccentInk : Ui.Muted, s,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter);
        }
    }
}

internal class ColorRow : Control
{
    bool hot;
    internal string Hex;
    internal event EventHandler Clicked;
    internal ColorRow(string label, string hex)
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer |
                     ControlStyles.ResizeRedraw,
                 true);
        Text = label;
        Hex = hex;
        Font = Ui.F(10f, false);
        Cursor = Cursors.Hand;
        Height = Ui.U(44);
    }
    protected override void OnMouseEnter(EventArgs e) { hot = true; Invalidate(); base.OnMouseEnter(e); }
    protected override void OnMouseLeave(EventArgs e) { hot = false; Invalidate(); base.OnMouseLeave(e); }
    protected override void OnClick(EventArgs e)
    {
        if (Clicked != null)
            Clicked(this, EventArgs.Empty);
        base.OnClick(e);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.Clear(Parent != null ? Parent.BackColor : Ui.Bg);
        Ui.Smooth(g);
        Ui.Fill(g, new RectangleF(.5f, .5f, Width - 1, Height - 1), Ui.U(12), hot ? Ui.Raised : Ui.Card, Ui.Line);
        Ui.Text(g, Text, Font, Ui.Ink, new Rectangle(Ui.U(16), 0, Width / 2, Height),
                TextFormatFlags.VerticalCenter | TextFormatFlags.Left);
        Color c = Color.Gray;
        try
        {
            c = ColorTranslator.FromHtml(Hex);
        }
        catch
        {
        }
        int d = Ui.U(22);
        Ui.Fill(g, new RectangleF(Width - d - Ui.U(16), (Height - d) / 2f, d, d), d / 2f, c, Ui.Hover);
        Ui.Text(g, Hex.ToUpperInvariant(), Ui.F(9f, false), Ui.Muted,
                new Rectangle(Width / 2, 0, Width / 2 - d - Ui.U(26), Height),
                TextFormatFlags.VerticalCenter | TextFormatFlags.Right);
    }
}

internal class Head : Control
{
    internal Head(string text)
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer, true);
        Text = text.ToUpperInvariant();
        Font = Ui.F(8.5f, true);
        Height = Ui.U(34);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        e.Graphics.Clear(Parent != null ? Parent.BackColor : Ui.Bg);
        Ui.Text(e.Graphics, Text, Font, Ui.Muted, new Rectangle(Ui.U(4), Ui.U(8), Width, Height - Ui.U(8)),
                TextFormatFlags.Left | TextFormatFlags.VerticalCenter);
    }
}

// A rounded dark text field.
internal class Field : Control
{
    internal readonly TextBox Box;
    readonly string hint;
    internal Field(string value, string placeholder)
    {
        hint = placeholder;
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer |
                     ControlStyles.ResizeRedraw,
                 true);
        Height = Ui.U(42);
        Box = new TextBox { BorderStyle = BorderStyle.None, BackColor = Ui.Well, ForeColor = Ui.Ink,
                            Font = Ui.F(10f, false), Text = value ?? "" };
        Controls.Add(Box);
        Box.GotFocus += delegate { Invalidate(); };
        Box.LostFocus += delegate { Invalidate(); };
        Arrange();
    }
    void Arrange()
    {
        if (Box == null)
            return;
        Box.Left = Ui.U(14);
        Box.Width = Math.Max(10, Width - Ui.U(28));
        Box.Top = (Height - Box.Height) / 2;
    }
    protected override void OnResize(EventArgs e) { base.OnResize(e); Arrange(); }
    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.Clear(Parent != null ? Parent.BackColor : Ui.Bg);
        Ui.Smooth(g);
        Ui.Fill(g, new RectangleF(.5f, .5f, Width - 1, Height - 1), Height / 2f, Ui.Well,
                Box.Focused ? Ui.Accent : Ui.Line);
        if (!String.IsNullOrEmpty(hint) && Box.Text.Length == 0 && !Box.Focused)
            Ui.Text(g, hint, Ui.F(10f, false), Ui.Muted, new Rectangle(Ui.U(14), 0, Width - Ui.U(28), Height),
                    TextFormatFlags.Left | TextFormatFlags.VerticalCenter);
    }
}

// One bar widget: its name, a colour dot (click to pick, right-click for automatic) and the show/hide switch.
internal class WidgetRow : Control
{
    bool hot;
    internal bool Checked;
    internal string Hex;
    internal event EventHandler Changed, ColorClicked, ColorReset;
    internal WidgetRow(string text, bool on, string hex)
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer |
                     ControlStyles.ResizeRedraw | ControlStyles.Selectable,
                 true);
        Text = text;
        Checked = on;
        Hex = hex ?? "";
        Font = Ui.F(10f, false);
        Cursor = Cursors.Hand;
        TabStop = true;
        Height = Ui.U(44);
    }
    Rectangle Dot()
    {
        int d = Ui.U(22);
        return new Rectangle(Width - Ui.U(40) - Ui.U(16) - Ui.U(14) - d, (Height - d) / 2, d, d);
    }
    protected override void OnMouseEnter(EventArgs e) { hot = true; Invalidate(); base.OnMouseEnter(e); }
    protected override void OnMouseLeave(EventArgs e) { hot = false; Invalidate(); base.OnMouseLeave(e); }
    protected override bool IsInputKey(Keys k) { return k == Keys.Space || k == Keys.Enter || base.IsInputKey(k); }
    void Flip()
    {
        Checked = !Checked;
        Invalidate();
        if (Changed != null)
            Changed(this, EventArgs.Empty);
    }
    protected override void OnMouseUp(MouseEventArgs e)
    {
        var dot = Dot();
        dot.Inflate(Ui.U(6), Ui.U(8));
        if (dot.Contains(e.Location))
        {
            if (e.Button == MouseButtons.Right)
            {
                if (ColorReset != null) ColorReset(this, EventArgs.Empty);
            }
            else if (ColorClicked != null)
                ColorClicked(this, EventArgs.Empty);
        }
        else if (e.Button == MouseButtons.Left)
            Flip();
        base.OnMouseUp(e);
    }
    protected override void OnKeyDown(KeyEventArgs e)
    {
        if (e.KeyCode == Keys.Space || e.KeyCode == Keys.Enter)
        {
            Flip();
            e.Handled = true;
        }
        base.OnKeyDown(e);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.Clear(Parent != null ? Parent.BackColor : Ui.Bg);
        Ui.Smooth(g);
        Ui.Fill(g, new RectangleF(.5f, .5f, Width - 1, Height - 1), Ui.U(12), hot ? Ui.Raised : Ui.Card,
                Focused && ShowFocusCues ? Ui.Accent : Ui.Line);
        var dot = Dot();
        Ui.Text(g, Text, Font, Checked ? Ui.Ink : Ui.Muted, new Rectangle(Ui.U(16), 0, dot.X - Ui.U(24), Height),
                TextFormatFlags.VerticalCenter | TextFormatFlags.Left | TextFormatFlags.EndEllipsis);
        if (Hex.Length > 0)
        {
            Color c = Color.Gray;
            try { c = ColorTranslator.FromHtml(Hex); } catch { }
            Ui.Fill(g, new RectangleF(dot.X, dot.Y, dot.Width, dot.Height), dot.Width / 2f, c, Ui.Hover);
        }
        else
        {
            using (var pen = new Pen(Ui.Muted, Math.Max(1, Ui.U(1))) { DashStyle = System.Drawing.Drawing2D.DashStyle.Dot })
                g.DrawEllipse(pen, dot.X + .5f, dot.Y + .5f, dot.Width - 1, dot.Height - 1);
            Ui.Text(g, "A", Ui.F(8f, true), Ui.Muted, dot, TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter);
        }
        int tw = Ui.U(40), th = Ui.U(22), tx = Width - tw - Ui.U(16), ty = (Height - th) / 2;
        Ui.Fill(g, new RectangleF(tx, ty, tw, th), th / 2f, Checked ? Ui.Accent : Color.FromArgb(62, 67, 75),
                Color.Transparent);
        int k = th - Ui.U(8);
        using (var b = new SolidBrush(Checked ? Ui.AccentInk : Color.FromArgb(205, 208, 214)))
            g.FillEllipse(b, tx + (Checked ? tw - k - Ui.U(4) : Ui.U(4)), ty + Ui.U(4), k, k);
    }
}

internal class ActionRow : Control
{
    bool hot;
    internal event EventHandler Clicked;
    internal ActionRow(string text)
    {
        SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer |
                     ControlStyles.ResizeRedraw,
                 true);
        Text = text;
        Font = Ui.F(10f, false);
        Cursor = Cursors.Hand;
        Height = Ui.U(44);
    }
    protected override void OnMouseEnter(EventArgs e) { hot = true; Invalidate(); base.OnMouseEnter(e); }
    protected override void OnMouseLeave(EventArgs e) { hot = false; Invalidate(); base.OnMouseLeave(e); }
    protected override void OnClick(EventArgs e)
    {
        if (Clicked != null)
            Clicked(this, EventArgs.Empty);
        base.OnClick(e);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.Clear(Parent != null ? Parent.BackColor : Ui.Bg);
        Ui.Smooth(g);
        Ui.Fill(g, new RectangleF(.5f, .5f, Width - 1, Height - 1), Ui.U(12), hot ? Ui.Raised : Ui.Card, Ui.Line);
        Ui.Text(g, Text, Font, Ui.Accent, new Rectangle(Ui.U(16), 0, Width - Ui.U(60), Height),
                TextFormatFlags.VerticalCenter | TextFormatFlags.Left);
        Ui.Text(g, "+", Ui.F(14f, true), Ui.Accent, new Rectangle(Width - Ui.U(44), 0, Ui.U(28), Height),
                TextFormatFlags.VerticalCenter | TextFormatFlags.HorizontalCenter);
    }
}
