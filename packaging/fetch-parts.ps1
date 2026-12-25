<#
.SYNOPSIS
Downloads the programs the installer bundles, laid out the way build.ps1 expects them.
.DESCRIPTION
FFmpeg: the current 8.1 "gpl-shared" build of github.com/BtbN/FFmpeg-Builds, checked against that
release's checksum list. whisper.cpp b5454 and, for x64, ggml-vulkan.dll of llama.cpp b11446 (same day,
same ggml): fixed versions with fixed checksums.
#>
param(
    [ValidateSet("x64", "arm64")] [string]$Arch = "x64",
    [string]$Out = $PSScriptRoot
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue" # the progress bar makes downloads many times slower
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

function Get-Checked($url, $file, $sha256) {
    Write-Host "Downloading $url"
    Invoke-WebRequest $url -OutFile $file -UseBasicParsing
    $got = (Get-FileHash $file -Algorithm SHA256).Hash
    if ($got -ne $sha256) { Remove-Item $file; throw "checksum of $url is $got, expected $sha256" }
}

$ggml = "https://github.com/ggml-org"
$ff = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest"
$win = if ($Arch -eq "arm64") { "winarm64" } else { "win64" }
$zip = "ffmpeg-n8.1-latest-$win-gpl-shared-8.1.zip"
$base = if ($Arch -eq "arm64") { "$Out\arm64_dl" } else { $Out }
$ffmpegDir = if ($Arch -eq "arm64") { "$base\ffmpeg" } else { "$base\ffmpeg_dl" }
$whisperDir = if ($Arch -eq "arm64") { "$base\whisper" } else { "$base\whisper_dl\bin" }
New-Item -ItemType Directory -Force $ffmpegDir, $whisperDir | Out-Null

$sums = "$ffmpegDir\checksums.sha256"
Invoke-WebRequest "$ff/checksums.sha256" -OutFile $sums -UseBasicParsing
$line = Get-Content $sums | Where-Object { $_.EndsWith($zip) } | Select-Object -First 1
if (-not $line) { throw "$zip is not in BtbN's checksum list" }
Get-Checked "$ff/$zip" "$ffmpegDir\$zip" ($line -split "\s+")[0]
Expand-Archive "$ffmpegDir\$zip" $ffmpegDir -Force

if ($Arch -eq "arm64") {
    $w = "$whisperDir\whisper.zip"
    Get-Checked "$ggml/whisper.cpp/releases/download/b5454/whisper-bin-win-opencl-adreno-arm64.zip" $w "915b48289f362c5f4cf33f3ffdd30f1f43de68f6103a3088858e346635719007"
    Expand-Archive $w $whisperDir -Force
} else {
    $w = "$whisperDir\whisper.zip"
    Get-Checked "$ggml/whisper.cpp/releases/download/b5454/whisper-bin-x64.zip" $w "6ba69e3482d7826214f90a6a9c84ca07782aec1e1d0c6a7c30c994fd5d816ccb"
    Expand-Archive $w $whisperDir -Force
    $v = "$Out\vulkan_dl"
    New-Item -ItemType Directory -Force $v | Out-Null
    Get-Checked "$ggml/llama.cpp/releases/download/b11446/llama-b11446-bin-win-vulkan-x64.zip" "$v\vulkan.zip" "a27c90495e4816380a1882eb850080d03806ceaf9e979460743411822672ff76"
    Expand-Archive "$v\vulkan.zip" "$v\b11446" -Force
    $dll = Get-ChildItem "$v\b11446" -Recurse -Filter ggml-vulkan.dll | Select-Object -First 1
    Copy-Item $dll.FullName "$whisperDir\Release"
}
Write-Host "Parts for $Arch are in $Out"
