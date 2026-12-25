<#
.SYNOPSIS
Builds packaging\Output\q-edit-Setup-<version>[-arm64].exe.
.DESCRIPTION
cargo build --release, then q-edit.exe, FFmpeg, whisper.cpp, the Visual C++ DLLs whisper needs and the
licences are put together in packaging\stage\<arch> and packed with Inno Setup 6. See docs\BUILDING.md.
.PARAMETER Parts
Folder with the downloaded programs (ffmpeg_dl, whisper_dl, arm64_dl). Get them with fetch-parts.ps1.
Only read, never written.
.PARAMETER Test
Makes an installer for trying out: another AppId, no shortcuts, no file type.
#>
param(
    [ValidateSet("x64", "arm64")] [string]$Arch = "x64",
    [string]$Parts = $PSScriptRoot,
    [switch]$Test
)
# not "Stop": cargo writes its progress to stderr, which Windows PowerShell would treat as an error
$ErrorActionPreference = "Continue"
$here = $PSScriptRoot
$root = Split-Path $here

function Stop-Build($message) { Write-Host "error: $message" -ForegroundColor Red; exit 1 }
function Copy-Into($from, $to) {
    New-Item -ItemType Directory -Force $to | Out-Null
    Copy-Item $from $to -ErrorAction Stop
}

$target = @{ x64 = "x86_64-pc-windows-msvc"; arm64 = "aarch64-pc-windows-msvc" }[$Arch]
if ($Arch -eq "x64") {
    $ffmpegIn = "$Parts\ffmpeg_dl"
    $whisper = "$Parts\whisper_dl\bin\Release"
} else {
    $ffmpegIn = "$Parts\arm64_dl\ffmpeg"
    $whisper = "$Parts\arm64_dl\whisper\Release"
}
$ffmpeg = Get-ChildItem $ffmpegIn -Directory -ErrorAction SilentlyContinue |
    Where-Object { Test-Path "$($_.FullName)\bin\ffmpeg.exe" } | Select-Object -First 1
if (-not $ffmpeg) { Stop-Build "no FFmpeg build in $ffmpegIn (run packaging\fetch-parts.ps1)" }
if (-not (Test-Path "$whisper\whisper-cli.exe")) { Stop-Build "no whisper-cli.exe in $whisper (run packaging\fetch-parts.ps1)" }
if ($Arch -eq "x64" -and -not (Test-Path "$whisper\ggml-vulkan.dll")) { Stop-Build "no ggml-vulkan.dll in $whisper (captions would not use the graphics card)" }
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { Stop-Build "Inno Setup 6 not found" }
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path $vswhere)) { Stop-Build "Visual Studio or its Build Tools not found" }

$tools = @{ x64 = "Microsoft.VisualStudio.Component.VC.Tools.x86.x64"; arm64 = "Microsoft.VisualStudio.Component.VC.Tools.ARM64" }[$Arch]
if (-not (& $vswhere -latest -products * -requires $tools -property installationPath)) {
    Stop-Build "the MSVC build tools for $Arch are not installed (Visual Studio Installer, component $tools); the CI workflow builds it too"
}

$meta = cargo metadata --format-version 1 --no-deps --manifest-path "$root\Cargo.toml" | ConvertFrom-Json
if ($LASTEXITCODE) { Stop-Build "cargo metadata failed" }
$version = ($meta.packages | Where-Object name -eq "q-edit").version
Write-Host "Building q-edit $version for $Arch with $($ffmpeg.Name)"
# Rust writes the folders of the source files into the program, for its error messages. Those of this PC, with the
# name of its user, are nobody's business. This replaces the flags of .cargo\config.toml, so they are repeated.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$flags = "-C", "target-feature=+crt-static", "--remap-path-prefix=$cargoHome=cargo",
    "--remap-path-prefix=$root=q-edit", "--remap-path-prefix=$($meta.target_directory)=target"
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
cargo build --release --locked -p q-edit --target $target --manifest-path "$root\Cargo.toml"
$built = $LASTEXITCODE
Remove-Item Env:CARGO_ENCODED_RUSTFLAGS
if ($built) { Stop-Build "cargo build failed" }
$exe = "$($meta.target_directory)\$target\release\q-edit.exe"

