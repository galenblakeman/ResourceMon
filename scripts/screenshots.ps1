<#
.SYNOPSIS
Takes the pictures of the README and of docs/themes.md from a release build on Windows, with real readings.
Starts its own copies with temporary settings and closes them again, and keeps the screen on meanwhile. Do some work until it
ends, such as a build, so that the charts have something to show.
The picture of History names a running program: look at every picture before you commit it.
ask-ai.png is not taken here, because it needs a chat with an answer.
.EXAMPLE
cargo build --release; pwsh scripts/screenshots.ps1
#>
param(
    [string]$Exe = "$PSScriptRoot/../target/release/resourcemon-desktop.exe",
    [string]$Out = "$PSScriptRoot/../docs/images",
    [string[]]$Themes = @('synapse', 'reactor', 'quantumcolumns', 'vectorcells', 'pulseribbons', 'eventhorizon', 'orbital', 'airlock', 'helix', 'photon', 'lcars', 'phosphor', 'phosphoramber', 'singularity', 'corona', 'solarstorm', 'polarvector', 'studio84',
        'light', 'dark', 'candy', 'copper', 'crystal', 'evergreen', 'gunmetal', 'midnight', 'porcelain', 'prism', 'sapphire', 'slate', 'wildberry'),
    # Long enough to fill a chart of two minutes.
    [int]$Warmup = 135,
    [ValidateSet('prism-lens', 'double-bar')]
    [string[]]$GaugeStyles = @()
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -Namespace Native -Name Window -UsingNamespace System.Collections.Generic -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
delegate bool Each(IntPtr window, IntPtr data);
[DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr data);
[DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
[DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr target, uint flags);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, int x, int y, uint data, IntPtr extra);
[DllImport("kernel32.dll")] public static extern uint SetThreadExecutionState(uint state);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr a, IntPtr b);
[DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window, int name, out Rect rect, int size);
public static IntPtr[] Of(int process) {
    var found = new List<IntPtr>();
    EnumWindows((window, _) => {
        uint owner; Rect rect;
        GetWindowThreadProcessId(window, out owner);
        // The window of the icon in the notification area is small or hidden.
        if (owner == process && IsWindowVisible(window) && GetWindowRect(window, out rect) && rect.Right - rect.Left > 300) found.Add(window);
        return true;
    }, IntPtr.Zero);
    return found.ToArray();
}
'@
[void][Native.Window]::SetProcessDpiAwarenessContext([IntPtr]-4) # per monitor, version 2

