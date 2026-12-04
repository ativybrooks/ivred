# Packages a release build into dist/ivred-<tag>-windows-x64.zip and writes
# its SHA-256 next to it (<zip>.sha256, "hash  name" like sha256sum).
#
# The zip holds one folder:
#   ivred.exe                  the app (cargo build --release, no harness)
#   pdfium.dll                 the pinned PDFium; ivred loads it only from
#                              its own folder and only if its SHA-256 matches
#   LICENSE.txt                ivred's licence (MIT)
#   THIRD_PARTY_NOTICES.txt    licences of every crate compiled into the exe and the icon font
#   licenses/pdfium/           PDFium's licence and those of its libraries
#   licenses/pdfium-binaries.txt
#
# Used by .github/workflows/release.yml; run it locally after
# `cargo build --locked --release` to check the zip:
#   powershell -File tools/package_release.ps1 -Tag v2.0.0
param([Parameter(Mandatory = $true)][string]$Tag)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$name = "ivred-$Tag-windows-x64"
$stage = "dist/$name"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
if (Test-Path "dist/$name.zip") { Remove-Item -Force "dist/$name.zip", "dist/$name.zip.sha256" -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force "$stage/licenses/pdfium" | Out-Null

Copy-Item target/release/ivred.exe, vendor/pdfium/bin/pdfium.dll $stage
Copy-Item LICENSE "$stage/LICENSE.txt"
Copy-Item THIRD_PARTY_NOTICES.txt $stage
Copy-Item vendor/pdfium/licenses/* "$stage/licenses/pdfium/"
Copy-Item vendor/pdfium/LICENSE "$stage/licenses/pdfium-binaries.txt"

Compress-Archive -Path $stage -DestinationPath "dist/$name.zip"
$hash = (Get-FileHash "dist/$name.zip" -Algorithm SHA256).Hash.ToLower()
"$hash  $name.zip" | Out-File -Encoding ascii -NoNewline "dist/$name.zip.sha256"
Get-Content "dist/$name.zip.sha256"
