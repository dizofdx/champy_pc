param(
    [Parameter(Mandatory = $false)]
    [string]$Version = "0.1.0",
    [string]$OutDir = "dist",
    [switch]$SkipBuild,
    [switch]$SkipFetch
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# Strip optional leading 'v' (e.g. "v0.1.0" -> "0.1.0")
$CleanVersion = $Version.TrimStart('v', 'V')
if ([string]::IsNullOrWhiteSpace($CleanVersion)) {
    throw "Invalid version: '$Version'"
}

$RepoRoot = Split-Path -Parent $PSScriptRoot
$ResolvedOut = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $RepoRoot $OutDir }
$SetupStage = Join-Path $ResolvedOut "setup-stage"
$PortableStage = Join-Path $ResolvedOut "portable-stage"
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)

New-Item -ItemType Directory -Force -Path $ResolvedOut | Out-Null
if (Test-Path $SetupStage) { Remove-Item -Recurse -Force $SetupStage }
if (Test-Path $PortableStage) { Remove-Item -Recurse -Force $PortableStage }
New-Item -ItemType Directory -Force -Path $SetupStage | Out-Null
New-Item -ItemType Directory -Force -Path $PortableStage | Out-Null

# 1. Build release workspace
if (-not $SkipBuild) {
    Write-Host "[1/4] Building release workspace..." -ForegroundColor Cyan
    Push-Location $RepoRoot
    try {
        cargo build --release --workspace
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release --workspace failed ($LASTEXITCODE)"
        }
    } finally {
        Pop-Location
    }
}

# 2. Fetch / verify Xray-core & Wintun runtime assets into Setup stage
Write-Host "[2/4] Preparing runtime assets & licenses..." -ForegroundColor Cyan
if ($SkipFetch) {
    $runtimeSrc = Join-Path $RepoRoot "runtime"
    if (-not (Test-Path (Join-Path $runtimeSrc "asset-hashes.json"))) {
        throw "SkipFetch set, but $runtimeSrc\asset-hashes.json not found."
    }
    foreach ($f in @("xray.exe", "wintun.dll", "geoip.dat", "geosite.dat", "asset-hashes.json")) {
        $p = Join-Path $runtimeSrc $f
        if (Test-Path $p) {
            Copy-Item -Force $p (Join-Path $SetupStage $f)
        }
    }
    $licSrc = Join-Path $runtimeSrc "licenses"
    if (Test-Path $licSrc) {
        Copy-Item -Recurse -Force $licSrc (Join-Path $SetupStage "licenses")
    }
} else {
    & (Join-Path $PSScriptRoot "fetch-assets.ps1") -OutDir $SetupStage
}

# Copy compiled binaries and top-level license docs
foreach ($bin in @("champy.exe", "champy-service.exe")) {
    $binPath = Join-Path $RepoRoot "target\release\$bin"
    if (-not (Test-Path $binPath)) {
        throw "Missing compiled binary: $binPath"
    }
    Copy-Item -Force $binPath (Join-Path $SetupStage $bin)
}
Copy-Item -Force (Join-Path $RepoRoot "LICENSE") (Join-Path $SetupStage "LICENSE")
Copy-Item -Force (Join-Path $RepoRoot "THIRD_PARTY_LICENSES.md") (Join-Path $SetupStage "THIRD_PARTY_LICENSES.md")

# Validate asset-hashes.json is valid UTF-8 without BOM
$manifestBytes = [System.IO.File]::ReadAllBytes((Join-Path $SetupStage "asset-hashes.json"))
if ($manifestBytes.Length -ge 3 -and $manifestBytes[0] -eq 0xEF -and $manifestBytes[1] -eq 0xBB -and $manifestBytes[2] -eq 0xBF) {
    throw "asset-hashes.json unexpectedly has a UTF-8 BOM!"
}

# 3. Build portable ZIP (includes empty `portable` marker so user data stays in .\data)
Write-Host "[3/4] Packaging portable ZIP..." -ForegroundColor Cyan
Copy-Item -Recurse -Force (Join-Path $SetupStage "*") $PortableStage
[System.IO.File]::WriteAllText((Join-Path $PortableStage "portable"), "portable mode marker`n", $Utf8NoBom)

$PortableZip = Join-Path $ResolvedOut "champy_pc-$CleanVersion-windows-x64-portable.zip"
if (Test-Path $PortableZip) { Remove-Item -Force $PortableZip }
Compress-Archive -Path (Join-Path $PortableStage "*") -DestinationPath $PortableZip -CompressionLevel Optimal -Force
Write-Host "[OK] Created $PortableZip" -ForegroundColor Green

# 4. Build Inno Setup installer if ISCC is available
$iscc = $null
$cmdIscc = Get-Command iscc -ErrorAction SilentlyContinue
if ($cmdIscc) {
    $iscc = $cmdIscc.Source
} else {
    foreach ($candidate in @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles}\Inno Setup 6\ISCC.exe"
    )) {
        if (Test-Path $candidate) {
            $iscc = $candidate
            break
        }
    }
}

$SetupExe = Join-Path $ResolvedOut "champy_pc-$CleanVersion-windows-x64-setup.exe"
if ($iscc) {
    Write-Host "[4/4] Building Inno Setup installer via $iscc..." -ForegroundColor Cyan
    $issPath = Join-Path $RepoRoot "installer\champy_pc.iss"
    & $iscc "/DAppVersion=$CleanVersion" "/DStageDir=$SetupStage" "/DOutputDir=$ResolvedOut" $issPath
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC failed with exit code $LASTEXITCODE"
    }
    if (-not (Test-Path $SetupExe)) {
        throw "Expected installer not found at $SetupExe"
    }
    Write-Host "[OK] Created $SetupExe" -ForegroundColor Green
} else {
    Write-Warning "[4/4] Inno Setup (ISCC.exe) not found; skipping setup.exe build. Portable ZIP is ready."
}

# Generate SHA256SUMS.txt for all final release archives/installers
$artifacts = @($PortableZip)
if (Test-Path $SetupExe) {
    $artifacts += $SetupExe
}
$lines = foreach ($art in $artifacts) {
    $hash = (Get-FileHash -Path $art -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $(Split-Path -Leaf $art)"
}
$sumsPath = Join-Path $ResolvedOut "SHA256SUMS.txt"
[System.IO.File]::WriteAllText($sumsPath, (($lines -join "`n") + "`n"), $Utf8NoBom)
Write-Host "[OK] Generated $sumsPath" -ForegroundColor Green
Write-Host ($lines -join "`n")
