# Downloads the pinned PaddleOCR models (the second OCR engine) into
# vendor/paddleocr and verifies them.
#
# Source: the rapidocr-onnxruntime 1.4.4 wheel on PyPI (Apache-2.0), which
# ships PaddleOCR's PP-OCRv4 detection and recognition models (Apache-2.0)
# converted to ONNX. PyPI files never change once published; the wheel's
# SHA-256 is pinned here and each model's SHA-256 too, and build.rs checks
# the models again before embedding them in the exe.
# Used by CI, the release workflow and local builds (build.rs runs it once
# if the models are missing).
#
# Usage:  powershell -ExecutionPolicy Bypass -File tools\fetch_ocr_models.ps1

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$Wheel = "rapidocr_onnxruntime-1.4.4-py3-none-any.whl"
$WheelSha256 = "971d7d5f223a7a808662229df1ef69893809d8457d834e6373d3854bc1782cbf"
$Url = "https://files.pythonhosted.org/packages/ba/12/1e5497183bdbe782dbb91bad1d0d2297dba4d2831b2652657f7517bfc6df/$Wheel"
$Models = @{
    "ch_PP-OCRv4_det_infer.onnx" = "d2a7720d45a54257208b1e13e36a8479894cb74155a5efe29462512d42f49da9"
    "ch_PP-OCRv4_rec_infer.onnx" = "48fc40f24f6d2a207a2b1091d3437eb3cc3eb6b676dc3ef9c37384005483683b"
}

$Root = Split-Path -Parent $PSScriptRoot
$Vendor = Join-Path $Root "vendor"
$Dest = Join-Path $Vendor "paddleocr"
$Archive = Join-Path $Vendor $Wheel
$Unpack = Join-Path $Vendor "paddleocr-wheel"

New-Item -ItemType Directory -Force $Vendor | Out-Null
foreach ($d in @($Dest, $Unpack)) {
    if (Test-Path $d) { Remove-Item -Recurse -Force $d }
    New-Item -ItemType Directory -Force $d | Out-Null
}

[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
Write-Host "Downloading $Wheel"
Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Archive

$actual = (Get-FileHash $Archive -Algorithm SHA256).Hash.ToLowerInvariant()
if ($actual -ne $WheelSha256) {
    Remove-Item -Force $Archive
    throw "SHA-256 mismatch for $Wheel`n  expected $WheelSha256`n  got      $actual"
}
Write-Host "SHA-256 OK: $actual"

# A wheel is a zip; Windows' own bsdtar reads it.
& "$env:SystemRoot\System32\tar.exe" -xf $Archive -C $Unpack
if ($LASTEXITCODE -ne 0) { throw "tar failed with exit code $LASTEXITCODE" }

foreach ($name in $Models.Keys) {
    $src = Join-Path $Unpack "rapidocr_onnxruntime\models\$name"
    if (-not (Test-Path $src)) { throw "$name missing from the wheel" }
    $hash = (Get-FileHash $src -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -ne $Models[$name]) { throw "SHA-256 mismatch for $name`n  expected $($Models[$name])`n  got      $hash" }
    Copy-Item $src (Join-Path $Dest $name)
    Write-Host "${name}: $((Get-Item $src).Length) bytes, SHA-256 OK"
}
Copy-Item (Join-Path $Unpack "rapidocr_onnxruntime-1.4.4.dist-info\LICENSE") (Join-Path $Dest "LICENSE") -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force $Unpack
Remove-Item -Force $Archive
