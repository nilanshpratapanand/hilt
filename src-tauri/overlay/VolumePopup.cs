using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Windows.Forms;

// Small slider that opens under the bar's volume button and closes when you click elsewhere.
internal sealed class VolumePopup : Form
{
    readonly Color back, ink, muted, accent, rim, well;
    readonly float scale;
    readonly Font big, fine;
    float level;
    bool isMuted, dragging, overLink, overMute;
    Rectangle track, muteBox, link;
    internal static VolumePopup Current;

    internal static void Toggle(Rectangle anchor, Color back, Color ink, Color accent, Color rim, string fontFamily)
    {
        if (Current != null)
        {
            var old = Current;
            Current = null;
            old.Close();
            return;
        }
        Current = new VolumePopup(anchor, back, ink, accent, rim, fontFamily);
        Current.Show();
        Current.Activate();
    }
    VolumePopup(Rectangle anchor, Color backColor, Color inkColor, Color accentColor, Color rimColor, string family)
    {
        back = backColor;
        ink = inkColor;
        accent = accentColor;
        rim = rimColor;
        muted = Color.FromArgb((back.R + ink.R * 2) / 3, (back.G + ink.G * 2) / 3, (back.B + ink.B * 2) / 3);
        well = Color.FromArgb((back.R * 3 + ink.R) / 4, (back.G * 3 + ink.G) / 4, (back.B * 3 + ink.B) / 4);
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.Manual;
        ShowInTaskbar = false;
        TopMost = true;
        DoubleBuffered = true;
        AutoScaleMode = AutoScaleMode.None;
        BackColor = back;
        KeyPreview = true;
        using (var g = CreateGraphics()) scale = g.DpiX / 96f;
        big = new Font(family, 11f, FontStyle.Bold);
        fine = new Font(family, 9f, FontStyle.Regular);
        Size = new Size(U(280), U(92));
        var area = Screen.FromRectangle(anchor).Bounds;
        int x = anchor.X + anchor.Width / 2 - Width / 2;
        int y = anchor.Bottom + U(6);
        if (anchor.Top > area.Height / 2)
            y = anchor.Top - Height - U(6);
        if (anchor.Height > anchor.Width * 3)
        {
            // Vertical bar: open beside it.
            y = Math.Max(area.Top + U(6), anchor.Y + anchor.Height / 2 - Height / 2);
            x = anchor.Left > area.Width / 2 ? anchor.Left - Width - U(6) : anchor.Right + U(6);
        }
        x = Math.Max(area.Left + U(6), Math.Min(area.Right - Width - U(6), x));
        y = Math.Max(area.Top + U(6), Math.Min(area.Bottom - Height - U(6), y));
        Location = new Point(x, y);
        Arrange();
        using (var path = Round(new Rectangle(0, 0, Width, Height), U(14)))
            Region = new Region(path);
        Read();
        var poll = new Timer { Interval = 400 };
        poll.Tick += delegate
        {
            if (!dragging)
                Read();
        };
        poll.Start();
        FormClosed += delegate
        {
            poll.Dispose();
            big.Dispose();
            fine.Dispose();
            if (Current == this) Current = null;
        };
    }
    int U(float v)
    {
        return (int)Math.Round(scale * v);
    }
    void Arrange()
    {
        muteBox = new Rectangle(U(14), U(14), U(34), U(34));
        track = new Rectangle(U(58), U(25), Width - U(58) - U(80), U(12));
        link = new Rectangle(U(14), Height - U(30), Width - U(28), U(22));
    }
    void Read()
    {
        float l;
        bool m;
        if (Volume.TryGet(out l, out m) && (Math.Abs(l - level) > .004f || m != isMuted))
        {
            level = l;
            isMuted = m;
            Invalidate();
        }
    }
    static GraphicsPath Round(Rectangle r, int radius)
    {
        var p = new GraphicsPath();
        int d = Math.Max(2, Math.Min(Math.Min(r.Width, r.Height), radius * 2));
        p.AddArc(r.X, r.Y, d, d, 180, 90);
        p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
        p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
        p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
        p.CloseFigure();
        return p;
    }
    protected override bool ShowWithoutActivation { get { return false; } }
    protected override void OnDeactivate(EventArgs e)
    {
        base.OnDeactivate(e);
        if (!IsDisposed)
            BeginInvoke((Action)(() => { if (!IsDisposed) Close(); }));
    }
    void SetFromX(int x)
    {
        float v = Math.Max(0f, Math.Min(1f, (x - track.X) / (float)track.Width));
        level = v;
        if (isMuted && v > 0)
        {
            isMuted = false;
            Volume.SetMuted(false);
        }
        Volume.SetLevel(v);
        Invalidate();
    }
    protected override void OnMouseDown(MouseEventArgs e)
    {
        if (e.Button != MouseButtons.Left) return;
        if (muteBox.Contains(e.Location))
        {
            isMuted = !isMuted;
            Volume.SetMuted(isMuted);
            Invalidate();
        }
        else if (link.Contains(e.Location))
        {
            OverlayHost.Open("ms-settings:sound");
            Close();
        }
        else if (new Rectangle(track.X - U(8), track.Y - U(12), track.Width + U(16), track.Height + U(24)).Contains(e.Location))
        {
            dragging = true;
            Capture = true;
            SetFromX(e.X);
        }
    }
    protected override void OnMouseMove(MouseEventArgs e)
    {
        if (dragging) SetFromX(e.X);
        bool l = link.Contains(e.Location), m = muteBox.Contains(e.Location);
        if (l != overLink || m != overMute)
        {
            overLink = l;
            overMute = m;
            Invalidate();
        }
        Cursor = l || m || dragging ? Cursors.Hand : Cursors.Default;
    }
    protected override void OnMouseUp(MouseEventArgs e)
    {
        dragging = false;
        Capture = false;
    }
    protected override void OnMouseWheel(MouseEventArgs e)
    {
        float v = Math.Max(0f, Math.Min(1f, level + (e.Delta > 0 ? .02f : -.02f)));
        level = v;
        if (isMuted && v > 0)
        {
            isMuted = false;
            Volume.SetMuted(false);
        }
        Volume.SetLevel(v);
        Invalidate();
    }
    protected override void OnKeyDown(KeyEventArgs e)
    {
        if (e.KeyCode == Keys.Escape) Close();
        else if (e.KeyCode == Keys.Left || e.KeyCode == Keys.Down) { level = Math.Max(0, level - .02f); Volume.SetLevel(level); Invalidate(); }
        else if (e.KeyCode == Keys.Right || e.KeyCode == Keys.Up) { level = Math.Min(1, level + .02f); Volume.SetLevel(level); Invalidate(); }
        else if (e.KeyCode == Keys.M) { isMuted = !isMuted; Volume.SetMuted(isMuted); Invalidate(); }
        base.OnKeyDown(e);
    }
    protected override void OnPaint(PaintEventArgs e)
    {
        var g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        g.Clear(back);
        using (var path = Round(new Rectangle(0, 0, Width - 1, Height - 1), U(14)))
        using (var edge = new Pen(rim, Math.Max(1, U(1))))
            g.DrawPath(edge, path);
        // mute button
        using (var path = Round(muteBox, U(10)))
        using (var fill = new SolidBrush(overMute ? Color.FromArgb(Math.Min(255, well.R + 14), Math.Min(255, well.G + 14), Math.Min(255, well.B + 14)) : well))
            g.FillPath(fill, path);
        var state = g.Save();
        float size = U(20);
        g.TranslateTransform(muteBox.X + (muteBox.Width - size) / 2, muteBox.Y + (muteBox.Height - size) / 2);
        g.ScaleTransform(size / 24f, size / 24f);
        Color iconColor = isMuted ? Color.FromArgb(222, 103, 106) : ink;
        using (var pen = new Pen(iconColor, 2f))
        {
            pen.StartCap = pen.EndCap = LineCap.Round;
            pen.LineJoin = LineJoin.Round;
            g.DrawPolygon(pen, new[] { new Point(3, 9), new Point(7, 9), new Point(12, 5), new Point(12, 19), new Point(7, 15), new Point(3, 15) });
            if (isMuted)
            {
                g.DrawLine(pen, 16, 9, 22, 15);
                g.DrawLine(pen, 22, 9, 16, 15);
            }
            else
            {
                if (level > 0.01f) g.DrawArc(pen, 9, 7, 9, 10, -53, 106);
                if (level > 0.45f) g.DrawArc(pen, 6, 3, 16, 18, -55, 110);
            }
        }
        g.Restore(state);
        // slider
        using (var path = Round(track, track.Height / 2))
        using (var fill = new SolidBrush(well))
            g.FillPath(fill, path);
        int filled = (int)Math.Round(track.Width * (isMuted ? 0 : level));
        if (filled > 0)
        {
            var part = new Rectangle(track.X, track.Y, Math.Max(track.Height, filled), track.Height);
            using (var path = Round(part, track.Height / 2))
            using (var fill = new SolidBrush(accent))
                g.FillPath(fill, path);
        }
        int k = U(18);
        int cx = track.X + (int)Math.Round(track.Width * (isMuted ? 0 : level));
        using (var shadow = new SolidBrush(Color.FromArgb(60, 0, 0, 0)))
            g.FillEllipse(shadow, cx - k / 2, track.Y + track.Height / 2 - k / 2 + U(1), k, k);
        using (var knob = new SolidBrush(ink))
            g.FillEllipse(knob, cx - k / 2, track.Y + track.Height / 2 - k / 2, k, k);
        TextRenderer.DrawText(g, isMuted ? "Mute" : Math.Round(level * 100) + "%", big,
                              new Rectangle(track.Right + U(12), track.Y - U(8), U(54), track.Height + U(16)), ink,
                              TextFormatFlags.Right | TextFormatFlags.VerticalCenter | TextFormatFlags.NoPadding);
        var f = overLink ? new Font(fine, FontStyle.Underline) : fine;
        TextRenderer.DrawText(g, "Sound output and mixer", f, link, overLink ? ink : muted,
                              TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.NoPadding);
        if (overLink) f.Dispose();
    }
}