$stage = "$here\stage\$Arch"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage -ErrorAction Stop }
Copy-Into $exe $stage
# ffplay is not used: q-edit plays through its own sound output
Copy-Into "$($ffmpeg.FullName)\bin\ffmpeg.exe", "$($ffmpeg.FullName)\bin\ffprobe.exe", "$($ffmpeg.FullName)\bin\*.dll" "$stage\ffmpeg"
Copy-Item "$($ffmpeg.FullName)\LICENSE.txt" "$stage\ffmpeg\FFmpeg-LICENSE.txt" -ErrorAction Stop
Copy-Into "$whisper\whisper-cli.exe", "$whisper\whisper.dll", "$whisper\ggml*.dll", "$here\whisper-LICENSE.txt" "$stage\whisper"
if ($Arch -eq "arm64") { Copy-Into "$whisper\libomp*.dll" "$stage\whisper" }

# whisper.cpp needs the Visual C++ DLLs; next to it they work on a PC that has none installed
$names = "msvcp140.dll", "vcruntime140.dll"
if ($Arch -eq "x64") { $names += "vcruntime140_1.dll", "vcomp140.dll" }
$redist = @(& $vswhere -latest -products * -find "VC\Redist\MSVC\*\$Arch\Microsoft.VC*\*.dll" |
    Where-Object { $_ -notmatch "debug_nonredist|onecore" } | Sort-Object -Descending)
foreach ($name in $names) {
    $dll = $redist | Where-Object { (Split-Path $_ -Leaf) -eq $name } | Select-Object -First 1
    if (-not $dll) { Stop-Build "$name for $Arch not found in Visual Studio's redistributable folder" }
    Copy-Into $dll "$stage\whisper"
}

Copy-Into "$root\assets\fonts\Montserrat-OFL.txt", "$root\THIRD-PARTY.md" "$stage\licenses"
& "$root\tools\third_party.ps1" -Texts "$stage\licenses\Rust-crates.txt"
if (-not $?) { Stop-Build "collecting the crates' licences failed" }

# every program file must be made for the right processor
$machine = @{ x64 = 0x8664; arm64 = 0xAA64 }[$Arch]
$wrong = Get-ChildItem $stage -Recurse -Include *.exe, *.dll | Where-Object {
    $bytes = [IO.File]::ReadAllBytes($_.FullName)
    $header = [BitConverter]::ToInt32($bytes, 0x3C)
    [BitConverter]::ToUInt16($bytes, $header + 4) -ne $machine
}
if ($wrong) { Stop-Build "not ${Arch}: $($wrong.Name -join ', ')" }

$defines = "/DAppVersion=$version", "/DArch=$Arch", "/DStage=$stage"
if ($Test) { $defines += "/DTest" }
& $iscc /Qp @defines "$here\installer.iss"
if ($LASTEXITCODE) { Stop-Build "Inno Setup failed" }

$name = "q-edit-Setup-$version" + $(if ($Arch -eq "arm64") { "-arm64" }) + $(if ($Test) { "-test" }) + ".exe"
$size = { param($path) "{0:N1} MB" -f ((Get-ChildItem $path -Recurse -File | Measure-Object Length -Sum).Sum / 1MB) }
Write-Host "q-edit.exe      $(& $size "$stage\q-edit.exe")"
Write-Host "ffmpeg          $(& $size "$stage\ffmpeg")"
Write-Host "whisper         $(& $size "$stage\whisper")"
Write-Host "installed       $(& $size $stage)"
Write-Host "installer       $(& $size "$here\Output\$name")  $here\Output\$name"
