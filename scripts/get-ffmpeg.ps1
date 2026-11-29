# 一键把 ffmpeg / ffprobe 下载到程序同级的 bin/ 目录（绿色版做法）
# 用法：在 PowerShell 里执行  powershell -ExecutionPolicy Bypass -File scripts\get-ffmpeg.ps1
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
if (-not $root) { $root = (Get-Location).Path }
$binDir = Join-Path $root 'bin'

if ((Test-Path (Join-Path $binDir 'ffmpeg.exe')) -and (Test-Path (Join-Path $binDir 'ffprobe.exe'))) {
    Write-Host "bin\ 里已经有 ffmpeg / ffprobe，跳过下载。"
    exit 0
}

$url = 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip'
$zip = Join-Path $env:TEMP 'videocrop-ffmpeg.zip'
$tmp = Join-Path $env:TEMP 'videocrop-ffmpeg-extract'

Write-Host "下载 ffmpeg（约 90 MB，仅需一次）..."
Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing

Write-Host "解压..."
if (Test-Path $tmp) { Remove-Item $tmp -Recurse -Force }
Expand-Archive -LiteralPath $zip -DestinationPath $tmp -Force

$ffmpeg = Get-ChildItem -LiteralPath $tmp -Recurse -Filter 'ffmpeg.exe' | Select-Object -First 1
if (-not $ffmpeg) { throw "压缩包里没找到 ffmpeg.exe" }
$srcBin = $ffmpeg.Directory.FullName

if (-not (Test-Path $binDir)) { New-Item -ItemType Directory -Path $binDir | Out-Null }
foreach ($name in @('ffmpeg.exe','ffprobe.exe')) { Copy-Item -LiteralPath (Join-Path $srcBin $name) -Destination $binDir -Force }

Remove-Item $zip -Force -ErrorAction SilentlyContinue
Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue

& (Join-Path $binDir 'ffmpeg.exe') -version | Select-Object -First 1
Write-Host ""
Write-Host "完成，ffmpeg 已放到 $binDir"
