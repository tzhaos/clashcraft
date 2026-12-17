# Builds and packages ClashCraft for Windows (with built-in Mihomo kernel bundled out-of-the-box):
#   dist/release/ClashCraft-Setup-windows-x64.exe  (Self-contained SwiftUI Direct-EXE Setup + bundled mihomo.exe)
#   dist/release/ClashCraft-windows-x64-portable.zip (clashcraft.exe + mihomo.exe + portable.txt)
#   dist/release/ClashCraft-windows-x64.msi        (Enterprise MSI with clashcraft.exe + mihomo.exe)
#   dist/release/SHA256SUMS.txt

param(
    [ValidateSet("x64", "arm64")]
    [string]$Arch = "x64",
    [string]$Version = "",
    [switch]$SkipBuild,
    [switch]$RequireMsi,
    [switch]$Checksums
)

$ErrorActionPreference = "Stop"
$Workspace = Resolve-Path (Join-Path $PSScriptRoot "..")

# Ensure built-in official Mihomo kernel & offline GeoIP/GeoSite databases are staged in assets/core/
& (Join-Path $PSScriptRoot "stage-mihomo.ps1")
$CoreDir = Join-Path $Workspace "assets\core"
$MihomoExe = Join-Path $CoreDir "mihomo.exe"
$CoreAssets = @("mihomo.exe", "geoip.metadb", "geosite.dat", "country.mmdb", "geoip.dat")
foreach ($ca in $CoreAssets) {
    $p = Join-Path $CoreDir $ca
    if (-not (Test-Path $p)) { throw "Missing bundled core asset: $p" }
}

if ([string]::IsNullOrWhiteSpace($Version)) {
    $cargoToml = Get-Content (Join-Path $Workspace "Cargo.toml") -Raw
    if ($cargoToml -match '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        throw "Could not resolve version from ClashCraft/Cargo.toml"
    }
}
$Version = $Version.TrimStart("v")
$WixArch = if ($Arch -eq "arm64") { "arm64" } else { "x64" }
$MsiVersion = ($Version -split '-')[0]

$TargetDir = if (-not [string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) {
    $env:CARGO_TARGET_DIR
} else {
    Join-Path $Workspace "target"
}
$TargetDir = [System.IO.Path]::GetFullPath($TargetDir)
$env:CARGO_TARGET_DIR = $TargetDir

if (-not $SkipBuild) {
    Write-Host ">>> Building ClashCraft + ClashCraft-Setup v$Version (Release) into $TargetDir"
    Push-Location $Workspace
    try {
        cargo build --release --bin clashcraft --bin clashcraft-setup --bin clashcraft-cli
        if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }
    } finally {
        Pop-Location
    }
}

$GuiExe = Join-Path $TargetDir "release\clashcraft.exe"
$SetupStubExe = Join-Path $TargetDir "release\clashcraft-setup.exe"
$CliExe = Join-Path $TargetDir "release\clashcraft-cli.exe"
if (-not (Test-Path $GuiExe)) { throw "Missing Release GUI binary: $GuiExe" }
if (-not (Test-Path $SetupStubExe)) { throw "Missing Release Setup stub binary: $SetupStubExe" }
if (-not (Test-Path $CliExe)) { throw "Missing Release CLI binary: $CliExe" }

# Also place mihomo.exe + geodata alongside target\release\clashcraft.exe so running from target\release works immediately
foreach ($ca in $CoreAssets) {
    Copy-Item (Join-Path $CoreDir $ca) (Join-Path $TargetDir "release\$ca") -Force
}

$DistDir = Join-Path $Workspace "dist\release"
New-Item -ItemType Directory -Force -Path $DistDir | Out-Null

# 1. Portable ZIP (clashcraft.exe + built-in mihomo.exe + offline GeoIP/GeoSite + portable.txt)
$StageDir = Join-Path $TargetDir "package-stage\ClashCraft-windows-$Arch"
if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
Copy-Item $GuiExe (Join-Path $StageDir "clashcraft.exe")
Copy-Item $CliExe (Join-Path $StageDir "clashcraft-cli.exe")
foreach ($ca in $CoreAssets) {
    Copy-Item (Join-Path $CoreDir $ca) (Join-Path $StageDir $ca)
}

