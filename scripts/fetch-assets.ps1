param(
    [Parameter(Mandatory = $false)]
    [string]$OutDir = "runtime",
    [switch]$SkipIfValid
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# Pinned official releases & SHA-256 digests (verified 2026-12-28)
$XrayVersion = "v26.12.22"
$XrayUrl = "https://github.com/XTLS/Xray-core/releases/download/$XrayVersion/Xray-windows-64.zip"
$XraySha256 = "911102b2e68f91e38c44a54081657c25c586a1f4119a809b68e24c2e382a369d"

$WintunVersion = "0.14.1"
$WintunUrl = "https://www.wintun.net/builds/wintun-$WintunVersion.zip"
$WintunSha256 = "07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$ResolvedOut = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $RepoRoot $OutDir }
$LicensesOut = Join-Path $ResolvedOut "licenses"
$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("champy-assets-" + [Guid]::NewGuid().ToString("N"))

function Get-Sha256Hex([string]$Path) {
    return (Get-FileHash -Path $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Assert-Sha256([string]$Path, [string]$Expected, [string]$Label) {
    $actual = Get-Sha256Hex $Path
    if ($actual -ne $Expected.ToLowerInvariant()) {
        throw "SHA-256 mismatch for $Label!`n  Expected: $Expected`n  Actual:   $actual"
    }
    Write-Host "[OK] $Label SHA-256 verified: $actual" -ForegroundColor Green
}

if ($SkipIfValid -and (Test-Path (Join-Path $ResolvedOut "asset-hashes.json"))) {
    $manifest = Get-Content (Join-Path $ResolvedOut "asset-hashes.json") -Raw | ConvertFrom-Json
    $xrayBin = Join-Path $ResolvedOut "xray.exe"
    $wintunBin = Join-Path $ResolvedOut "wintun.dll"
    if ((Test-Path $xrayBin) -and (Test-Path $wintunBin)) {
        if ((Get-Sha256Hex $xrayBin) -eq $manifest.xray_exe_sha256 -and
            (Get-Sha256Hex $wintunBin) -eq $manifest.wintun_dll_sha256) {
            Write-Host "[OK] Existing runtime assets match asset-hashes.json; skipping download." -ForegroundColor Green
            exit 0
        }
    }
}

New-Item -ItemType Directory -Force -Path $ResolvedOut | Out-Null
New-Item -ItemType Directory -Force -Path $LicensesOut | Out-Null
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

try {
    $xrayZip = Join-Path $TempDir "Xray-windows-64.zip"
    $xrayExtract = Join-Path $TempDir "xray"
    Write-Host "Downloading Xray-core $XrayVersion..."
    Invoke-WebRequest -Uri $XrayUrl -OutFile $xrayZip -UseBasicParsing
    Assert-Sha256 -Path $xrayZip -Expected $XraySha256 -Label "Xray-windows-64.zip"
    Expand-Archive -Path $xrayZip -DestinationPath $xrayExtract -Force

    $wintunZip = Join-Path $TempDir "wintun-$WintunVersion.zip"
    $wintunExtract = Join-Path $TempDir "wintun"
    Write-Host "Downloading Wintun $WintunVersion..."
    Invoke-WebRequest -Uri $WintunUrl -OutFile $wintunZip -UseBasicParsing
    Assert-Sha256 -Path $wintunZip -Expected $WintunSha256 -Label "wintun-$WintunVersion.zip"
    Expand-Archive -Path $wintunZip -DestinationPath $wintunExtract -Force

    # Verify official wintun.dll (amd64) against bundled copy if present in Xray archive
    $officialWintunDll = Join-Path $wintunExtract "wintun\bin\amd64\wintun.dll"
    if (-not (Test-Path $officialWintunDll)) {
        throw "Official amd64 wintun.dll not found at $officialWintunDll"
    }
    $officialWintunHash = Get-Sha256Hex $officialWintunDll

    $xrayBundledWintun = Join-Path $xrayExtract "wintun.dll"
    if (Test-Path $xrayBundledWintun) {
        $bundledHash = Get-Sha256Hex $xrayBundledWintun
        if ($bundledHash -ne $officialWintunHash) {
            Write-Warning "Xray bundled wintun.dll ($bundledHash) differs from official wintun $WintunVersion ($officialWintunHash); using official signed wintun.dll."
        } else {
            Write-Host "[OK] Bundled wintun.dll matches official wintun $WintunVersion" -ForegroundColor Green
        }
    }

    Copy-Item (Join-Path $xrayExtract "xray.exe") (Join-Path $ResolvedOut "xray.exe") -Force
    Copy-Item $officialWintunDll (Join-Path $ResolvedOut "wintun.dll") -Force

    foreach ($geo in @("geoip.dat", "geosite.dat")) {
        $src = Join-Path $xrayExtract $geo
        if (Test-Path $src) {
            Copy-Item $src (Join-Path $ResolvedOut $geo) -Force
        }
    }

    # Copy license files
    foreach ($xrayLic in @("LICENSE", "README.md")) {
        $src = Join-Path $xrayExtract $xrayLic
        if (Test-Path $src) {
            Copy-Item $src (Join-Path $LicensesOut "Xray-core_$xrayLic") -Force
        }
    }
    Get-ChildItem -Path $wintunExtract -Recurse -File -Filter "*LICENSE*" | ForEach-Object {
        Copy-Item $_.FullName (Join-Path $LicensesOut "Wintun_$($_.Name)") -Force
    }
    $localChampLic = Join-Path $RepoRoot "licenses\CHAMPY_MIT.txt"
    if (Test-Path $localChampLic) {
        Copy-Item $localChampLic (Join-Path $LicensesOut "CHAMPY_MIT.txt") -Force
    }
    $ownLic = Join-Path $RepoRoot "LICENSE"
    if (Test-Path $ownLic) {
        Copy-Item $ownLic (Join-Path $LicensesOut "CHAMPY_PC_MIT.txt") -Force
    }
    $thirdPartyMd = Join-Path $RepoRoot "THIRD_PARTY_LICENSES.md"
    if (Test-Path $thirdPartyMd) {
        Copy-Item $thirdPartyMd (Join-Path $LicensesOut "THIRD_PARTY_LICENSES.md") -Force
    }
    foreach ($fontLic in @("GoogleSans-OFL.txt", "Lora-OFL.txt")) {
        $src = Join-Path $RepoRoot "crates\champy-app\assets\fonts\$fontLic"
        if (Test-Path $src) {
            Copy-Item $src (Join-Path $LicensesOut $fontLic) -Force
        }
    }

    $manifest = [ordered]@{
        xray_version     = $XrayVersion
        xray_zip_sha256  = $XraySha256
        xray_exe_sha256  = Get-Sha256Hex (Join-Path $ResolvedOut "xray.exe")
        wintun_version   = $WintunVersion
        wintun_zip_sha256 = $WintunSha256
        wintun_dll_sha256 = $officialWintunHash
        geoip_sha256     = if (Test-Path (Join-Path $ResolvedOut "geoip.dat")) { Get-Sha256Hex (Join-Path $ResolvedOut "geoip.dat") } else { "" }
        geosite_sha256   = if (Test-Path (Join-Path $ResolvedOut "geosite.dat")) { Get-Sha256Hex (Join-Path $ResolvedOut "geosite.dat") } else { "" }
    }
    $manifestPath = Join-Path $ResolvedOut "asset-hashes.json"
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json -Depth 4), $utf8NoBom)

    Write-Host "[OK] Runtime assets prepared in $ResolvedOut" -ForegroundColor Green
    Write-Host ($manifest | ConvertTo-Json -Depth 4)
} finally {
    if (Test-Path $TempDir) {
        Remove-Item -Path $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
