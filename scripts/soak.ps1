# Soak test: samples Rustpaw's memory and CPU for a long run (48 hours by default) and writes a
# CSV, then reports the start, peak and end working set and the average CPU.
#   powershell -File scripts/soak.ps1 -Hours 48 -Out soak.csv
# Start Rusty first. A steady climb in working_mb over hours means a leak.
param(
    [double]$Hours = 48,
    [int]$IntervalSeconds = 60,
    [string]$Out = "soak-$(Get-Date -Format yyyyMMdd-HHmm).csv"
)
$ErrorActionPreference = 'Stop'

$p = Get-Process rustpaw -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $p) { throw 'Rustpaw is not running.' }
$cores = [Environment]::ProcessorCount
"time,working_mb,private_mb,cpu_percent,handles,threads" | Set-Content $Out
$end = (Get-Date).AddHours($Hours)
$lastCpu = $p.TotalProcessorTime.TotalSeconds
$lastAt = Get-Date
$rows = @()
Write-Host "Sampling rustpaw (pid $($p.Id)) every $IntervalSeconds s for $Hours h into $Out"
while ((Get-Date) -lt $end) {
    Start-Sleep -Seconds $IntervalSeconds
    $p = Get-Process -Id $p.Id -ErrorAction SilentlyContinue
    if (-not $p) { Write-Warning 'Rustpaw exited.'; break }
    $now = Get-Date
    $cpu = $p.TotalProcessorTime.TotalSeconds
    $pct = [math]::Round(100 * ($cpu - $lastCpu) / ($now - $lastAt).TotalSeconds / $cores, 2)
    $lastCpu = $cpu; $lastAt = $now
    $row = [pscustomobject]@{
        time = $now.ToString('s'); working_mb = [math]::Round($p.WorkingSet64 / 1MB, 1)
        private_mb = [math]::Round($p.PrivateMemorySize64 / 1MB, 1); cpu_percent = $pct
        handles = $p.HandleCount; threads = $p.Threads.Count
    }
    $rows += $row
    "$($row.time),$($row.working_mb),$($row.private_mb),$($row.cpu_percent),$($row.handles),$($row.threads)" | Add-Content $Out
}
if ($rows.Count -gt 0) {
    $ws = $rows | Measure-Object working_mb -Maximum -Average
    $cpu = $rows | Measure-Object cpu_percent -Average
    Write-Host ("working set: start {0} MB, peak {1} MB, end {2} MB; average CPU {3:N2}%; handles {4} -> {5}" -f `
        $rows[0].working_mb, $ws.Maximum, $rows[-1].working_mb, $cpu.Average, $rows[0].handles, $rows[-1].handles)
}
