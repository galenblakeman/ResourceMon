<#
.SYNOPSIS
Measures startup, processor time, memory and frames of a release build on Windows.
Starts its own copies with temporary settings and closes them again. Leave the machine alone while it runs.
.EXAMPLE
cargo build --release; pwsh scripts/profile.ps1
#>
param(
    [string]$Exe = "$PSScriptRoot/../target/release/resourcemon.exe",
    # Pages to profile. "Minimized" shows the overview in a minimized window.
    [string[]]$Pages = @('Overview', 'Processes', 'Minimized'),
    [int]$Seconds = 40,
    [int]$Warmup = 10,
    [int]$Starts = 5
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -Namespace Native -Name User32 -MemberDefinition '[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr a, IntPtr b);'
$Exe = (Resolve-Path $Exe).Path
$work = Join-Path ([IO.Path]::GetTempPath()) "resourcemon-profile-$PID"
[void](New-Item -ItemType Directory $work)

function Start-App([string]$Name, [string]$Log) {
    $env:RESOURCEMON_SETTINGS = Join-Path $work "$Name.toml"
    $env:RUST_LOG = $Log
    Start-Process $Exe -PassThru -RedirectStandardError (Join-Path $work "$Name.log")
}

# The window is found while it is shown: winit also has a helper window, which .NET takes for the main one when
# the real one is minimized.
function Stop-App($Process, [IntPtr]$Window = $Process.MainWindowHandle) {
    if ($Process.HasExited) { throw "The app ended by itself with code $($Process.ExitCode)." }
    [void][Native.User32]::PostMessage($Window, 0x10, 0, 0) # WM_CLOSE
    if (!$Process.WaitForExit(5000)) { $Process.Kill(); throw 'The app did not close within 5 seconds.' }
}

function Get-Times([string]$Name, [string]$Event) {
    # Lines look like "2026-01-01T00:00:00.000000Z TRACE resourcemon::app: frame".
    Get-Content (Join-Path $work "$Name.log") | Where-Object { $_ -match ": $Event$" } |
        ForEach-Object { ([datetimeoffset]($_ -split '\s+')[0]).UtcDateTime }
}

function Get-Median($Values) { ($Values | Sort-Object)[[math]::Floor($Values.Count / 2)] }

try {
    $timings = foreach ($i in 1..$Starts) {
        $p = Start-App "start$i" 'resourcemon=trace'
        Start-Sleep 3
        $began = $p.StartTime.ToUniversalTime()
        $p.Refresh()
        Stop-App $p
        [pscustomobject]@{
            Frame   = ((Get-Times "start$i" 'frame')[0] - $began).TotalMilliseconds
            Reading = ((Get-Times "start$i" 'reading')[0] - $began).TotalMilliseconds
        }
    }
    'Startup, median of {0}: first frame {1:n0} ms, first reading {2:n0} ms (slowest {3:n0} ms)' -f $Starts,
        (Get-Median $timings.Frame), (Get-Median $timings.Reading), ($timings.Reading | Measure-Object -Maximum).Maximum

    # One copy per page, together, so that every page sees the same machine activity.
    $apps = foreach ($page in $Pages) { @{ Page = $page; Process = Start-App $page 'resourcemon=trace' } }
    Start-Sleep $Warmup
    foreach ($app in $apps) {
        $app.Process.Refresh()
        $window = $app.Process.MainWindowHandle
        $app.Window = $window
        if ($app.Page -eq 'Minimized') { [void][Native.User32]::ShowWindow($window, 6); continue }
        $isButton = [Windows.Automation.PropertyCondition]::new(
            [Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
        $button = [Windows.Automation.AutomationElement]::FromHandle($window).FindAll('Descendants', $isButton) |
            Where-Object { $_.Current.Name -match "^$($app.Page)\b" } | Select-Object -First 1
        $button.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern).Toggle()
    }
    Start-Sleep 5
    foreach ($app in $apps) {
        $app.Process.Refresh()
        $app.Cpu = $app.Process.TotalProcessorTime.TotalMilliseconds
        $app.Memory = @()
    }
    $from = [datetime]::UtcNow
    foreach ($i in 1..$Seconds) {
        Start-Sleep 1
        foreach ($app in $apps) { $app.Process.Refresh(); $app.Memory += , @($app.Process.WorkingSet64, $app.Process.PrivateMemorySize64) }
    }
    $to = [datetime]::UtcNow
    $rows = foreach ($app in $apps) {
        $ms = ($app.Process.TotalProcessorTime.TotalMilliseconds - $app.Cpu) / ($to - $from).TotalSeconds
        $threads = $app.Process.Threads.Count
        $peak = $app.Process.PeakWorkingSet64
        Stop-App $app.Process $app.Window
        [pscustomobject]@{
            Page = $app.Page
            'CPU ms/s' = [math]::Round($ms, 1)
            'CPU % of machine' = [math]::Round($ms / 10 / [Environment]::ProcessorCount, 3)
            'Working set MB' = [math]::Round((Get-Median ($app.Memory | ForEach-Object { $_[0] })) / 1MB, 1)
            'Private MB' = [math]::Round((Get-Median ($app.Memory | ForEach-Object { $_[1] })) / 1MB, 1)
            # From the middle on, when a long run has filled its history.
            'Late growth MB' = [math]::Round(($app.Memory[-1][1] - $app.Memory[[math]::Floor($Seconds / 2)][1]) / 1MB, 1)
            'Peak set MB' = [math]::Round($peak / 1MB, 1)
            'Frames/s' = [math]::Round(@(Get-Times $app.Page 'frame' | Where-Object { $_ -ge $from -and $_ -le $to }).Count / ($to - $from).TotalSeconds, 2)
            Threads = $threads
        }
    }
    $rows | Format-Table -AutoSize | Out-String -Width 200
}
finally {
    foreach ($app in $apps) { if (!$app.Process.HasExited) { $app.Process.Kill(); $app.Process.WaitForExit() } }
    Remove-Item -Recurse $work
}
