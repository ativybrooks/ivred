# Downloads the pinned PDFium build into vendor/pdfium and verifies it.
#
# Source: bblanchon/pdfium-binaries, the prebuilt PDFium that pdfium-render
# documents. The "pdfium-win-x64" build has no V8 and no XFA, so PDF
# JavaScript can never run. The version matches pdfium-render's bindings
# (feature pdfium_8125).
#
# The archive's SHA-256 is pinned here and checked before extraction; the
# DLL's SHA-256 is pinned in src/pdf.rs and checked again before every load.
# Used by CI, the release workflow and local builds.
#
# Usage:  powershell -ExecutionPolicy Bypass -File tools\fetch_pdfium.ps1

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$Version = "chromium/8125"
$Asset = "pdfium-win-x64.tgz"
$ArchiveSha256 = "9a964261760cff52570aabf038ab346d3a5034dd8b30d0d5fe8861235d356b8b"
$Url = "https://github.com/bblanchon/pdfium-binaries/releases/download/$Version/$Asset"

$Root = Split-Path -Parent $PSScriptRoot
$Vendor = Join-Path $Root "vendor"
$Dest = Join-Path $Vendor "pdfium"
$Archive = Join-Path $Vendor $Asset

New-Item -ItemType Directory -Force $Vendor | Out-Null
if (Test-Path $Dest) { Remove-Item -Recurse -Force $Dest }
New-Item -ItemType Directory -Force $Dest | Out-Null

[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
Write-Host "Downloading PDFium $Version ($Asset)"
Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Archive

$actual = (Get-FileHash $Archive -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actual -ne $ArchiveSha256) {
    Remove-Item -Force $Archive
    throw "SHA-256 mismatch for $Asset`n  expected $ArchiveSha256`n  got      $actual"
}
Write-Host "SHA-256 OK: $actual"

# Windows' own bsdtar: a GNU tar earlier on PATH (Git Bash) reads "C:\..."
# as a remote host.
& "$env:SystemRoot\System32\tar.exe" -xzf $Archive -C $Dest
if ($LASTEXITCODE -ne 0) { throw "tar failed with exit code $LASTEXITCODE" }
Remove-Item -Force $Archive

$dll = Join-Path $Dest "bin\pdfium.dll"
if (-not (Test-Path $dll)) { throw "pdfium.dll missing from the archive" }
$dllHash = (Get-FileHash $dll -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "pdfium.dll: $((Get-Item $dll).Length) bytes, SHA-256 $dllHash"
