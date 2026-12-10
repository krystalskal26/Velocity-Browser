$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
Push-Location -LiteralPath $root
try {
    cargo build --locked --release -p browser-ui
    if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed.' }

    $release = Join-Path $root 'target/release'
    $tools = Join-Path $root 'target/packaging-tools'
    $wix = Join-Path $tools 'wix.exe'
    if (-not (Test-Path -LiteralPath $wix)) {
        dotnet tool install wix --tool-path $tools --version 6.0.2
        if ($LASTEXITCODE -ne 0) { throw 'WiX installation failed.' }
    }

    $out = Join-Path $root 'dist'
    New-Item -ItemType Directory -Path $out -Force | Out-Null
    & $wix build (Join-Path $PSScriptRoot 'main.wxs') -arch x64 -d "BinDir=$release" -o (Join-Path $out 'Velocity-x64.msi')
    if ($LASTEXITCODE -ne 0) { throw 'MSI build failed.' }

    $portable = Join-Path $root 'target/portable-package'
    Remove-Item -LiteralPath $portable -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Path $portable -Force | Out-Null
    $exe = Join-Path $portable 'Velocity.exe'
    $flag = Join-Path $portable 'portable.flag'
    $readme = Join-Path $portable 'README.txt'
    Copy-Item -LiteralPath (Join-Path $release 'browser-ui.exe') -Destination $exe -Force
    New-Item -ItemType File -Path $flag -Force | Out-Null
    Set-Content -Encoding ascii -LiteralPath $readme -Value @(
        'Velocity Portable for Windows x64',
        'Extract all files together and launch Velocity.exe.',
        'Microsoft Edge WebView2 Evergreen Runtime is required.',
        'The browser creates VelocityData beside the executable.'
    )
    Compress-Archive -LiteralPath $exe,$flag,$readme -DestinationPath (Join-Path $out 'Velocity-Portable-x64.zip') -Force
} finally {
    Pop-Location
}
