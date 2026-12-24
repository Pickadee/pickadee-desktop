# What each side of a running import does, read from Windows' counters only (touches no file):
# the card's disk (reads, how long each read takes, how busy it is) and the network adapter that
# reaches the library (bytes sent = library writes, bytes received = read-back and other reads).
#
#   powershell -File tools\perf\import_sides.ps1 -Drive E -Seconds 30 [-Out data\dev\perf\import_sides.csv]

param(
    [string]$Drive = "E",
    [int]$Seconds = 30,
    [string]$Out = ""
)

$disk = (Get-Counter -ListSet PhysicalDisk).PathsWithInstances |
    Where-Object { $_ -match "\(\d+ $Drive`:\)\\Disk Read Bytes/sec$" } |
    ForEach-Object { ($_ -split '\\')[1] } | Select-Object -First 1
if (-not $disk) { throw "no physical disk for ${Drive}:" }
$nic = (Get-Counter -ListSet "Network Interface").PathsWithInstances |
    Where-Object { $_ -match "Bytes Sent/sec$" -and $_ -notmatch "Hyper-V|isatap|Teredo|Loopback" } |
    ForEach-Object { ($_ -split '\\')[1] }

$paths = @(
    "\$disk\Disk Read Bytes/sec",
    "\$disk\Disk Reads/sec",
    "\$disk\Avg. Disk sec/Read",
    "\$disk\% Idle Time"
)
foreach ($n in $nic) { $paths += "\$n\Bytes Sent/sec"; $paths += "\$n\Bytes Received/sec" }
$paths += "\Process(pickadee*)\IO Read Bytes/sec"
$paths += "\Process(pickadee*)\IO Write Bytes/sec"

$samples = Get-Counter -Counter $paths -SampleInterval 1 -MaxSamples $Seconds
$rows = foreach ($s in $samples) {
    $row = [ordered]@{ time = $s.Timestamp.ToString("HH:mm:ss") }
    foreach ($c in $s.CounterSamples) {
        $name = ($c.Path -split '\\')[-1]
        $key = if ($c.Path -match "physicaldisk") { "card $name" } elseif ($c.Path -match "network interface") { "net $name" } else { "app $name" }
        if ($row.Contains($key)) { $row[$key] += $c.CookedValue } else { $row[$key] = $c.CookedValue }
    }
    [pscustomobject]$row
}
if ($Out) { $rows | Export-Csv -NoTypeInformation -Path $Out }

$avg = { param($k) ($rows | Measure-Object -Property $k -Average).Average }
$mb = 1e6
$cardRead = & $avg "card disk read bytes/sec"
$reads = & $avg "card disk reads/sec"
$lat = & $avg "card avg. disk sec/read"
$idle = & $avg "card % idle time"
# The card's rate while it is reading: what it read over the share of the time it was busy.
$busy = $rows | Where-Object { $_."card % idle time" -lt 95 }
$busyRate = ($busy | ForEach-Object { $_."card disk read bytes/sec" / [math]::Max(0.05, (100 - $_."card % idle time") / 100) } | Measure-Object -Average).Average
$sent = & $avg "net bytes sent/sec"
$recv = & $avg "net bytes received/sec"
"over $Seconds s:"
"  card: {0:N1} MB/s read, {1:N0} reads/s, {2:N1} ms a read, idle {3:N0}%" -f ($cardRead / $mb), $reads, ($lat * 1000), $idle
if ($busy) {
    "  card while busy: {0:N1} MB/s ({1:N2} MB a read, over {2} busy seconds)" -f ($busyRate / $mb), ($cardRead / [math]::Max(1, $reads) / $mb), @($busy).Count
}
"  network: {0:N1} MB/s sent (writes), {1:N1} MB/s received (read-back and other reads)" -f ($sent / $mb), ($recv / $mb)
"  network peak 1 s: {0:N1} MB/s sent, {1:N1} MB/s received" -f (($rows | Measure-Object "net bytes sent/sec" -Maximum).Maximum / $mb), (($rows | Measure-Object "net bytes received/sec" -Maximum).Maximum / $mb)
