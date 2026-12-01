param(
    [string]$MpvDll
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'target'
$release = Join-Path $target 'release'
if (!$MpvDll) {
    $MpvDll = Join-Path $release 'libmpv-2.dll'
}
$MpvDll = (Resolve-Path -LiteralPath $MpvDll).Path

function Assert-X64Binary($Path) {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        $reader.BaseStream.Position = 0x3c
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw "Expected a Windows x64 binary: $Path"
        }
    } finally {
        $reader.Dispose()
    }
}

Assert-X64Binary $MpvDll
cargo build --locked --release --manifest-path (Join-Path $root 'Cargo.toml') --target-dir $target
if ($LASTEXITCODE -ne 0) {
    throw "Solo Player Release build failed ($LASTEXITCODE)."
}

$exe = Join-Path $release 'solo-player.exe'
Assert-X64Binary $exe
$stage = Join-Path $target ("solo-player-package-" + [guid]::NewGuid().ToString('N'))
$archive = Join-Path $target 'Solo-Player-Windows-x64.zip'
$temporaryArchive = "$stage.zip"
New-Item -Path $stage -ItemType Directory | Out-Null
try {
    $stagedExe = Join-Path $stage 'solo-player.exe'
    $stagedDll = Join-Path $stage 'libmpv-2.dll'
    Copy-Item -LiteralPath $exe -Destination $stagedExe
    Copy-Item -LiteralPath $MpvDll -Destination $stagedDll
    Compress-Archive -LiteralPath $stagedExe,$stagedDll -DestinationPath $temporaryArchive
    Move-Item -LiteralPath $temporaryArchive -Destination $archive -Force
} finally {
    Remove-Item -LiteralPath (Join-Path $stage 'solo-player.exe'),(Join-Path $stage 'libmpv-2.dll') -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $stage
    if (Test-Path -LiteralPath $temporaryArchive) {
        Remove-Item -LiteralPath $temporaryArchive
    }
}
Write-Output $archive
