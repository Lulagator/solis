# dene.ps1 dosya sürüm makine: yayınlanacak solis.exe'ye son bakış.
param([string]$File, [string]$Version, [string]$Machine)
$ErrorActionPreference = 'Stop'
$path = (Resolve-Path $File).Path

$bytes = [IO.File]::ReadAllBytes($path)
$found = '{0:x4}' -f [BitConverter]::ToUInt16($bytes, [BitConverter]::ToInt32($bytes, 0x3C) + 4)
if ($found -ne $Machine) { throw "dosya $found işlemcisi için, $Machine olmalı" }

$info = (Get-Item $path).VersionInfo
if ($info.ProductName -ne 'Solis' -or $info.ProductVersion -ne $Version) { throw "özelliklerinde '$($info.ProductName) $($info.ProductVersion)' yazıyor" }

# On saniye sonra hâlâ çalışıyor olmalı. SOLIS_TEST: açılışa kaydolmaz.
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'Solis yalnızca GitHub''ın geçici makinesinde açılıp denenir.' }
$env:SOLIS_TEST = '1'
$run = Start-Process $path -PassThru
Start-Sleep 10
$run.Refresh()
if ($run.HasExited) { throw "açılır açılmaz kapandı: $($run.ExitCode)" }
"$found, $($info.ProductVersion), $([math]::Round($bytes.Length / 1MB, 1)) MB, açılışta $([math]::Round($run.WorkingSet64 / 1MB)) MB bellek"
Stop-Process -Id $run.Id -Force
