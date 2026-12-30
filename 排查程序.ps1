$ErrorActionPreference = 'Continue'
$outDir = Join-Path $env:USERPROFILE 'Desktop\rustdesk-diag'
$log = Join-Path $outDir 'rustdesk-diag.log'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
if (Test-Path $log) { Remove-Item $log -Force }

function W([string]$text) {
    $text | Tee-Object -FilePath $log -Append
}

function WCmd([string]$command) {
    cmd /c $command 2>&1 | ForEach-Object { W "$_" }
}

W ("==== rustdesk diag " + (Get-Date -Format 'yyyy-MM-dd HH:mm:ss') + " ====")
W ("computer=" + $env:COMPUTERNAME)
W ("user=" + $env:USERNAME)
W ("whoami=" + (whoami))
W "---- whoami /groups ----"
whoami /groups | ForEach-Object { W "$_" }
W "---- net session ----"
WCmd 'net session'

$pf = 'C:\Program Files\RustDesk'
W "---- files ----"
foreach ($name in @(
        'RustDesk.exe',
        'librustdesk.dll',
        'dxkm.sys',
        'yolo11s_best.onnx',
        'onnxruntime.dll',
        'onnxruntime_providers_shared.dll'
    )) {
    $path = Join-Path $pf $name
    if (Test-Path $path) {
        $item = Get-Item $path
        W ($name + ' OK size=' + $item.Length + ' time=' + $item.LastWriteTime)
    } else {
        W ($name + ' MISSING')
    }
}

W "---- services ----"
WCmd 'sc.exe query RustDesk'
WCmd 'sc.exe qc RustDesk'
WCmd 'sc.exe query dxkm'
WCmd 'sc.exe qc dxkm'

W "---- processes ----"
Get-CimInstance Win32_Process -Filter "Name='rustdesk.exe'" | ForEach-Object {
    $owner = Invoke-CimMethod -InputObject $_ -MethodName GetOwner
    W ("pid=" + $_.ProcessId + " owner=" + $owner.Domain + "\" + $owner.User + " cmd=" + $_.CommandLine)
}

W "---- open \\.\kmclass ----"
$sig = @'
using System;
using System.Runtime.InteropServices;
public class KmDiag {
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
  public static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr p, uint c, uint f, IntPtr t);
  [DllImport("kernel32.dll", SetLastError=true)]
  public static extern bool CloseHandle(IntPtr h);
}
'@
Add-Type $sig
$handle = [KmDiag]::CreateFile('\\.\kmclass', [uint32]3221225472, 0, [IntPtr]::Zero, 3, 0, [IntPtr]::Zero)
$err = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
W ("handle=" + $handle + " err=" + $err)
if ($handle -ne [IntPtr]::new(-1)) { [void][KmDiag]::CloseHandle($handle) }

W "---- install-dxkm ----"
$exe = Join-Path $pf 'RustDesk.exe'
$sys = Join-Path $pf 'dxkm.sys'
if ((Test-Path $exe) -and (Test-Path $sys)) {
    $proc = Start-Process -FilePath $exe -ArgumentList '--install-dxkm' -WorkingDirectory $pf -Wait -PassThru
    W ("install-dxkm exit=" + $proc.ExitCode)
    Start-Sleep -Seconds 2
    $handle2 = [KmDiag]::CreateFile('\\.\kmclass', [uint32]3221225472, 0, [IntPtr]::Zero, 3, 0, [IntPtr]::Zero)
    $err2 = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
    W ("after install-dxkm handle=" + $handle2 + " err=" + $err2)
    if ($handle2 -ne [IntPtr]::new(-1)) { [void][KmDiag]::CloseHandle($handle2) }
} else {
    W 'skip install-dxkm: RustDesk.exe or dxkm.sys missing'
}

W "---- recent MsiInstaller events ----"
Get-WinEvent -FilterHashtable @{
    LogName = 'Application'
    ProviderName = 'MsiInstaller'
    StartTime = (Get-Date).AddDays(-2)
} -ErrorAction SilentlyContinue |
    Select-Object -First 30 |
    ForEach-Object {
        $msg = ($_.Message -replace '\s+', ' ')
        if ($msg.Length -gt 300) { $msg = $msg.Substring(0, 300) }
        W ($_.TimeCreated.ToString('yyyy-MM-dd HH:mm:ss') + ' id=' + $_.Id + ' ' + $_.LevelDisplayName + ' ' + $msg)
    }

W "---- existing msi logs ----"
Get-ChildItem 'C:\Temp\rustdesk-install.log', 'C:\Temp\Msi*.log', (Join-Path $env:TEMP 'Msi*.log') -ErrorAction SilentlyContinue |
    ForEach-Object { W $_.FullName }
if (Test-Path 'C:\Temp\rustdesk-install.log') {
    Copy-Item 'C:\Temp\rustdesk-install.log' (Join-Path $outDir 'rustdesk-install.log') -Force
    W 'copied C:\Temp\rustdesk-install.log'
    Select-String -Path 'C:\Temp\rustdesk-install.log' -Pattern 'Error|return value 3|MainEngineThread returned' |
        Select-Object -Last 40 |
        ForEach-Object { W $_.Line }
}

W "---- rustdesk logs ----"
$roots = @(
    (Join-Path $env:SystemRoot 'System32\config\systemprofile\AppData\Roaming\RustDesk\log'),
    (Join-Path $env:SystemRoot 'ServiceProfiles\LocalService\AppData\Roaming\RustDesk\log'),
    (Join-Path $env:APPDATA 'RustDesk\log')
)
foreach ($root in $roots) {
    if (-not (Test-Path $root)) {
        W ("missing " + $root)
        continue
    }
    W ("root " + $root)
    Get-ChildItem $root -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object {
        $rel = $_.FullName.Substring($root.Length).TrimStart('\')
        $dest = Join-Path $outDir (Join-Path 'logs' $rel)
        New-Item -ItemType Directory -Force -Path (Split-Path $dest) | Out-Null
        Copy-Item $_.FullName $dest -Force
        W ("copied " + $_.FullName + " size=" + $_.Length + " time=" + $_.LastWriteTime)
    }
}

W "---- yolo/dxkm lines ----"
Get-ChildItem $outDir -Recurse -Filter '*CURRENT.log' -ErrorAction SilentlyContinue | ForEach-Object {
    $hits = Select-String -Path $_.FullName -Pattern 'yolo:|dxkm:|Failed to install dxkm|start --server' -ErrorAction SilentlyContinue
    if ($hits) {
        W ("file " + $_.FullName)
        $hits | ForEach-Object { W $_.Line }
    }
}

W "==== done ===="
Write-Host ("Log written to " + $log)
