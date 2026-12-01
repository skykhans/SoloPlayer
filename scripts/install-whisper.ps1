param(
    [string]$ModelUrl = 'https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin'
)

$ErrorActionPreference = 'Stop'
$release = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../target/release')).Path
$destination = Join-Path $release 'whisper'
$modelHash = '465707469FF3A37A2B9B8D8F89F2F99DE7299DAC'

if (Test-Path -LiteralPath $destination) {
    $model = Join-Path $destination 'ggml-base.bin'
    if ((Test-Path -LiteralPath (Join-Path $destination 'whisper-server.exe') -PathType Leaf) -and
        (Test-Path -LiteralPath $model -PathType Leaf) -and
        (Get-FileHash -LiteralPath $model -Algorithm SHA1).Hash -eq $modelHash) {
        Write-Output $destination
        return
    }
    throw 'The Whisper folder is incomplete. Move it out of target/release/whisper and try again.'
}

$stage = Join-Path $release ('.whisper-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $stage
try {
    $archive = Join-Path $stage 'whisper.zip'
    $binaries = Join-Path $stage 'binaries'
    curl.exe --fail --location --silent --show-error --connect-timeout 15 --max-time 180 --output $archive `
        'https://github.com/ggml-org/whisper.cpp/releases/download/v1.8.3/whisper-bin-x64.zip?download=true'
    if ($LASTEXITCODE -ne 0) { throw 'Could not download whisper.cpp.' }
    Expand-Archive -LiteralPath $archive -DestinationPath $binaries
    $servers = @(Get-ChildItem -LiteralPath $binaries -Recurse -File -Filter 'whisper-server.exe')
    if ($servers.Count -ne 1) {
        throw 'Unexpected layout in the whisper.cpp archive.'
    }
    $bin = (Resolve-Path -LiteralPath $servers[0].Directory.FullName).Path
    if (-not $bin.StartsWith($stage + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'The Whisper binaries are outside the installation directory.'
    }

    $install = Join-Path $stage 'install'
    $null = New-Item -Path $install -ItemType Directory
    foreach ($file in @('whisper-server.exe', 'whisper.dll', 'ggml.dll', 'ggml-base.dll', 'ggml-cpu.dll')) {
        Copy-Item -LiteralPath (Join-Path $bin $file) -Destination $install
    }
    $model = Join-Path $install 'ggml-base.bin'
    curl.exe --fail --location --silent --show-error --connect-timeout 15 --max-time 600 --output $model $ModelUrl
    if ($LASTEXITCODE -ne 0) { throw 'Could not download the multilingual Whisper base model.' }
    if ((Get-FileHash -LiteralPath $model -Algorithm SHA1).Hash -ne $modelHash) {
        throw 'The Whisper model checksum does not match.'
    }

    [IO.Directory]::Move($install, $destination)
    Write-Output $destination
} finally {
    if ((Resolve-Path -LiteralPath $stage).Path -eq $stage) {
        Remove-Item -LiteralPath $stage -Recurse
    }
}
