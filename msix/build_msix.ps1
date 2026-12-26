$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$cargoManifest = Get-Content (Join-Path $root "Cargo.toml") -Raw
$versionMatch = [regex]::Match($cargoManifest, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) {
    throw "Could not read the package version from Cargo.toml."
}
$appVersion = $versionMatch.Groups[1].Value
$baseVersion = ($appVersion -split '-')[0]
$msixVersion = "$baseVersion.0"

Write-Host "Building Kaze Store binary (v$appVersion -> MSIX $msixVersion)..."
$vcvars = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
if (Test-Path $vcvars) {
    cmd /c "`"$vcvars`" >nul && cargo build --release --locked --features store"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    cargo build --release --locked --features store
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$makeappx = Get-ChildItem -Path "C:\Program Files (x86)\Windows Kits\10\bin" -Recurse -Filter "makeappx.exe" -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -like "*\x64\*" } |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName
if (-not $makeappx) {
    throw "makeappx.exe not found in Windows Kits 10."
}

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }
$appExe = (Resolve-Path -LiteralPath (Join-Path $targetDir "release\kaze.exe")).Path

$stageDir = Join-Path $PSScriptRoot "_stage"
if (Test-Path $stageDir) { Remove-Item -LiteralPath $stageDir -Recurse -Force }
New-Item -ItemType Directory -Path (Join-Path $stageDir "Assets") -Force | Out-Null

Copy-Item -LiteralPath $appExe -Destination (Join-Path $stageDir "kaze.exe") -Force
Copy-Item -Path (Join-Path $PSScriptRoot "Assets\*") -Destination (Join-Path $stageDir "Assets") -Force

[xml]$appxXml = Get-Content (Join-Path $PSScriptRoot "AppxManifest.xml") -Raw
$appxXml.Package.Identity.Version = $msixVersion
$xmlSettings = New-Object System.Xml.XmlWriterSettings
$xmlSettings.Encoding = [System.Text.UTF8Encoding]::new($false)
$xmlSettings.Indent = $true
$writer = [System.Xml.XmlWriter]::Create((Join-Path $stageDir "AppxManifest.xml"), $xmlSettings)
try {
    $appxXml.Save($writer)
} finally {
    $writer.Dispose()
}

$distDir = Join-Path $root "dist"
New-Item -ItemType Directory -Path $distDir -Force | Out-Null
$msixPath = Join-Path $distDir "Kaze-Store-v$appVersion.msix"
if (Test-Path $msixPath) { Remove-Item -LiteralPath $msixPath -Force }

& $makeappx pack /d $stageDir /p $msixPath /o
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Remove-Item -LiteralPath $stageDir -Recurse -Force
Get-Item -LiteralPath $msixPath | Select-Object Name, Length, FullName
