<#
.SYNOPSIS
Writes THIRD-PARTY.md: the bundled programs and the Rust crates that are built into q-edit.exe.
.PARAMETER Texts
Instead, writes the crates' own licence and notice files into this file (the installer ships it).
.PARAMETER Check
Instead, fails when THIRD-PARTY.md is out of date.
#>
param([string]$Texts, [switch]$Check)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot

# the crates q-edit.exe is linked from: what it depends on for Windows, without build and test tools
$crates = @{}
foreach ($target in "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc") {
    $meta = cargo metadata --format-version 1 --locked --filter-platform $target --manifest-path "$root\Cargo.toml" | ConvertFrom-Json
    if ($LASTEXITCODE) { throw "cargo metadata failed" }
    $packages = @{}; foreach ($p in $meta.packages) { $packages[$p.id] = $p }
    $nodes = @{}; foreach ($n in $meta.resolve.nodes) { $nodes[$n.id] = $n }
    $todo = New-Object System.Collections.Stack
    $todo.Push(($meta.packages | Where-Object name -eq "q-edit").id)
    $seen = @{}
    while ($todo.Count) {
        $id = $todo.Pop()
        if ($seen[$id]) { continue }
        $seen[$id] = $true
        $p = $packages[$id]
        if ($p.source) { $crates["$($p.name) $($p.version)"] = $p }
        foreach ($d in $nodes[$id].deps) {
            if ($d.dep_kinds | Where-Object { -not $_.kind }) { $todo.Push($d.pkg) }
        }
    }
}
$names = [string[]]$crates.Keys
[Array]::Sort($names, [StringComparer]::Ordinal)
$utf8 = New-Object System.Text.UTF8Encoding $false

if ($Texts) {
    $by = [ordered]@{}
    $none = @()
    foreach ($name in $names) {
        $dir = Split-Path $crates[$name].manifest_path
        $files = @(Get-ChildItem $dir -File | Where-Object Name -match "^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)" | Sort-Object Name)
        if (-not $files) { $none += "$name ($($crates[$name].license))" }
        foreach ($f in $files) {
            $text = [IO.File]::ReadAllText($f.FullName).Replace("`r`n", "`n").Trim()
            if (-not $by.Contains($text)) { $by[$text] = New-Object System.Collections.ArrayList }
            [void]$by[$text].Add($name)
        }
    }
    $line = "=" * 100
    $out = "Licences of the Rust crates built into q-edit`n"
    foreach ($text in $by.Keys) { $out += "`n$line`nFor: $(($by[$text] | Select-Object -Unique) -join ', ')`n$line`n$text`n" }
    if ($none) { $out += "`n$line`nWithout a licence file of their own (licence as their manifest names it):`n$($none -join "`n")`n" }
    [IO.File]::WriteAllText($Texts, $out, $utf8)
    return
}

$md = @"
# Third-party software in q-edit

This file is written by ``tools/third_party.ps1``; run it after changing dependencies.

## Programs and files that come with q-edit

| What | Licence | Source |
|---|---|---|
| FFmpeg 8.1 (ffmpeg, ffprobe and their libraries), run as separate programs | GPL 3.0 or later | [FFmpeg](https://ffmpeg.org/download.html), built by [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) (build scripts and library sources) |
| whisper.cpp b5454 (speech recognition) | MIT | [ggml-org/whisper.cpp](https://github.com/ggml-org/whisper.cpp) |
| ggml-vulkan.dll from llama.cpp b11446 (x64 only) | MIT | [ggml-org/llama.cpp](https://github.com/ggml-org/llama.cpp) |
| Microsoft Visual C++ runtime DLLs next to whisper.cpp | Microsoft redistributable | [Visual C++](https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files) |
| libomp140.aarch64.dll (ARM64 only) | Apache 2.0 with LLVM exception | [LLVM](https://llvm.org) |
| Montserrat SemiBold (caption font) | SIL Open Font Licence 1.1 | [JulietaUla/Montserrat](https://github.com/JulietaUla/Montserrat) |

The speech models are not part of q-edit: they are downloaded from
[ggerganov/whisper.cpp on Hugging Face](https://huggingface.co/ggerganov/whisper.cpp) (MIT) when captions are first used.

## Rust crates

The licence texts are installed with q-edit in ``licenses\Rust-crates.txt``.

| Crate | Version | Licence |
|---|---|---|

"@
foreach ($name in $names) {
    $p = $crates[$name]
    $licence = if ($p.license) { $p.license.Replace("/", " OR ") } else { "see the crate's licence file" }
    $md += "| [$($p.name)](https://crates.io/crates/$($p.name)) | $($p.version) | $licence |`n"
}
$md = $md.Replace("`r`n", "`n")
$file = "$root\THIRD-PARTY.md"
if ($Check) {
    if (-not (Test-Path $file) -or [IO.File]::ReadAllText($file).Replace("`r`n", "`n") -ne $md) {
        Write-Host "THIRD-PARTY.md is out of date: run tools\third_party.ps1"
        exit 1
    }
    return
}
[IO.File]::WriteAllText($file, $md, $utf8)
Write-Host "THIRD-PARTY.md: $($names.Count) crates"