$Utf8NoBom = [System.Text.UTF8Encoding]::new($false)
[System.IO.File]::WriteAllText(
    (Join-Path $StageDir "portable.txt"),
    "ClashCraft portable mode marker.`n",
    $Utf8NoBom
)

$ZipPath = Join-Path $DistDir "ClashCraft-windows-$Arch-portable.zip"
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -CompressionLevel Optimal
Write-Host ">>> Portable ZIP (with built-in Mihomo kernel): $ZipPath"

# 2. Self-Contained SwiftUI Direct-EXE Setup (embeds the complete compressed ZIP bundle into CCSETUP2 Overlay)
$SetupExePath = Join-Path $DistDir "ClashCraft-Setup-windows-$Arch.exe"
if (Test-Path $SetupExePath) { Remove-Item -Force $SetupExePath }
$packProc = Start-Process -FilePath $SetupStubExe `
    -ArgumentList @("--pack-setup", $SetupStubExe, $ZipPath, $SetupExePath) `
    -Wait -PassThru
if ($packProc.ExitCode -ne 0 -or -not (Test-Path $SetupExePath)) {
    throw "clashcraft-setup --pack-setup failed (exit code $($packProc.ExitCode))"
}
Write-Host ">>> SwiftUI Direct-EXE Setup (with built-in Mihomo kernel + offline Geodata): $SetupExePath"

# 3. Optional Enterprise Windows Installer MSI via WiX v4/v5 (bundling clashcraft.exe + mihomo.exe)
$BuiltArtifacts = @($SetupExePath, $ZipPath)
$MsiPath = Join-Path $DistDir "ClashCraft-windows-$Arch.msi"
$WixPdbPath = Join-Path $DistDir "ClashCraft-windows-$Arch.wixpdb"
if (Test-Path $MsiPath) { Remove-Item -Force $MsiPath }
if (Test-Path $WixPdbPath) { Remove-Item -Force $WixPdbPath }

$WixCmd = Get-Command wix -ErrorAction SilentlyContinue
if ($null -ne $WixCmd) {
    $AppIcon = Join-Path $Workspace "assets\app-icon\clashcraft.ico"
    $WxsPath = Join-Path $PSScriptRoot "clashcraft.wxs"
    & $WixCmd.Source build $WxsPath `
        -arch $WixArch `
        -d "ProductVersion=$MsiVersion" `
        -d "GuiExe=$GuiExe" `
        -d "CliExe=$CliExe" `
        -d "CoreDir=$CoreDir" `
        -d "AppIcon=$AppIcon" `
        -o $MsiPath
    if ($LASTEXITCODE -ne 0) { throw "wix build failed" }
    if (Test-Path $WixPdbPath) { Remove-Item -Force $WixPdbPath }
    Write-Host ">>> Enterprise Windows MSI (with built-in Mihomo kernel): $MsiPath"
    $BuiltArtifacts += $MsiPath
} elseif ($RequireMsi) {
    throw "WiX v4/v5 CLI ('wix') not found on PATH and -RequireMsi was specified."
} else {
    Write-Host ">>> Skipping optional enterprise MSI ('wix' CLI not on PATH); Direct-EXE Setup & Portable ZIP are complete."
}

if ($Checksums) {
    $sumLines = @()
    foreach ($f in $BuiltArtifacts) {
        $hash = (Get-FileHash -Path $f -Algorithm SHA256).Hash.ToLowerInvariant()
        $sumLines += "$hash  $(Split-Path -Leaf $f)"
    }
    $SumPath = Join-Path $DistDir "SHA256SUMS.txt"
    [System.IO.File]::WriteAllLines($SumPath, $sumLines, $Utf8NoBom)
    Write-Host ">>> Checksums: $SumPath"
}
