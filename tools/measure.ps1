# Measures a viewer from the outside: start until the photo is on the screen, and its memory 3 seconds later.
# The test photo has a magenta middle. The time stops when that color is in the middle of the viewer's window.
# Windows open and close by themselves meanwhile. Only processes started here are closed.
param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Photo = "$env:TEMP\viewr-test-12mp.jpg",
    [int]$Runs = 5
)
$ErrorActionPreference = 'Stop'

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class Viewer {
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);

    public static void MakePhoto(string path, int w, int h) {
        using (var b = new Bitmap(w, h, PixelFormat.Format24bppRgb)) {
            var d = b.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.WriteOnly, b.PixelFormat);
            var row = new byte[d.Stride];
            var random = new Random(1);
            for (int y = 0; y < h; y++) {
                for (int x = 0; x < w; x++) {
                    bool middle = Math.Abs(x - w / 2) < w / 6 && Math.Abs(y - h / 2) < h / 6;
                    int n = random.Next(24);
                    row[x * 3] = (byte)(middle ? 255 : x * 200 / w + n);
                    row[x * 3 + 1] = (byte)(middle ? 0 : y * 200 / h + n);
                    row[x * 3 + 2] = (byte)(middle ? 255 : 60 + n);
                }
                Marshal.Copy(row, 0, d.Scan0 + y * d.Stride, d.Stride);
            }
            b.UnlockBits(d);
            b.Save(path, ImageFormat.Jpeg);
        }
    }

    static IntPtr Largest(uint pid, out RECT best) {
        IntPtr found = IntPtr.Zero; RECT r0 = new RECT(); long area = 0;
        EnumWindows((h, l) => {
            uint p; RECT r;
            GetWindowThreadProcessId(h, out p);
            if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r)) {
                long a = (long)(r.R - r.L) * (r.B - r.T);
                if (a > area) { area = a; found = h; r0 = r; }
            }
            return true;
        }, IntPtr.Zero);
        best = r0;
        return found;
    }

    // milliseconds to the window, to the photo, private and whole memory in MB
    public static double[] Run(string exe, string photo) {
        SetProcessDPIAware();
        var clock = Stopwatch.StartNew();
        var p = Process.Start(new ProcessStartInfo(exe, "\"" + photo + "\"") { UseShellExecute = false });
        double window = -1, shown = -1;
        try {
            while (clock.ElapsedMilliseconds < 10000 && !p.HasExited) {
                RECT r;
                if (Largest((uint)p.Id, out r) != IntPtr.Zero && r.R - r.L > 200) {
                    if (window < 0) window = clock.Elapsed.TotalMilliseconds;
                    IntPtr dc = GetDC(IntPtr.Zero);
                    uint c = GetPixel(dc, (r.L + r.R) / 2, (r.T + r.B) / 2);
                    ReleaseDC(IntPtr.Zero, dc);
                    if ((c & 255) > 200 && ((c >> 8) & 255) < 70 && ((c >> 16) & 255) > 200) {
                        shown = clock.Elapsed.TotalMilliseconds;
                        break;
                    }
                }
                Thread.Sleep(1);
            }
            Thread.Sleep(3000);
            if (p.HasExited) return new double[] { window, shown, -1, -1 };
            p.Refresh();
            return new double[] { window, shown, p.PrivateMemorySize64 / 1e6, p.WorkingSet64 / 1e6 };
        } finally {
            if (!p.HasExited) { p.Kill(); p.WaitForExit(); }
        }
    }
}
'@

if (-not (Test-Path $Photo)) { [Viewer]::MakePhoto($Photo, 4000, 3000) }
"$([IO.Path]::GetFileName($Exe)), $([math]::Round((Get-Item $Exe).Length / 1e6, 1)) MB, photo $([math]::Round((Get-Item $Photo).Length / 1e6, 1)) MB"
$all = for ($i = 1; $i -le $Runs; $i++) {
    $r = [Viewer]::Run($Exe, $Photo)
    "run {0}: window {1:N0} ms, photo {2:N0} ms, private {3:N0} MB, working set {4:N0} MB" -f $i, $r[0], $r[1], $r[2], $r[3] | Out-Host
    , $r
}
# starts that never showed the photo have no time and don't count
$good = @($all | Where-Object { $_[1] -gt 0 })
if (-not $good) { throw 'The photo was never shown' }
$middle = [int][math]::Floor($good.Count / 2)
"median of {2}: photo {0:N0} ms, private {1:N0} MB" -f (@($good | ForEach-Object { $_[1] } | Sort-Object)[$middle]), (@($good | ForEach-Object { $_[2] } | Sort-Object)[$middle]), $good.Count
