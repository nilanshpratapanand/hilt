using System;
using System.Collections.Generic;
using System.Linq;
using System.Runtime.InteropServices;
using System.Windows.Automation;
using System.Windows.Forms;

// Explorer owns the icons and their actions. Resolve them only when the tray is opened.
internal static class NativeTray
{
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindow(string cls, string title);
    internal static List<AutomationElement> Icons()
    {
        var result = new List<AutomationElement>();
        foreach (string cls in new[] { "Shell_TrayWnd", "NotifyIconOverflowWindow",
                                       "TopLevelWindowForOverflowXamlIsland" })
        {
            var hwnd = FindWindow(cls, null);
            if (hwnd == IntPtr.Zero)
                continue;
            try
            {
                var region = AutomationElement.FromHandle(hwnd);
                if (cls == "Shell_TrayWnd")
                {
                    var area = region.FindFirst(
                        TreeScope.Descendants,
                        new OrCondition(
                            new PropertyCondition(AutomationElement.ClassNameProperty, "TrayNotifyWnd"),
                            new PropertyCondition(AutomationElement.AutomationIdProperty, "SystemTrayIcon")));
                    if (area == null)
                        continue;
                    region = area;
                }
                foreach (AutomationElement el in region.FindAll(
                             TreeScope.Descendants,
                             new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Button)))
                {
                    if (!String.IsNullOrWhiteSpace(el.Current.Name) &&
                        !result.Any(item => item.Current.Name == el.Current.Name))
                        result.Add(el);
                }
            }
            catch (ElementNotAvailableException)
            {
            }
        }
        return result;
    }
    internal static void Invoke(AutomationElement el)
    {
        object pattern;
        if (el.TryGetCurrentPattern(InvokePattern.Pattern, out pattern))
        {
            ((InvokePattern)pattern).Invoke();
            return;
        }
        if (el.TryGetCurrentPattern(ExpandCollapsePattern.Pattern, out pattern))
        {
            ((ExpandCollapsePattern)pattern).Expand();
            return;
        }
        throw new InvalidOperationException("Use the Windows tray to open this icon.");
    }
    internal static void OpenPinned(string name, OverlayHost h)
    {
        var el = Icons().FirstOrDefault(i => i.Current.Name == name);
        if (el == null)
            h.Tray();
        else
            Invoke(el);
    }
    internal static void Menu(ContextMenuStrip menu, OverlayHost h)
    {
        var icons = Icons();
        foreach (var el in icons)
        {
            var item = el;
            string name = el.Current.Name;
            var sub = new ToolStripMenuItem(name);
            sub.DropDownItems.Add("Open", null, delegate {
                try
                {
                    Invoke(item);
                }
                catch
                {
                    h.Tray();
                }
            });
            bool pinned = h.Pref.PinnedTrayIcons.Contains(name);
            sub.DropDownItems.Add(pinned ? "Unpin" : "Pin to bar", null, delegate {
                var list = h.Pref.PinnedTrayIcons.ToList();
                if (pinned)
                    list.Remove(name);
                else
                    list.Add(name);
                h.Pref.PinnedTrayIcons = list.ToArray();
                h.Pref.Save(h.Root);
                h.RefreshBars();
            });
            menu.Items.Add(sub);
        }
        menu.Items.Add("Open Windows system tray", null, delegate { h.Tray(); });
    }
}
