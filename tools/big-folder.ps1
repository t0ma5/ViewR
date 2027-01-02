# Opens a folder with very many photos and measures how long the window does not answer, and its memory.
# The photos are 200 small ones with many names each (hard links), so the folder needs little room on the disk.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Folder,
    [int]$Count = 20000
)
$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;

public static class Big {
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateHardLinkW(string n, string old, IntPtr s);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);

    public static void Make(string folder, int count) {
        Directory.CreateDirectory(folder);
        var random = new Random(3);
        for (int i = 0; i < 200; i++) {
            string first = Path.Combine(folder, string.Format("photo {0:00000}.jpg", i));
            using (var b = new Bitmap(640, 427)) using (var g = Graphics.FromImage(b)) {
                g.Clear(Color.FromArgb(120 + random.Next(130), 120 + random.Next(130), 120 + random.Next(130)));
                for (int k = 0; k < 12; k++)
                    using (var brush = new SolidBrush(Color.FromArgb(random.Next(256), random.Next(256), random.Next(256))))
                        g.FillEllipse(brush, random.Next(600), random.Next(400), 30 + random.Next(150), 30 + random.Next(150));
                b.Save(first, ImageFormat.Jpeg);
            }
            for (int n = i + 200; n < count; n += 200)
                if (!CreateHardLinkW(Path.Combine(folder, string.Format("photo {0:00000}.jpg", n)), first, IntPtr.Zero))
                    throw new Exception("No hard link, error " + Marshal.GetLastWin32Error());
        }
    }

    static IntPtr window;

    // how long the window takes to answer, again and again
    static void Ask(List<double> all, int ms) {
        var c = Stopwatch.StartNew();
        while (c.ElapsedMilliseconds < ms) {
            var one = Stopwatch.StartNew();
            IntPtr r;
            SendMessageTimeoutW(window, 0, IntPtr.Zero, IntPtr.Zero, 0, 20000, out r);
            all.Add(one.Elapsed.TotalMilliseconds);
            Thread.Sleep(2);
        }
    }

    static void Key(int vk) { PostMessageW(window, 0x100, (IntPtr)vk, (IntPtr)1); }

    static string Say(string what, List<double> a) {
        a.Sort();
        return string.Format("{0}: answers in {1:N1} ms, 99 of 100 in {2:N1} ms, the slowest {3:N0} ms", what, a[a.Count / 2], a[a.Count * 99 / 100], a[a.Count - 1]);
    }

    // Time until there are pictures in the row below the top one.
    static double Pictures(Stopwatch c) {
        while (c.ElapsedMilliseconds < 30000) {
            RECT r; GetClientRect(window, out r);
            var p = new POINT { X = r.R / 4, Y = r.B / 2 };
            ClientToScreen(window, ref p);
            IntPtr dc = GetDC(IntPtr.Zero);
            int good = 0;
            for (int i = 0; i < 5; i++) {
                uint v = GetPixel(dc, p.X + i * r.R / 10, p.Y);
                if ((v & 255) + ((v >> 8) & 255) + ((v >> 16) & 255) > 110) good++;
            }
            ReleaseDC(IntPtr.Zero, dc);
            if (good >= 4) return c.Elapsed.TotalMilliseconds;
            Thread.Sleep(3);
        }
        return -1;
    }

    public static IEnumerable<string> Run(string exe, string folder) {
        SetProcessDPIAware();
        var c = Stopwatch.StartNew();
        var p = Process.Start(new ProcessStartInfo(exe, "\"" + folder + "\"") { UseShellExecute = false });
        try {
            while (window == IntPtr.Zero && c.ElapsedMilliseconds < 10000) { p.Refresh(); window = p.MainWindowHandle; Thread.Sleep(2); }
            yield return string.Format("open: first tiles after {0:N0} ms", Pictures(c));
            var a = new List<double>(); Ask(a, 2000);
            yield return Say("rest", a);
            a = new List<double>();
            for (int i = 0; i < 60; i++) { Key(0x22); Ask(a, 60); }
            yield return Say("60 pages down", a);
            Key(0x23); c.Restart(); Thread.Sleep(30);
            yield return string.Format("jump to the end: tiles after {0:N0} ms", Pictures(c));
            a = new List<double>(); Key(0x24); Ask(a, 1000);
            Key(0x0D); Ask(a, 500);
            for (int i = 0; i < 40; i++) { Key(0x27); Ask(a, 40); }
            yield return Say("first photo, then 40 further", a);
            p.Refresh();
            yield return string.Format("memory {0:N0} MB", p.PrivateMemorySize64 / 1e6);
            Key(0x47); a = new List<double>(); Ask(a, 1000);
            yield return Say("back to the tiles", a);
        } finally { if (!p.HasExited) { p.Kill(); p.WaitForExit(); } }
    }
}
'@
if (-not (Test-Path $Folder)) { [Big]::Make($Folder, $Count) }
"$((Get-ChildItem $Folder).Count) photos"
[Big]::Run($Exe, $Folder)
