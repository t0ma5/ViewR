# Uses the program like a person would and takes pictures of its pages, in English and Spanish.
# Fails when it crashes, hangs or draws nothing. Meant for GitHub.
param([Parameter(Mandatory)] [string] $Exe, [Parameter(Mandatory)] [string] $Out)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Win {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string n);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeoutW(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[Win]::SetProcessDPIAware() | Out-Null

$work = Join-Path ([IO.Path]::GetTempPath()) "viewr-look"
Remove-Item $work -Recurse -Force -ErrorAction Ignore
New-Item -ItemType Directory $work, $Out, "$work/Lake", "$work/app" -Force | Out-Null
$Out = (Resolve-Path $Out).Path
Copy-Item $Exe "$work/app/ViewR.exe"

# ---- pictures: hills in the evening, each in other colors ----

function New-Landscape([string] $path, [int] $w, [int] $h, [int] $seed) {
    $random = [Random]::new($seed)
    $bitmap = [Drawing.Bitmap]::new($w, $h)
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $g.SmoothingMode = "AntiAlias"
    $tone = { param($r, $gr, $b) [Drawing.Color]::FromArgb([Math]::Clamp($r, 0, 255), [Math]::Clamp($gr, 0, 255), [Math]::Clamp($b, 0, 255)) }
    $a = $random.Next(0, 90); $b = $random.Next(0, 90)
    $sky = [Drawing.Drawing2D.LinearGradientBrush]::new([Drawing.Rectangle]::new(0, 0, $w, $h), (& $tone (30 + $a) 60 (110 + $b)), (& $tone (200 + $b / 2) (140 + $a / 2) 120), 90.0)
    $g.FillRectangle($sky, 0, 0, $w, $h)
    $size = $h / 9
    $g.FillEllipse([Drawing.SolidBrush]::new((& $tone 255 235 200)), [float]($w * (0.2 + $random.NextDouble() * 0.6)), [float]($h * 0.3), [float]$size, [float]$size)
    for ($layer = 0; $layer -lt 4; $layer++) {
        $base = $h * (0.5 + $layer * 0.13)
        $points = [Collections.Generic.List[Drawing.PointF]]::new()
        $points.Add([Drawing.PointF]::new(0, $h))
        $p1 = $random.NextDouble() * 6; $p2 = $random.NextDouble() * 6
        for ($x = 0; $x -le 60; $x++) {
            $y = $base - $h * 0.09 * [Math]::Sin($x / (7.0 + $layer) + $p1) - $h * 0.05 * [Math]::Sin($x / 3.1 + $p2)
            $points.Add([Drawing.PointF]::new($w * $x / 60, $y))
        }
        $points.Add([Drawing.PointF]::new($w, $h))
        $d = $layer * 22
        $g.FillPolygon([Drawing.SolidBrush]::new((& $tone (90 + $a / 2 - $d) (95 - $d) (110 + $b / 2 - $d))), $points.ToArray())
    }
    $g.Dispose()
    $bitmap.Save($path, $(if ($path.EndsWith("png")) { [Drawing.Imaging.ImageFormat]::Png } else { [Drawing.Imaging.ImageFormat]::Jpeg }))
    $bitmap.Dispose()
}

1..24 | ForEach-Object {
    $tall = $_ % 5 -eq 0
    $name = "{0:00} {1}.{2}" -f $_, @("Shore", "Hills", "Evening", "Morning", "Ridge")[$_ % 5], $(if ($_ % 7 -eq 0) { "png" } else { "jpg" })
    New-Landscape "$work/Lake/$name" $(if ($tall) { 1200 } else { 2400 }) $(if ($tall) { 1800 } else { 1600 }) $_
}
$first = "$work/Lake/01 Hills.jpg"
# broken ones must not stop it
New-Item -ItemType Directory "$work/Broken" | Out-Null
Copy-Item $first "$work/Broken/1.jpg"
[IO.File]::WriteAllBytes("$work/Broken/2.jpg", [byte[]](1..200))
[IO.File]::WriteAllBytes("$work/Broken/3.png", [byte[]]::new(0))
[IO.File]::WriteAllBytes("$work/Broken/4.heic", [IO.File]::ReadAllBytes($first)[0..5000])
[IO.File]::WriteAllBytes("$work/Broken/5.jpg", [IO.File]::ReadAllBytes($first)[0..30000])
Copy-Item $first "$work/Broken/6.jpg"

# ---- using it ----

$script:process = $null
$script:window = [IntPtr]::Zero

function Start-App([string] $path, [string] $settings, [string] $language) {
    Set-Content "$work/app/ViewR-settings.txt" "window = 0 0 1000 700`n$settings"
    $env:VIEWR_LANGUAGE = $language
    $script:process = Start-Process "$work/app/ViewR.exe" -ArgumentList "`"$path`"" -PassThru
    foreach ($i in 1..100) {
        Start-Sleep -Milliseconds 100
        $script:window = [Win]::FindWindowW("ViewR.window", [NullString]::Value)
        if ($script:window -ne [IntPtr]::Zero) { break }
    }
    if ($script:window -eq [IntPtr]::Zero) { throw "No window after 10 seconds" }
    Start-Sleep -Milliseconds 1500
}

function Assert-Alive([string] $when) {
    if ($script:process.HasExited) { throw "It ended ($when), code $($script:process.ExitCode)" }
    $r = [IntPtr]::Zero
    if ([Win]::SendMessageTimeoutW($script:window, 0, [IntPtr]::Zero, [IntPtr]::Zero, 2, 10000, [ref] $r) -eq [IntPtr]::Zero) {
        throw "It hangs ($when)"
    }
}

function Send-Key([int[]] $keys, [int] $wait = 250) {
    foreach ($k in $keys) {
        [Win]::PostMessageW($script:window, 0x100, [IntPtr]$k, [IntPtr]1) | Out-Null
        Start-Sleep -Milliseconds $wait
    }
    Assert-Alive "key $($keys -join ' ')"
}

# In units of a 100 % screen, as on GitHub
function Send-Drag([int] $x, [int] $y, [int] $tox, [int] $toy) {
    $at = { param($a, $b) [IntPtr]($b * 65536 + $a) }
    [Win]::PostMessageW($script:window, 0x200, [IntPtr]::Zero, (& $at $x $y)) | Out-Null
    [Win]::PostMessageW($script:window, 0x201, [IntPtr]1, (& $at $x $y)) | Out-Null
    Start-Sleep -Milliseconds 100
    [Win]::PostMessageW($script:window, 0x200, [IntPtr]1, (& $at $tox $toy)) | Out-Null
    Start-Sleep -Milliseconds 100
    [Win]::PostMessageW($script:window, 0x202, [IntPtr]::Zero, (& $at $tox $toy)) | Out-Null
    Start-Sleep -Milliseconds 300
    Assert-Alive "mouse $x $y"
}

function Save-Look([string] $name) {
    Start-Sleep -Milliseconds 600
    Assert-Alive $name
    $r = [Win+Rect]::new()
    [Win]::GetWindowRect($script:window, [ref] $r) | Out-Null
    $bitmap = [Drawing.Bitmap]::new($r.R - $r.L, $r.B - $r.T)
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $dc = $g.GetHdc()
    [Win]::PrintWindow($script:window, $dc, 2) | Out-Null
    $g.ReleaseHdc($dc)
    $g.Dispose()
    $colors = [Collections.Generic.HashSet[int]]::new()
    for ($x = 10; $x -lt $bitmap.Width; $x += 7) {
        for ($y = 10; $y -lt $bitmap.Height; $y += 7) { $colors.Add($bitmap.GetPixel($x, $y).ToArgb()) | Out-Null }
    }
    $bitmap.Save("$Out/$name.png", [Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
    "{0}: {1} colors, {2:N0} MB" -f $name, $colors.Count, ((Get-Process -Id $script:process.Id).PrivateMemorySize64 / 1MB)
    if ($colors.Count -lt 3) { throw "$name is empty" }
}

function Stop-App {
    [Win]::PostMessageW($script:window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    if (-not $script:process.WaitForExit(10000)) { throw "It doesn't close" }
    if ($script:process.ExitCode -ne 0) { throw "It closed with code $($script:process.ExitCode)" }
    Start-Sleep -Milliseconds 300
}

$Left, $Up, $Right, $Down, $Enter, $Escape, $Tab, $Menu, $Delete = 0x25, 0x26, 0x27, 0x28, 0x0D, 0x1B, 0x09, 0x5D, 0x2E

foreach ($language in "en", "es") {
    Start-App $first "keep_bar = on" $language
    Save-Look "$language-viewer"
    Send-Key $Menu
    Save-Look "$language-menu"
    # the last entry: settings
    Send-Key $Up, $Enter
    Save-Look "$language-settings"
    Send-Key $Escape
    Send-Key 0x49
    Save-Look "$language-details"
    Send-Key 0x49
    Send-Key 0x71
    Save-Look "$language-rename"
    Send-Key $Escape
    Send-Key 0x45 800
    Save-Look "$language-editor"
    Send-Key 0x52
    Save-Look "$language-editor-turned"
    Send-Key $Escape
    Save-Look "$language-question"
    Send-Key $Enter
    Send-Key 0x47
    Save-Look "$language-grid"
    Send-Key $Right, $Right, $Down, 0x20, $Right, 0x20
    Save-Look "$language-selected"
    Send-Key 0x50
    Send-Key 0x43 1500
    Save-Look "$language-compare"
    Send-Key 0x31, 0x20, $Right 800
    Save-Look "$language-compare-real-size"
    Send-Key $Escape
    Save-Look "$language-picked"
    # the first language picks two, the second one takes the same two back
    $picked = @(Get-Content "$work/app/ViewR-picked.txt" -ErrorAction Ignore).Count
    if ($picked -ne $(if ($language -eq "en") { 2 } else { 0 })) { throw "$picked are picked" }
    Send-Key $Escape, $Escape
    Stop-App
}

"Blocks"
Start-App $first "keep_bar = on" "en"
Send-Key 0x45 1200
Send-Drag 915 72 915 72
Send-Drag 200 250 330 330
Send-Drag 400 400 500 430
Save-Look "blocks"
Send-Key 0x52
Save-Look "blocks-turned"
Send-Key $Escape, $Enter
Stop-App

Start-App $first "light = on" "en"
Send-Key 0x47
Save-Look "light-grid"
Send-Key $Menu, $Up, $Enter
Save-Look "light-settings"
Send-Key $Escape, $Escape
"Fast through the folder"
Send-Key (@($Right) * 23 + @($Left) * 23) 30
Save-Look "after-moving"
# real size, and around in it
Send-Key 0x31, $Right, $Down, $Right, $Down
Save-Look "real-size"
"To the recycle bin and back"
$count = (Get-ChildItem "$work/Lake").Count
Send-Key $Escape
Send-Key $Delete 3000
Save-Look "deleted"
if ((Get-ChildItem "$work/Lake").Count -ne $count - 1) { throw "Nothing was deleted" }
"Turned for good"
$second = "$work/Lake/02 Evening.jpg"
$before = (Get-FileHash $second).Hash
Send-Key 0x24
Send-Key 0x52 1500
Save-Look "turned"
if ((Get-FileHash $second).Hash -eq $before) { throw "The file was not turned" }
Stop-App

"Broken files"
Start-App "$work/Broken/1.jpg" "" "en"
Send-Key (@($Right) * 5) 400
Save-Look "broken-last"
Send-Key (@($Left) * 4) 400
Save-Look "broken"
Stop-App

"A folder"
Start-App "$work/Lake" "" "en"
Save-Look "folder"
Stop-App
"Done"
