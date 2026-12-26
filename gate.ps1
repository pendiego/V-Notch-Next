# Runs in the interactive user session. Never touches the real settings: the app gets scratch APPDATA folders.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Out,
    [string]$Settings = '',
    [int]$Rounds = 3, [int]$RestS = 60, [int]$MeasureS = 120,
    [string]$Phases = 'env,mem,bench,window,invisible'
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
$log = Join-Path $Out 'result.txt'
function Say($t) { "$(Get-Date -Format HH:mm:ss) $t" | Out-File $log -Append -Encoding utf8 }
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct P { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(P p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out P p);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
}
'@
[W]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null

$script:n = 0
function Start-App([string[]]$Flags) {
    $script:n++
    $home_ = Join-Path $Out "run$($script:n)"
    New-Item -ItemType Directory -Force "$home_\roaming\V-Notch", "$home_\local\V-Notch" | Out-Null
    if ($Settings) { Copy-Item $Settings "$home_\roaming\V-Notch\settings.json" }
    $env:APPDATA = "$home_\roaming"; $env:LOCALAPPDATA = "$home_\local"
    $a = @{ FilePath = $Exe; PassThru = $true }
    if ($Flags) { $a.ArgumentList = $Flags }
    $p = Start-Process @a
    Start-Sleep 5
    if ($p.HasExited) { Say "EXITED early code=$($p.ExitCode) flags=$Flags"; return $null }
    [pscustomobject]@{ P = $p; Log = "$home_\local\V-Notch\vnotch-rs.log" }
}
function Stop-App($app) { if ($app -and -not $app.P.HasExited) { $app.P.Kill(); $app.P.WaitForExit() } ; Start-Sleep 2 }
function Median($v) { $s = @($v | Sort-Object); $s[[int][math]::Floor($s.Count / 2)] }
function Logged($app, $pattern) { Get-Content $app.Log -ErrorAction SilentlyContinue | Select-String $pattern | ForEach-Object Line }

function Measure-App([string]$Name, [string[]]$Flags) {
    $app = Start-App $Flags
    if (-not $app) { return $null }
    if ($Flags) {
        for ($i = 0; $i -lt 60 -and -not (Logged $app 'warm: 5 openings done'); $i++) { Start-Sleep 1 }
        if (-not (Logged $app 'warm: 5 openings done')) { Say "$Name warm-up never finished" }
    }
    Start-Sleep $RestS
    $app.P.Refresh(); $cpu = $app.P.TotalProcessorTime; $t = [Diagnostics.Stopwatch]::StartNew()
    $priv = @(); $ws = @()
    while ($t.Elapsed.TotalSeconds -lt $MeasureS) {
        $q = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($app.P.Id)"
        $app.P.Refresh()
        $priv += $q.WorkingSetPrivate / 1MB; $ws += $app.P.WorkingSet64 / 1MB
        Start-Sleep 10
    }
    $app.P.Refresh()
    $pct = ($app.P.TotalProcessorTime - $cpu).TotalSeconds / $t.Elapsed.TotalSeconds * 100
    $r = [pscustomobject]@{ Priv = Median $priv; Ws = Median $ws; Cpu = $pct }
    Say ("{0} private={1:N1} MB total={2:N1} MB cpu={3:N3}% of a core" -f $Name, $r.Priv, $r.Ws, $r.Cpu)
    foreach ($l in (Logged $app 'ERROR|PANIC')) { Say "  $Name log: $l" }
    Stop-App $app
    $r
}
function Shot([int]$x, [int]$y, [int]$w, [int]$h, [string]$name) {
    $b = New-Object Drawing.Bitmap $w, $h
    $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen($x, $y, 0, 0, $b.Size); $g.Dispose()
    if ($name) { $b.Save((Join-Path $Out "$name.png")) }
    $b
}
function Probe-Window($app) {
    $line = Logged $app 'GPUI-PROBE.*window hwnd=' | Select-Object -Last 1
    if ($line -notmatch 'hwnd=(-?\d+) at (-?\d+),(-?\d+) (\d+)x(\d+)') { Say 'probe window never logged'; Logged $app '.' | ForEach-Object { Say "  $_" }; return $null }
    [pscustomobject]@{ H = [IntPtr][int64]$Matches[1]; X = [int]$Matches[2]; Y = [int]$Matches[3]; W = [int]$Matches[4]; Ht = [int]$Matches[5] }
}
function At([int]$x, [int]$y) { $p = New-Object W+P; $p.X = $x; $p.Y = $y; [W]::GetAncestor([W]::WindowFromPoint($p), 2) }
function ClassOf([IntPtr]$h) { $s = New-Object Text.StringBuilder 200; [W]::GetClassName($h, $s, 200) | Out-Null; $s.ToString() }

