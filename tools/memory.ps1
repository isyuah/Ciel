# Run from the Ciel root using PowerShell 7. Metrics are in MiB.
param(
    [string]$Exe = 'target/release/ciel.exe',
    [string]$Output = 'target/memory.jsonl',
    [string]$Video,
    [ValidateRange(1,100)][int]$Runs = 3,
    [ValidateRange(5,86400)][int]$Seconds = 15,
    [ValidateRange(10,1000)][int]$SampleMs = 450,
    [switch]$Trace,
    [switch]$Native,
    [switch]$KeepVisible,
    [ValidateSet('blank','text','default','solid','static','video','plain','stress','soak','fonts','images','chat','video-chat','video-stress','video-fonts','restore')]
    [string[]]$Cases = @('default','solid','static','video','stress')
)
$ErrorActionPreference = 'Stop'
$binary = (Resolve-Path $Exe).Path
if ($Native -and !('CielWorkingSet' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot WorkingSet.cs)
}
# Rune also creates a visible thread event target. Process.MainWindowHandle can
# select that helper while the app is starting or after restoring a window.
if (!('CielBenchWindow' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class CielBenchWindow {
    // Same PROCESS_MEMORY_COUNTERS_EX2 layout used by procwatch. Sample the
    // child directly: a system-wide CIM process query can outlast a short run.
    [StructLayout(LayoutKind.Sequential)]
    public struct Memory {
        public uint Size, PageFaultCount;
        public UIntPtr PeakWorkingSet, WorkingSet, PeakPaged, Paged, PeakNonPaged, NonPaged;
        public UIntPtr Pagefile, PeakPagefile, PrivateBytes, WorkingSetPrivate;
        public ulong SharedCommit;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct Io {
        public ulong Reads, Writes, Other, ReadBytes, WriteBytes, OtherBytes;
    }
    [DllImport("kernel32.dll")]
    static extern bool K32GetProcessMemoryInfo(IntPtr process, ref Memory counters, uint size);
    [DllImport("kernel32.dll", SetLastError=true)]
    static extern bool GetProcessIoCounters(IntPtr process, out Io counters);
    public static Memory ReadMemory(IntPtr handle) {
        var m = new Memory { Size = (uint)Marshal.SizeOf<Memory>() };
        if (!K32GetProcessMemoryInfo(handle, ref m, m.Size) || m.WorkingSetPrivate == UIntPtr.Zero)
            return default;
        return m;
    }
    public static ulong ReadBytes(IntPtr handle) {
        if (!GetProcessIoCounters(handle, out Io io))
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        return io.ReadBytes;
    }

    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr hwnd, out int pid);
    [DllImport("user32.dll")]
    public static extern bool ShowWindowAsync(IntPtr hwnd, int cmd);
    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")]
    static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
    public static bool KeepVisible(IntPtr hwnd) {
        // Keep the test window partly visible at the right edge without taking focus.
        // SWP_ASYNCWINDOWPOS keeps the sampler running during a slow first draw.
        const uint asyncNoSizeOrActivation = 0x4000 | 0x0001 | 0x0010;
        return SetWindowPos(hwnd, new IntPtr(-1), Math.Max(0, GetSystemMetrics(0)-180), 24, 0, 0, asyncNoSizeOrActivation);
    }
    [DllImport("user32.dll")]
    static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")]
    static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);
    public static IntPtr Find(int processId) {
        IntPtr hwnd = IntPtr.Zero;
        while ((hwnd = FindWindowEx(IntPtr.Zero, hwnd, "RuneWindow", null)) != IntPtr.Zero) {
            GetWindowThreadProcessId(hwnd, out int owner);
            if (owner == processId) return hwnd;
        }
        return IntPtr.Zero;
    }
    public static bool Close(int processId) {
        IntPtr hwnd = Find(processId);
        return hwnd != IntPtr.Zero && PostMessage(hwnd, 0x0010, IntPtr.Zero, IntPtr.Zero);
    }
}
'@
}
function Read-Config($Name) {
    $path = Join-Path $env:LOCALAPPDATA "Ciel/$Name.json"
    if (Test-Path $path) { return Get-Content $path -Raw | ConvertFrom-Json -AsHashtable }
    return @{}
}
$fonts = (Read-Config interface).fonts ?? @('','','','')
$source = if ($Video) { $Video } else { (Read-Config appearance).wallpaper }
function Percentile($Values, $Fraction) {
    $sorted = @($Values | Sort-Object)
    if ($sorted.Count) { return $sorted[[Math]::Floor(($sorted.Count - 1) * $Fraction)] }
}
function Read-ProcessMemory($Process) {
    $counters = [CielBenchWindow]::ReadMemory($Process.Handle)
    if ($counters.WorkingSetPrivate -eq [UIntPtr]::Zero) {
        # Older Windows versions do not provide the EX2 fields.
        $counters = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($Process.Id)"
        if (!$counters) { throw 'Missing process counters' }
    }
    return $counters
}
function Measure-Case($CaseName, $Dir) {
    $config = New-Item -ItemType Directory -Path (Join-Path $Dir Ciel)
    $isVideo = $CaseName -in 'video','plain','soak','video-chat','video-stress','video-fonts','restore'
    $scenario = $CaseName -replace '^video-', ''
    # Pin the scene independently of the desktop background and transcoding preferences.
    $style = @{
        background = if ($isVideo -or $CaseName -eq 'static') { 'Wallpaper' } else { 'Solid' }
        hardware_cache = $false
    }
    if ($isVideo) {
        if (!$source -or $source -notmatch '\.(mp4|mov|m4v)$') { throw 'Pass -Video PATH' }
        $style.wallpaper = (Resolve-Path -LiteralPath $source).Path
    }
    if ($CaseName -eq 'plain') {
        $style.glass = 'Plain'
        $style.content = @{glass='Plain'}
    }
    $style | ConvertTo-Json | Set-Content (Join-Path $config appearance.json) -Encoding utf8NoBOM
    if ($CaseName -ne 'default') {
        @{fonts=$fonts} | ConvertTo-Json | Set-Content (Join-Path $config interface.json) -Encoding utf8NoBOM
    }
    $info = [Diagnostics.ProcessStartInfo]::new($binary)
    $info.WorkingDirectory = $Dir
    $info.UseShellExecute = $false
    $info.RedirectStandardError = $true
    $info.RedirectStandardOutput = $true
    $info.Environment['LOCALAPPDATA'] = $Dir
    $info.Environment['XDG_CONFIG_HOME'] = $Dir
    $info.Environment['CIEL_BENCH'] = $CaseName
    if ($Native) { $info.Environment['PROCWATCH_ALLOC_SITES'] = $Dir }
    $info.Environment['RUNE_VIDEO_LOG'] = if ($Seconds -le 300) { 'frames' } else { '1' }
    $info.ArgumentList.Add('--native')
    if ($Trace) {
        $info.ArgumentList.Add('--trace')
        $info.ArgumentList.Add((Join-Path $Dir frames.jsonl))
    }
    $scene = switch ($scenario) {
        stress { 'stress' }
        chat { 'conversation' }
        restore { 'conversation' }
        images { 'attachments' }
        fonts { 'appearance' }
    }
    if ($scene) {
        $info.ArgumentList.Add('--scene')
        $info.ArgumentList.Add($scene)
    }
    $steps = switch ($scenario) {
        stress { '[{"t":1,"type":"tap","key":"stream"},{"t":2,"type":"scroll","key":"timeline","dy":-2500,"dur":3}]' }
        fonts { '[{"t":1,"type":"tap","key":"tab-Fonts"},{"t":1.7,"type":"tap","key":"font-3"},{"t":2.4,"type":"scroll","key":"font-list","dy":3200,"dur":1.5},{"t":4.2,"type":"key","name":"Escape"}]' }
        images { '[{"t":1.3,"type":"tap","key":"preview-0"},{"t":3,"type":"tap","key":"close-image"}]' }
    }
    if ($steps) {
        $scriptFile = Join-Path $Dir steps.json
        $steps | Set-Content $scriptFile
        $info.ArgumentList.Add('--window-script')
        $info.ArgumentList.Add($scriptFile)
    }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $proc = [Diagnostics.Process]::Start($info)
    $stderr = $proc.StandardError.ReadToEndAsync()
    $stdout = $proc.StandardOutput.ReadToEndAsync()
    $points = [Collections.Generic.List[object]]::new()
    try {
        $hwnd = [CielBenchWindow]::Find($proc.Id)
        while ($hwnd -eq [IntPtr]::Zero -and $timer.Elapsed.TotalSeconds -lt 10 -and !$proc.HasExited) {
            Start-Sleep -Milliseconds 20
            $hwnd = [CielBenchWindow]::Find($proc.Id)
        }
        if ($hwnd -eq [IntPtr]::Zero) { throw 'Native window did not open' }
        $startup = $timer.ElapsedMilliseconds
        if ($KeepVisible -and ![CielBenchWindow]::KeepVisible($hwnd)) { throw 'Could not position benchmark window' }
        $gpuFilter = "Name LIKE 'pid_$($proc.Id)[_]%'"
        $phase = 'visible'
        do {
            if ($CaseName -eq 'restore') {
                $elapsed = $timer.Elapsed.TotalSeconds
                if ($phase -eq 'visible' -and $elapsed -ge $Seconds * 0.25) {
                    if (![CielBenchWindow]::ShowWindowAsync($hwnd,6)) { throw 'Minimize failed' }
                    $phase = 'minimizing'
                }
                if ($phase -eq 'minimizing' -and [CielBenchWindow]::IsIconic($hwnd)) { $phase = 'hidden' }
                if ($phase -eq 'hidden' -and $elapsed -ge $Seconds * 0.65) {
                    if (![CielBenchWindow]::ShowWindowAsync($hwnd,9)) { throw 'Restore failed' }
                    $phase = 'restoring'
                }
                if ($phase -eq 'restoring' -and ![CielBenchWindow]::IsIconic($hwnd)) { $phase = 'restored' }
            }
            $m = Read-ProcessMemory $proc
            $points.Add([ordered]@{
                t=[Math]::Round($timer.Elapsed.TotalSeconds,2)
                phase=$phase
                private=[Math]::Round([uint64]$m.WorkingSetPrivate / 1MB,2)
                ws=[Math]::Round([uint64]$m.WorkingSet / 1MB,2)
                commit=[Math]::Round([uint64]$m.PrivateBytes / 1MB,2)
                read_mib=[Math]::Round([CielBenchWindow]::ReadBytes($proc.Handle) / 1MB,2)
            })
            Start-Sleep -Milliseconds $SampleMs
        } while ($timer.Elapsed.TotalSeconds -lt $Seconds)
        $cpu = 100 * $proc.TotalProcessorTime.TotalSeconds / $timer.Elapsed.TotalSeconds
        if ($Native) {
            $nativeTime = [Math]::Round($timer.Elapsed.TotalSeconds,2)
            $nativeCounters = Read-ProcessMemory $proc
            $nativePages = [CielWorkingSet]::Capture($proc.Handle, $proc.Id, $Dir)
        }
        $gpu = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Filter $gpuFilter
        $engines = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter $gpuFilter
        $proc.Refresh()
        $report = [ordered]@{case=$CaseName; startup_ms=$startup; peak_ws=[Math]::Round($proc.PeakWorkingSet64/1MB,2)}
        $report.background = $style.background
        $report.hardware_cache = $style.hardware_cache
        $report.cpu = [Math]::Round($cpu,2)
        if ($Native) {
            $report.native = [ordered]@{
                t=$nativeTime
                privateBytes=[uint64]$nativeCounters.WorkingSetPrivate
                wsBytes=[uint64]$nativeCounters.WorkingSet
                heapCount=$nativePages.HeapCount
                heapBusyBytes=$(if ($nativePages.HeapCount) { $nativePages.HeapBusyBytes })
                writeCombinedBytes=$nativePages.WriteCombinedBytes
                largestAnonymousBytes=$nativePages.LargestAnonymousBytes
                regions=$nativePages.Regions
            }
        }
        $report.peak_private = ($points.private | Measure-Object -Maximum).Maximum
        $report.last = $points[-1].private
        if ($CaseName -eq 'restore') {
            if ($phase -ne 'restored') { throw 'Incomplete minimize and restore cycle' }
            foreach ($state in 'visible','hidden','restored') {
                $samples = @($points | Where-Object phase -eq $state)
                $report[$state] = Percentile $samples.private 0.5
            }
        }
        $stable = @($points | Where-Object { $_.t -ge [Math]::Min(10,$Seconds / 2) })
        foreach ($key in 'private','ws','commit') { $report[$key] = Percentile $stable.$key 0.5 }
        foreach ($key in 'DedicatedUsage','SharedUsage') {
            if ($gpu) { $report[$key] = [Math]::Round(($gpu | Measure-Object $key -Sum).Sum / 1MB,2) }
        }
        foreach ($engine in 'VideoDecode','3D','Copy') {
            $report[$engine] = ($engines | Where-Object Name -Like "*_engtype_$engine" | Measure-Object UtilizationPercentage -Sum).Sum
        }
    } finally {
        if (!$proc.HasExited) {
            [void][CielBenchWindow]::Close($proc.Id)
            if (!$proc.WaitForExit(5000)) { $proc.Kill(); $proc.WaitForExit(); throw 'Close timeout' }
        }
        $exitCode = $proc.ExitCode
        $log = $stderr.GetAwaiter().GetResult() + [Environment]::NewLine + $stdout.GetAwaiter().GetResult()
        $proc.Dispose()
    }
    if ($exitCode) { throw "Ciel terminated with exit code $exitCode" }
    if ($log -match '(?m)^.*(?:panicked|no element|missing key|rune-script-error|failed: ).*$') { throw $Matches[0] }
    if ($steps -and $log -notmatch 'rune-script-done') { throw "Incomplete window script for $CaseName" }
    $pictures = [regex]::Matches($log, 'rune video\s+(\d+) us: pull .+? picture ([\d.]+)')
    if ($pictures.Count -gt 2) {
        $report.pts_backwards = 0
        $intervals = for ($i=1; $i -lt $pictures.Count; $i++) {
            if ([double]$pictures[$i].Groups[2].Value -lt [double]$pictures[$i-1].Groups[2].Value) {
                $report.pts_backwards++
            }
            ([long]$pictures[$i].Groups[1].Value - [long]$pictures[$i-1].Groups[1].Value)/1000
        }
        $report.pictures = $pictures.Count
        $report.last_pts = [double]$pictures[-1].Groups[2].Value
        $report.interval_ms = @(foreach ($q in 0.5,0.95,0.99) { Percentile $intervals $q })
        $report.fps = [Math]::Round(1000/($intervals | Measure-Object -Average).Average,2)
        $report.over_50ms = @($intervals | Where-Object { $_ -gt 50 }).Count
    }
    if ($log -match '(?m)^ciel-memory (.+)$') { $report.analysis = $Matches[1] | ConvertFrom-Json }
    if ($Trace) {
        $frames = Get-Content (Join-Path $Dir frames.jsonl) | ForEach-Object { $_ | ConvertFrom-Json -Depth 100 }
        # The first record describes the trace. Only subsequent records are frames.
        $frames = @($frames | Select-Object -Skip 1)
        $report.frames = $frames.Count
        $report.trace_ms = $frames[-1].t
        $report.commits = @($frames | Where-Object commit).Count
        $report.bySecond = @($frames | Group-Object { [Math]::Floor($_.t / 1000) } | ForEach-Object {
            [ordered]@{second=[int]$_.Name; frames=$_.Count; commits=@($_.Group | Where-Object commit).Count}
        })
        $report.cpu_ms = @(foreach ($q in 0.5,0.95,0.99) { Percentile $frames.quality.cpu_ms $q })
    }
    if ($isVideo) {
        $report.playbackObserved = ($pictures.Count -gt 2 -or $report.VideoDecode -gt 0)
        if (!$report.playbackObserved) { throw "No video playback observed for $CaseName. Keep the window visible with -KeepVisible." }
        $opens = [regex]::Matches($log, 'first picture decoded at ([0-9]+) us; (hardware|software) decoder, (GPU|CPU) pictures')
        $report.decoderOpens = $opens.Count
        $report.decoders = @(foreach ($open in $opens) {
            [ordered]@{ first_ms=([int64]$open.Groups[1].Value/1000); mode=$open.Groups[2].Value; frames=$open.Groups[3].Value }
        })
        $report.hardware = $log -match 'hardware decoder, GPU pictures'
        $report.deviceChanges = [regex]::Matches($log, 'GPU device (?:changed|was lost)').Count
    }
    $report | ConvertTo-Json -Depth 8 -Compress
    $report.samples = $points
    $report | ConvertTo-Json -Depth 8 -Compress | Add-Content -Path $Output
}
for ($i=0; $i -lt $Runs; $i++) {
    foreach ($name in $Cases) {
        $dir = [IO.Directory]::CreateTempSubdirectory('ciel-bench-')
        try { Measure-Case $name $dir.FullName } finally {
            if ($dir.Parent.FullName -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and $dir.Name.StartsWith('ciel-bench-')) {
                Remove-Item -LiteralPath $dir.FullName -Force -Recurse
            }
        }
    }
}
