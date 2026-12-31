param(
    [string]$Profile = "fast",
    [switch]$RunTry,
    [switch]$CheckOnly
)

$ErrorActionPreference = "Stop"

# Keep all Rust/Cargo/build caches and temp files strictly on B:
$env:RUSTUP_HOME = "B:\ASH_OUTILS\rust\rustup"
$env:CARGO_HOME = "B:\ASH_OUTILS\rust\cargo"
$env:CARGO_TARGET_DIR = "B:\ASH_OUTILS\rust\target\smooth-fork"
$env:TEMP = "B:\ASH_OUTILS\rust\tmp"
$env:TMP = "B:\ASH_OUTILS\rust\tmp"

$msvc = "B:\ASH_UNREAL\VS2026\VC\Tools\MSVC\14.50.35717"
$sdk = "C:\Program Files (x86)\Windows Kits\10"
$sdkVer = "10.0.26100.0"

$env:PATH = @(
    "B:\ASH_OUTILS\rust\cargo\bin",
    "$msvc\bin\Hostx64\x64",
    "$sdk\bin\$sdkVer\x64",
    $env:PATH
) -join ";"

$env:LIB = @(
    "$msvc\lib\x64",
    "$sdk\Lib\$sdkVer\um\x64",
    "$sdk\Lib\$sdkVer\ucrt\x64"
) -join ";"

$env:INCLUDE = @(
    "$msvc\include",
    "$sdk\Include\$sdkVer\um",
    "$sdk\Include\$sdkVer\ucrt",
    "$sdk\Include\$sdkVer\shared"
) -join ";"

New-Item -ItemType Directory -Force -Path $env:CARGO_TARGET_DIR, $env:TEMP | Out-Null

Push-Location $PSScriptRoot
try {
    if ($CheckOnly) {
        & cargo check --workspace
    } elseif ($Profile -eq "release") {
        & cargo build --release
    } else {
        & cargo build --profile $Profile
    }
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $exe = Join-Path $env:CARGO_TARGET_DIR "$Profile\smooth.exe"
    Write-Host "BUILD_OK: $exe"
    if ($RunTry -and (Test-Path $exe)) {
        & $exe --try
    }
} finally {
    Pop-Location
}
