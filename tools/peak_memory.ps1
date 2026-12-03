# Runs a command and reports its peak working set and peak private bytes,
# sampled every 100 ms (development only).
# Usage: powershell -File tools/peak_memory.ps1 <exe> <args...>
param([Parameter(Mandatory)][string]$Exe, [Parameter(ValueFromRemainingArguments)][string[]]$Rest)
$p = Start-Process -FilePath $Exe -ArgumentList $Rest -PassThru -NoNewWindow
$ws = 0; $priv = 0
while (-not $p.HasExited) {
    try { $p.Refresh(); $ws = [Math]::Max($ws, $p.PeakWorkingSet64); $priv = [Math]::Max($priv, $p.PrivateMemorySize64) } catch {}
    Start-Sleep -Milliseconds 100
}
"peak working set {0:N0} MB, peak private (sampled) {1:N0} MB, exit {2}" -f ($ws / 1MB), ($priv / 1MB), $p.ExitCode
