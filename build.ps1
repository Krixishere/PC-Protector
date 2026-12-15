# Build the desktop app and, by default, the Windows installer.
param(
    [string]$Iscc,
    [switch]$AppOnly,
    [switch]$Offline
)

$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
try {
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $arguments = @('build', '--locked', '--release', '--bins')
    if ($Offline) { $arguments += '--offline' }
    # Keep local paths out of Rust panic messages in distributed builds.
    $previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        if (-not $previousFlags -and -not $env:RUSTFLAGS -and $env:USERPROFILE) {
            $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=developer"
        }
        & cargo @arguments
        if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed.' }
    } finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    }

    New-Item -ItemType Directory -Force -Path 'dist', 'target' | Out-Null
    # Keep Cargo's cached executable unchanged.
    Copy-Item -LiteralPath (Join-Path $target 'release\pc-protector.exe') -Destination 'dist\PC-Protector.exe' -Force
    & (Join-Path $target 'release\embed_icon.exe') 'dist\PC-Protector.exe' 'target\protector.ico'
    if ($LASTEXITCODE -ne 0) { throw 'Could not embed the icons.' }
    Write-Host 'Built dist\PC-Protector.exe'
    if ($AppOnly) { return }

    if (-not $Iscc) {
        $compiler = Get-Command 'ISCC.exe' -ErrorAction SilentlyContinue
        $Iscc = @(
            'target\inno\ISCC.exe'
            (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
            (Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe')
            $compiler.Source
        ) | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1
    }
    if (-not $Iscc) { throw 'Install Inno Setup 6.7.4, pass -Iscc PATH or use -AppOnly.' }
    $version = (Select-String -LiteralPath 'Cargo.toml' -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
    & $Iscc '/Qp' "/DAppVersion=$version" 'setup.iss'
    if ($LASTEXITCODE -ne 0) { throw 'Setup build failed.' }
    Write-Host 'Built dist\PC-Protector-Setup.exe'
} finally {
    Pop-Location
}
