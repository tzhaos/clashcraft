# Stages the official Windows x64 Mihomo (Clash Meta) kernel AND offline GeoIP / GeoSite databases
# into assets/core/ so ClashCraft starts 100% offline out-of-the-box with zero network dependency.

param(
    [switch]$Force
)

$ErrorActionPreference = "Stop"
$Workspace = Resolve-Path (Join-Path $PSScriptRoot "..")
$CoreDir = Join-Path $Workspace "assets\core"
$CoreExe = Join-Path $CoreDir "mihomo.exe"

New-Item -ItemType Directory -Force -Path $CoreDir | Out-Null

$Headers = @{
    "User-Agent" = "ClashCraft-Build-Stager"
    "Accept"     = "application/vnd.github+json"
}

# 1. Stage official Mihomo kernel
$NeedCore = $Force -or (-not (Test-Path $CoreExe))
if (-not $NeedCore) {
    $verOut = & $CoreExe -v 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0 -and $verOut -match "(?i)mihomo|clash") {
        Write-Host ">>> Bundled Mihomo kernel already staged: $($verOut.Trim().Split("`n")[0])"
    } else {
        $NeedCore = $true
    }
}

if ($NeedCore) {
    Write-Host ">>> Fetching latest official MetaCubeX/mihomo release metadata..."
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
        if ($null -eq $FoundExe) { throw "Extracted archive contained no .exe" }
        $TmpDest = "$CoreExe.tmp"
        Copy-Item -Path $FoundExe.FullName -Destination $TmpDest -Force
        Move-Item -Path $TmpDest -Destination $CoreExe -Force
    } finally {
        if (Test-Path $TmpDir) { Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue }
    }
}

# 2. Stage offline GeoIP & GeoSite databases (prevents mihomo startup failure when GitHub is blocked)
$GeoMap = @(
    @{ LocalName = "geoip.metadb"; RemoteAsset = "geoip.metadb"; CdnName = "geoip.metadb" },
    @{ LocalName = "geosite.dat";  RemoteAsset = "geosite.dat";  CdnName = "geosite.dat" },
    @{ LocalName = "country.mmdb"; RemoteAsset = "country-lite.mmdb"; CdnName = "country-lite.mmdb" },
    @{ LocalName = "geoip.dat";    RemoteAsset = "geoip-lite.dat";    CdnName = "geoip-lite.dat" }
)

$MissingGeo = @()
foreach ($g in $GeoMap) {
    $dest = Join-Path $CoreDir $g.LocalName
    if ($Force -or (-not (Test-Path $dest)) -or ((Get-Item $dest).Length -lt 1024)) {
        $MissingGeo += $g
    }
}

if ($MissingGeo.Count -gt 0) {
    Write-Host ">>> Staging offline GeoIP/GeoSite databases into $CoreDir..."
    $GeoRel = $null
    try {
        $GeoRel = Invoke-RestMethod -Uri "https://api.github.com/repos/MetaCubeX/meta-rules-dat/releases/latest" -Headers $Headers
    } catch {
        Write-Host ">>> GitHub API unreachable directly; falling back to jsDelivr CDN..."
    }

    foreach ($g in $MissingGeo) {
        $dest = Join-Path $CoreDir $g.LocalName
        $tmpDest = "$dest.tmp"
        $urls = @()
        if ($null -ne $GeoRel) {
            $matched = $GeoRel.assets | Where-Object { $_.name -eq $g.RemoteAsset } | Select-Object -First 1
            if ($null -ne $matched) { $urls += $matched.browser_download_url }
        }
        $urls += "https://cdn.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/$($g.CdnName)"
        $urls += "https://fastly.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@release/$($g.CdnName)"

        $downloaded = $false
        foreach ($u in $urls) {
            try {
                Write-Host ">>> Downloading $($g.LocalName) from $u ..."
                Invoke-WebRequest -Uri $u -OutFile $tmpDest -Headers @{ "User-Agent" = "ClashCraft-Build-Stager" } -TimeoutSec 45
                if ((Test-Path $tmpDest) -and ((Get-Item $tmpDest).Length -gt 1024)) {
                    Move-Item -Path $tmpDest -Destination $dest -Force
                    $downloaded = $true
                    break
                }
            } catch {
                if (Test-Path $tmpDest) { Remove-Item -Force $tmpDest -ErrorAction SilentlyContinue }
            }
        }
        if (-not $downloaded) {
            throw "Failed to stage geodata file $($g.LocalName)"
        }
    }
} else {
    Write-Host ">>> Offline GeoIP/GeoSite databases already staged."
}