function Save-Window([IntPtr]$Window, [string]$Name, [int]$Rows = 0) {
    $all = [Native.Window+Rect]::new()
    $seen = [Native.Window+Rect]::new()
    [void][Native.Window]::GetWindowRect($Window, [ref]$all)
    # Without the invisible borders: DWMWA_EXTENDED_FRAME_BOUNDS.
    if ([Native.Window]::DwmGetWindowAttribute($Window, 9, [ref]$seen, 16) -ne 0) { throw "No bounds for $Name." }
    $picture = [Drawing.Bitmap]::new($all.Right - $all.Left, $all.Bottom - $all.Top)
    $canvas = [Drawing.Graphics]::FromImage($picture)
    $target = $canvas.GetHdc()
    $drawn = [Native.Window]::PrintWindow($Window, $target, 2) # PW_RENDERFULLCONTENT, also behind other windows
    $canvas.ReleaseHdc($target)
    # Windows shows nothing new while the screen is off, and then gives an empty picture without an error.
    # Several rows, because one can be empty in a black theme.
    $colors = foreach ($row in 1..7) {
        $y = [int]($picture.Height * $row / 8)
        0..($picture.Width - 60) | ForEach-Object { $picture.GetPixel($_ + 30, $y).ToArgb() }
    }
    $colors = $colors | Sort-Object -Unique
    if (!$drawn -or @($colors).Count -lt 2) { throw "The picture of $Name is empty. Is the screen on?" }
    # Without the thin border of Windows too.
    $part = [Drawing.Rectangle]::FromLTRB($seen.Left - $all.Left + 1, $seen.Top - $all.Top + 1, $seen.Right - $all.Left - 1, $seen.Bottom - $all.Top - 1)
    if ($Rows) { $part.Height = [math]::Min($part.Height, $Rows) }
    $cut = $picture.Clone($part, $picture.PixelFormat)
    $cut.Save((Join-Path $Out "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
    "$Name.png: $($cut.Width) x $($cut.Height)"
    $canvas.Dispose(); $picture.Dispose(); $cut.Dispose()
}

$Exe = (Resolve-Path $Exe).Path
$version = (Get-Item $Exe).VersionInfo.ProductVersion
[void](New-Item -ItemType Directory -Force $Out)
$Out = (Resolve-Path $Out).Path
$work = Join-Path ([IO.Path]::GetTempPath()) "resourcemon-screenshots-$PID"
[void](New-Item -ItemType Directory $work)
$apps = @()
try {
    # ES_CONTINUOUS and ES_DISPLAY_REQUIRED keep the screen on, and moving the mouse by nothing wakes it.
    [void][Native.Window]::SetThreadExecutionState(2147483650)
    [Native.Window]::mouse_event(1, 0, 0, 0, 0)
    foreach ($name in $Themes + $GaugeStyles + 'history') {
        # Its own folder, because saved history goes beside the settings. The list is closed: it names what runs here.
        $folder = New-Item -ItemType Directory (Join-Path $work $name)
        $env:RESOURCEMON_SETTINGS = Join-Path $folder 'settings.toml'
        # History has a copy of its own that keeps little, so that the peak it finds is from this run and not from what the
        # service recorded. The others keep more, because the chart only offers the ranges that are kept.
        $theme, $gauges, $minutes = switch ($name) {
            'history' { 'helix', 'theme', 2 }
            'prism-lens' { 'porcelain', 'prism', 30 }
            'double-bar' { 'light', 'double-bar', 30 }
            default { $name, 'theme', 30 }
        }
        $chart = switch ($theme) { 'reactor' { 'load-dial' } 'synapse' { 'system-map' } default { 'overlay' } }
        Set-Content $env:RESOURCEMON_SETTINGS @"
theme = "$theme"
chart = "$chart"
gauges = "$gauges"
language = "en"
gauge_side = "theme"
window = [1100.0, 640.0]
position = [80, 80]
activity_collapsed = true
history_minutes = $minutes
shortcut = "None"
check_updates = false
# Otherwise the app asks to update an older background service, in front of everything.
service_offered = "$version"
# Nor the question of the first start.
recording_explained = true
minutes_explained = true
"@
        $apps += @{ Name = $name; Process = Start-Process $Exe -PassThru }
    }
    Start-Sleep $Warmup
    foreach ($app in $apps) {
        $windows = [Native.Window]::Of($app.Process.Id)
        if ($windows.Count -ne 1) { throw "$($app.Name) has $($windows.Count) windows instead of one." }
        if ($app.Name -ne 'history') {
            $kind = if ($app.Name -in $GaugeStyles) { 'gauge' } else { 'theme' }
            Save-Window $windows[0] "$kind-$($app.Name)"
            continue
        }
        [void][Native.Window]::PostMessage($windows[0], 0x100, 0x76, 0x410001) # WM_KEYDOWN, F7
        [void][Native.Window]::PostMessage($windows[0], 0x101, 0x76, 0xC0410001) # WM_KEYUP
        Start-Sleep 2
        $opened = [Native.Window]::Of($app.Process.Id) | Where-Object { $_ -ne $windows[0] }
        if (!$opened) { throw 'History did not open.' }
        # Ends above the programs, because they tell what else runs here. The sentence above the table names the one that rose most.
        # shortcut: a number of pixels, right for a screen at 100%; multiply by the scale if another one is used.
        Save-Window @($opened)[0] 'history' 628
    }
}
finally {
    [void][Native.Window]::SetThreadExecutionState(2147483648)
    foreach ($app in $apps) { if (!$app.Process.HasExited) { $app.Process.Kill(); $app.Process.WaitForExit() } }
    Remove-Item -Recurse $work
}
