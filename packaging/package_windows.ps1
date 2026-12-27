# Skrip packaging rilis Windows x64 untuk MPlay (Plan 20+).
# Secara default tidak membundel model Whisper (*.bin) atau sidecar besar kecuali `-IncludeSidecars`.
param(
    [string]$Version = "1.2.0",
    [switch]$IncludeSidecars,
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$Root = Resolve-Path (Join-Path $PSScriptRoot "..")
$StageRoot = Join-Path $Root "dist\win64\MPlay-v$Version"
$ZipOut = Join-Path $Root "dist\win64\MPlay-v$Version-win64-portable.zip"

Push-Location $Root
try {
    if (-not $SkipBuild) {
        Write-Host "[1/4] Membangun binary --release..."
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "cargo build --release gagal ($LASTEXITCODE)" }
    }

    $ExePath = Join-Path $Root "target\release\media_player.exe"
    if (-not (Test-Path $ExePath)) {
        throw "Binary rilis tidak ditemukan: $ExePath"
    }

    Write-Host "[2/4] Menyiapkan direktori staging di $StageRoot..."
    if (Test-Path $StageRoot) { Remove-Item $StageRoot -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $StageRoot | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $StageRoot "licenses") | Out-Null

    Copy-Item $ExePath (Join-Path $StageRoot "media_player.exe") -Force
    if (Test-Path (Join-Path $Root "ui\assets\mplay.ico")) {
        Copy-Item (Join-Path $Root "ui\assets\mplay.ico") (Join-Path $StageRoot "mplay.ico") -Force
    }
    foreach ($f in @("mplay.svg", "LICENSE", "THIRD_PARTY_LICENSES.md", "README.md", "CHANGELOG.md")) {
        $src = Join-Path $Root $f
        if (Test-Path $src) { Copy-Item $src (Join-Path $StageRoot $f) -Force }
    }
    $extSrc = Join-Path $Root "extensions\mplay-chrome-extension"
    if (Test-Path $extSrc) {
        Copy-Item $extSrc (Join-Path $StageRoot "chrome-extension") -Recurse -Force
    }
    Copy-Item (Join-Path $Root "ui\assets\fonts\OFL-IBMPlexSans.txt") (Join-Path $StageRoot "licenses\OFL-IBMPlexSans.txt") -Force
    Copy-Item (Join-Path $Root "ui\assets\fonts\OFL-IBMPlexMono.txt") (Join-Path $StageRoot "licenses\OFL-IBMPlexMono.txt") -Force

    if ($IncludeSidecars) {
        Write-Host "[2b] Menyertakan runtime sidecar (tanpa model Whisper *.bin)..."
        $VendorDst = Join-Path $StageRoot "vendor"
        New-Item -ItemType Directory -Force -Path (Join-Path $VendorDst "mpv") | Out-Null
        New-Item -ItemType Directory -Force -Path (Join-Path $VendorDst "ffmpeg") | Out-Null
        New-Item -ItemType Directory -Force -Path (Join-Path $VendorDst "whisper\Release") | Out-Null

        if (Test-Path "vendor\mpv\libmpv-2.dll") { Copy-Item "vendor\mpv\libmpv-2.dll" (Join-Path $VendorDst "mpv\") -Force }
        foreach ($ff in @("ffmpeg.exe", "ffprobe.exe")) {
            if (Test-Path "vendor\ffmpeg\$ff") { Copy-Item "vendor\ffmpeg\$ff" (Join-Path $VendorDst "ffmpeg\") -Force }
        }
        $whisperSrc = Join-Path $Root "vendor\whisper\Release"
        if (Test-Path $whisperSrc) {
            Get-ChildItem $whisperSrc -Include "whisper-cli.exe","whisper-server.exe","*.dll" -Recurse | ForEach-Object {
                Copy-Item $_.FullName (Join-Path $VendorDst "whisper\Release\") -Force
            }
        }
    }

    Write-Host "[3/4] Membuat arsip portabel $ZipOut..."
    if (Test-Path $ZipOut) { Remove-Item $ZipOut -Force }
    Compress-Archive -Path "$StageRoot\*" -DestinationPath $ZipOut -CompressionLevel Optimal

    Write-Host "[4/4] Memeriksa kompiler installer Inno Setup (ISCC.exe)..."
    $iscc = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
    foreach ($candidate in @(
        "${env:LOCALAPPDATA}\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles}\Inno Setup 6\ISCC.exe"
    )) {
        if (-not $iscc -and (Test-Path $candidate)) { $iscc = $candidate }
    }
    if ($iscc) {
        & $iscc "/DMyAppVersion=$Version" (Join-Path $PSScriptRoot "mplay_setup.iss")
        if ($LASTEXITCODE -ne 0) { throw "ISCC.exe gagal ($LASTEXITCODE)" }
    } else {
        Write-Host "Catatan: ISCC.exe (Inno Setup 6) tidak terpasang; paket portabel ZIP + skrip .iss siap."
    }

    Write-Host "Selesai! Ukuran EXE: $((Get-Item (Join-Path $StageRoot 'media_player.exe')).Length) byte | ZIP: $((Get-Item $ZipOut).Length) byte"
} finally {
    Pop-Location
}
