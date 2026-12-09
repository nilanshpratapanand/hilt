using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Windows.Forms;

// A small pull tab with a chevron that hides and shows the desktop bar. It is its own window, so it stays
// reachable while the bar is hidden. Expanded: it hangs off the bar's inner edge, centred, chevron pointing at the
// screen edge ("push the bar away"). Collapsed: it sits flush on the screen edge, chevron pointing inward.
internal sealed class EdgeHandle : Form
{
    readonly string edge;
    readonly Rectangle bar, screen;
    readonly float scale;
    readonly Color fill, rimColor, hotFill, ink;
    readonly Action toggle;
    readonly ToolTip tip = new ToolTip();
    bool collapsed, hot;
    int thick, length;

    [StructLayout(LayoutKind.Sequential)] struct WPoint { public int x, y; }
    [StructLayout(LayoutKind.Sequential)] struct WSize { public int cx, cy; }
    [StructLayout(LayoutKind.Sequential, Pack = 1)] struct WBlend { public byte Op, Flags, Alpha, Format; }
    [DllImport("user32.dll")] static extern bool UpdateLayeredWindow(IntPtr hwnd, IntPtr hdcDst, ref WPoint dst, ref WSize size,
                                                                     IntPtr hdcSrc, ref WPoint src, int key, ref WBlend blend, int flags);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr o);

    internal EdgeHandle(string position, Rectangle barBounds, Rectangle screenBounds, float dpiScale,
                        Color back, Color inkColor, Action onToggle)
    {
        edge = position;
        bar = barBounds;
        screen = screenBounds;
        scale = dpiScale;
        ink = inkColor;
        toggle = onToggle;
        fill = Mix(back, Color.Black, .32);
        hotFill = Mix(fill, ink, .2);
        rimColor = Mix(back, ink, .35);
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.Manual;
        ShowInTaskbar = false;
        TopMost = true;
        Text = "Hilt bar handle";
        bool vertical = edge == "left" || edge == "right";
        thick = (int)Math.Round(scale * 15);
        length = (int)Math.Round(scale * 52);
        Size = vertical ? new Size(thick, length) : new Size(length, thick);
        var keepTop = new Timer { Interval = 1000 };
        keepTop.Tick += delegate
        {
            if (IsHandleCreated && Visible)
                SetWindowPos(Handle, new IntPtr(-1), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010);
        };
        keepTop.Start();
        Disposed += delegate { keepTop.Dispose(); tip.Dispose(); };
    }
    protected override bool ShowWithoutActivation { get { return true; } }
    protected override CreateParams CreateParams
    {
        get
        {
            var p = base.CreateParams;
            // layered | tool window | no-activate
            p.ExStyle |= 0x80000 | 0x80 | 0x08000000;
            return p;
        }
    }
    static Color Mix(Color a, Color b, double t)
    {
        return Color.FromArgb(255, (int)(a.R + (b.R - a.R) * t), (int)(a.G + (b.G - a.G) * t), (int)(a.B + (b.B - a.B) * t));
    }
    // Moves the tab to its spot for the current state and redraws it.
    internal void Place(bool isCollapsed)
    {
        collapsed = isCollapsed;
        int x, y;
        switch (edge)
        {
        case "bottom":
            x = bar.Left + (bar.Width - Width) / 2;
            y = collapsed ? screen.Bottom - Height : bar.Top - Height;
            break;
        case "left":
            x = collapsed ? screen.Left : bar.Right;
            y = bar.Top + (bar.Height - Height) / 2;
            break;
        case "right":
            x = collapsed ? screen.Right - Width : bar.Left - Width;
            y = bar.Top + (bar.Height - Height) / 2;
            break;
        default:
            x = bar.Left + (bar.Width - Width) / 2;
            y = collapsed ? screen.Top : bar.Bottom;
            break;
        }
        Location = new Point(x, y);
        tip.SetToolTip(this, collapsed ? "Show bar" : "Hide bar");
        if (IsHandleCreated) Render();
    }
    protected override void OnHandleCreated(EventArgs e)
    {
        base.OnHandleCreated(e);
        Render();
    }
    protected override void OnVisibleChanged(EventArgs e)
    {
        base.OnVisibleChanged(e);
        if (Visible && IsHandleCreated) Render();
    }
    void Render()
    {
        if (!IsHandleCreated || IsDisposed || Width < 4 || Height < 4) return;
        using (var img = new Bitmap(Width, Height, PixelFormat.Format32bppArgb))
        {
            using (var g = Graphics.FromImage(img))
            {
                g.Clear(Color.Transparent);
                g.SmoothingMode = SmoothingMode.AntiAlias;
                DrawTab(g);
            }
            Present(img);
        }
    }
    void DrawTab(Graphics g)
    {
        // The tab is attached to the bar (expanded) or the screen edge (collapsed). That side is square and runs off the
        // bitmap; the free side is rounded.
        string attach = collapsed ? edge : Opposite(edge);
        float r = scale * 6, e = r * 2;
        float w = Width - 1, h = Height - 1;
        float x0 = 0, y0 = 0, x1 = w, y1 = h;
        switch (attach)
        {
        case "top": y0 = -e; break;
        case "bottom": y1 = h + e; break;
        case "left": x0 = -e; break;
        case "right": x1 = w + e; break;
        }
        var rect = new RectangleF(x0, y0, x1 - x0, y1 - y0);
        using (var path = Round(rect, r))
        {
            using (var b = new SolidBrush(hot ? hotFill : fill)) g.FillPath(b, path);
            using (var p = new Pen(rimColor, Math.Max(1f, scale))) g.DrawPath(p, path);
        }
        // Chevron: toward the screen edge to hide, away from it to show.
        float dx = 0, dy = 0;
        switch (edge)
        {
        case "top": dy = -1; break;
        case "bottom": dy = 1; break;
        case "left": dx = -1; break;
        default: dx = 1; break;
        }
        if (collapsed) { dx = -dx; dy = -dy; }
        float cx = Width / 2f, cy = Height / 2f, s = scale * 3.2f;
        float px = -dy, py = dx;
        var tipPt = new PointF(cx + dx * s, cy + dy * s);
        var a = new PointF(cx - dx * s + px * s * 1.7f, cy - dy * s + py * s * 1.7f);
        var c = new PointF(cx - dx * s - px * s * 1.7f, cy - dy * s - py * s * 1.7f);
        using (var pen = new Pen(hot ? ink : Mix(fill, ink, .8), Math.Max(1.6f, scale * 1.9f)))
        {
            pen.StartCap = LineCap.Round;
            pen.EndCap = LineCap.Round;
            pen.LineJoin = LineJoin.Round;
            g.DrawLines(pen, new[] { a, tipPt, c });
        }
    }
    static string Opposite(string e)
    {
        return e == "top" ? "bottom" : e == "bottom" ? "top" : e == "left" ? "right" : "left";
    }
    static GraphicsPath Round(RectangleF r, float rad)
    {
        float d = rad * 2;
        var p = new GraphicsPath();
        p.AddArc(r.X, r.Y, d, d, 180, 90);
        p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
        p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
        p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
        p.CloseFigure();
        return p;
    }
    void Present(Bitmap img)
    {
        IntPtr scr = GetDC(IntPtr.Zero);
        IntPtr mem = CreateCompatibleDC(scr);
        IntPtr hb = img.GetHbitmap(Color.FromArgb(0));
        IntPtr old = SelectObject(mem, hb);
        try
        {
            var dst = new WPoint { x = Left, y = Top };
            var size = new WSize { cx = img.Width, cy = img.Height };
            var src = new WPoint();
            var blend = new WBlend { Op = 0, Flags = 0, Alpha = 255, Format = 1 };
            UpdateLayeredWindow(Handle, scr, ref dst, ref size, mem, ref src, 0, ref blend, 2);
        }
        finally
        {
            SelectObject(mem, old);
            DeleteObject(hb);
            DeleteDC(mem);
            ReleaseDC(IntPtr.Zero, scr);
        }
    }
    protected override void OnMouseEnter(EventArgs e)
    {
        base.OnMouseEnter(e);
        hot = true;
        Cursor = Cursors.Hand;
        Render();
    }
    protected override void OnMouseLeave(EventArgs e)
    {
        base.OnMouseLeave(e);
        hot = false;
        Render();
    }
    protected override void OnMouseUp(MouseEventArgs e)
    {
        base.OnMouseUp(e);
        if (e.Button == MouseButtons.Left) toggle();
    }
}
