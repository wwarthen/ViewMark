# Puts the MSVC linker, Windows SDK libraries and resource compiler on PATH/LIB/INCLUDE for
# the current PowerShell session. Only needed when cargo reports "link.exe not found" or
# "cannot open file 'ucrt.lib'", which happens when the Windows SDK's registry entry
# (Windows Kits\Installed Roots\KitsRoot10) is missing. Repairing the Windows SDK from the
# Visual Studio Installer fixes that permanently.
#
# Usage:  . .\tools\msvc-env.ps1   (note the leading dot), then cargo build --release

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { throw "Visual Studio C++ build tools were not found." }
$msvc = Get-ChildItem "$vs\VC\Tools\MSVC" | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName

$kits = "${env:ProgramFiles(x86)}\Windows Kits\10"
$sdk = Get-ChildItem "$kits\Lib" | Where-Object { Test-Path "$($_.FullName)\ucrt\x64\ucrt.lib" } |
    Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty Name
if (-not $sdk) { throw "Windows SDK libraries were not found under $kits\Lib." }

$env:PATH = "$msvc\bin\Hostx64\x64;$kits\bin\$sdk\x64;$env:PATH"
$env:LIB = "$msvc\lib\x64;$kits\Lib\$sdk\ucrt\x64;$kits\Lib\$sdk\um\x64"
$env:INCLUDE = "$msvc\include;$kits\Include\$sdk\ucrt;$kits\Include\$sdk\um;$kits\Include\$sdk\shared;$kits\Include\$sdk\winrt"
Write-Host "MSVC $(Split-Path $msvc -Leaf), Windows SDK $sdk"
