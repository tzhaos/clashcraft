# Stages the official Windows x64 Mihomo (Clash Meta) kernel into assets/core/mihomo.exe
# so ClashCraft ships 100% self-contained out-of-the-box with zero runtime kernel download.

param(
    [switch]$Force
)

$ErrorActionPreference = "Stop"
$Workspace = Resolve-Path (Join-Path $PSScriptRoot "..")
$CoreDir = Join-Path $Workspace "assets\core"
$CoreExe = Join-Path $CoreDir "mihomo.exe"

if ((-not $Force) -and (Test-Path $CoreExe)) {
    $verOut = & $CoreExe -v 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0 -and $verOut -match "(?i)mihomo|clash") {
        Write-Host ">>> Bundled Mihomo kernel already staged: $($verOut.Trim().Split("`n")[0])"
        exit 0
    }
}

New-Item -ItemType Directory -Force -Path $CoreDir | Out-Null

Write-Host ">>> Fetching latest official MetaCubeX/mihomo release metadata..."
$Headers = @{
    "User-Agent" = "ClashCraft-Build-Stager"
    "Accept"     = "application/vnd.github+json"
}
$Release = Invoke-RestMethod -Uri "https://api.github.com/repos/MetaCubeX/mihomo/releases/latest" -Headers $Headers

$Asset = $Release.assets | Where-Object {
    $_.name -match "^mihomo-windows-amd64-compatible-v.*\.zip$" -and $_.name -notmatch "go120|go122|alpha"
} | Select-Object -First 1

if ($null -eq $Asset) {
    $Asset = $Release.assets | Where-Object {
        $_.name -match "^mihomo-windows-amd64-v[0-9].*\.zip$" -and $_.name -notmatch "go120|go122|alpha"
    } | Select-Object -First 1
}
if ($null -eq $Asset) {
    throw "Could not find Windows amd64 ZIP asset in MetaCubeX/mihomo release $($Release.tag_name)"
}

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) "clashcraft-mihomo-stage-$PID"
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null
try {
    $ZipFile = Join-Path $TmpDir $Asset.name
    Write-Host ">>> Downloading $($Asset.name) ($($Release.tag_name))..."
    Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $ZipFile -Headers @{ "User-Agent" = "ClashCraft-Build-Stager" }

    $ExtractDir = Join-Path $TmpDir "extracted"
    Expand-Archive -Path $ZipFile -DestinationPath $ExtractDir -Force
    $FoundExe = Get-ChildItem -Path $ExtractDir -Recurse -Filter "*.exe" | Select-Object -First 1
    if ($null -eq $FoundExe) {
        throw "Extracted archive $($Asset.name) contained no .exe"
    }

    $TmpDest = "$CoreExe.tmp"
    Copy-Item -Path $FoundExe.FullName -Destination $TmpDest -Force
    Move-Item -Path $TmpDest -Destination $CoreExe -Force

    $VerCheck = & $CoreExe -v 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0 -or $VerCheck -notmatch "(?i)mihomo|clash") {
        throw "Mihomo verification (-v) failed: $VerCheck"
    }
    $Hash = (Get-FileHash -Path $CoreExe -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-Host ">>> Staged verified Mihomo kernel: $($VerCheck.Trim().Split("`n")[0])"
    Write-Host ">>> Path: $CoreExe ($((Get-Item $CoreExe).Length) bytes, sha256=$Hash)"
} finally {
    if (Test-Path $TmpDir) { Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue }
}
