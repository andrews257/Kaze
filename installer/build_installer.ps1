$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$manifest = Get-Content (Join-Path $root "Cargo.toml") -Raw
$versionMatch = [regex]::Match($manifest, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) {
    throw "Could not read the package version from Cargo.toml."
}
$appVersion = $versionMatch.Groups[1].Value
$tagsAtHead = @(git -C $root tag --points-at HEAD)
$matchingTags = @($tagsAtHead | Where-Object { ($_ -replace '^v', '') -eq $appVersion })
if ($matchingTags.Count -gt 1) {
    throw "More than one Git tag matches Cargo.toml version '$appVersion'."
}
if ($matchingTags.Count -eq 1) {
    $releaseTag = $matchingTags[0]
} elseif ($tagsAtHead.Count -gt 0) {
    throw "A Git tag on HEAD must match Cargo.toml version '$appVersion' (with an optional leading v)."
} else {
    $releaseTag = "v$appVersion"
}
$tagVersion = $releaseTag -replace '^v', ''
if ($tagVersion -ne $appVersion) {
    throw "Git tag '$releaseTag' must match Cargo.toml version '$appVersion' (with an optional leading v)."
}

$vcvars = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
if (Test-Path $vcvars) {
    cmd /c "`"$vcvars`" >nul && cargo build --release --locked"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$isccCandidates = @(
    (Get-Command iscc -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue),
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) }

$iscc = $isccCandidates | Select-Object -First 1
if (-not $iscc) {
    Write-Error "Inno Setup 6 (ISCC.exe) not found. Install via: winget install --id JRSoftware.InnoSetup -e"
}

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }
$appExe = (Resolve-Path -LiteralPath (Join-Path $targetDir "release\kaze.exe")).Path
& $iscc "/DMyAppVersion=$appVersion" "/DMyAppTag=$releaseTag" "/DMyAppExePath=$appExe" (Join-Path $PSScriptRoot "kaze.iss")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$installerPath = Join-Path $root "dist\Kaze-Setup-$releaseTag.exe"
$checksumPath = "$installerPath.sha256"
$hash = (Get-FileHash -LiteralPath $installerPath -Algorithm SHA256).Hash.ToLowerInvariant()
$installerName = Split-Path -Leaf $installerPath
[System.IO.File]::WriteAllText($checksumPath, "$hash  $installerName`n", [System.Text.UTF8Encoding]::new($false))

Get-Item -LiteralPath $installerPath, $checksumPath | Select-Object Name, Length, FullName