# Clicks only when the press is certain to land on the probe; otherwise returns why it did not click.
function Click-Probe([IntPtr]$h, [int]$x, [int]$y) {
    if ($h -eq [IntPtr]::Zero) { return 'no probe window' }
    if (Get-Process LogonUI -ErrorAction SilentlyContinue) { return 'session locked' }
    if ([W]::GetForegroundWindow() -eq [IntPtr]::Zero) { return 'no foreground window' }
    $old = New-Object W+P
    if (-not [W]::GetCursorPos([ref]$old)) { return 'cursor unreadable' }
    if (-not [W]::SetCursorPos($x, $y)) { return 'cursor not moved' }
    try {
        Start-Sleep -Milliseconds 200
        $now = New-Object W+P
        if (-not [W]::GetCursorPos([ref]$now)) { return 'cursor unreadable' }
        if ($now.X -ne $x -or $now.Y -ne $y) { return "cursor at $($now.X),$($now.Y)" }
        if ([W]::WindowFromPoint($now) -ne $h) { return "point belongs to $(ClassOf (At $x $y))" }
        [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep 2
    } finally { [W]::SetCursorPos($old.X, $old.Y) | Out-Null }
}

try {
    if ($Phases -match 'env') {
        Get-CimInstance Win32_VideoController | ForEach-Object { Say "gpu $($_.Name) driver $($_.DriverVersion) $($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution)@$($_.CurrentRefreshRate)" }
        Say "locked=$([bool](Get-Process LogonUI -ErrorAction SilentlyContinue)) exe=$((Get-Item $Exe).Length) bytes"
    }
    if ($Phases -match 'mem') {
        $a = @(); $d = @()
        for ($i = 1; $i -le $Rounds; $i++) {
            $a += Measure-App "A$i" @()
            $d += Measure-App "D$i" @('--gpui-probe-warm')
        }
        if ($a.Count -and $d.Count) {
            Say ("MEDIAN A private={0:N1} total={1:N1} cpu={2:N3}" -f (Median $a.Priv), (Median $a.Ws), (Median $a.Cpu))
            Say ("MEDIAN D private={0:N1} total={1:N1} cpu={2:N3}" -f (Median $d.Priv), (Median $d.Ws), (Median $d.Cpu))
        }
    }
    if ($Phases -match 'bench') {
        $app = Start-App @('--gpui-probe-bench'); Start-Sleep 60
        Logged $app 'GPUI-PROBE|ERROR' | ForEach-Object { Say "bench $_" }
        Stop-App $app
    }
    if ($Phases -match 'window') {
        $app = Start-App @('--gpui-probe'); Start-Sleep 3
        $w = Probe-Window $app
        if ($w) {
            $k = [W]::GetDpiForWindow($w.H) / 96.0
            $cx = $w.X + [int]($w.W / 2); $cy = $w.Y + [int](16 * $k)
            $r = New-Object W+R; [W]::GetWindowRect($w.H, [ref]$r) | Out-Null
            Say ("scale={0} rect={1},{2},{3},{4} style=0x{5:X8} ex=0x{6:X8}" -f $k, $r.L, $r.T, $r.Rt, $r.B, [W]::GetWindowLong($w.H, -16), [W]::GetWindowLong($w.H, -20))
            Say "over the pill hits probe=$((At $cx $cy) -eq $w.H)"
            foreach ($dx in @(-140, 140)) { $o = At ($cx + [int]($dx * $k)) $cy; Say "beside the pill ($dx dip) hits probe=$($o -eq $w.H) class=$(ClassOf $o)" }
            $o = At $cx ($cy + [int](60 * $k)); Say "below the pill hits probe=$($o -eq $w.H) class=$(ClassOf $o)"
            (Shot $w.X $w.Y $w.W $w.Ht 'closed').Dispose()
            $before = [W]::GetForegroundWindow()
            $why = Click-Probe $w.H $cx $cy
            if ($why) { Say "CLICK SKIPPED ($why): foreground test not done" }
            else {
                $after = [W]::GetForegroundWindow()
                Say "foreground before=$before after=$after same=$($before -eq $after) class=$(ClassOf $before)"
                $low = At $cx ($cy + [int](200 * $k)); Say "after the click the open page hits probe=$($low -eq $w.H)"
                (Shot $w.X $w.Y $w.W $w.Ht 'open').Dispose()
            }
        }
        Stop-App $app
    }
    if ($Phases -match 'invisible') {
        foreach ($flag in @('--gpui-probe-open', '--gpui-probe-invisible')) {
            $app = Start-App @('--gpui-probe-open', $flag); Start-Sleep 3
            $w = Probe-Window $app
            if ($w) { (Shot $w.X $w.Y $w.W $w.Ht ("capture" + $flag.Replace('--gpui-probe', ''))).Dispose() }
            Stop-App $app
        }
    }
    Say 'DONE'
} catch { Say "FAILED $_ $($_.ScriptStackTrace)" }
