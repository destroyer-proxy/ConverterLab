[CmdletBinding()]
param([switch]$SkipMedia)

$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $project
try {
    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
    if ((-not (Get-Command cargo -ErrorAction SilentlyContinue)) -and (Test-Path -LiteralPath $cargoBin)) {
        $env:Path = "$cargoBin;$env:Path"
    }

    if (-not $SkipMedia) {
        & "$PSScriptRoot\prepare-media.ps1"
        & "$PSScriptRoot\prepare-downloader.ps1"
    }
    if (-not (Test-Path -LiteralPath 'src-tauri/download-runtime/python.exe')) {
        throw 'Missing the verified downloader runtime.'
    }
    foreach ($binary in 'ffmpeg.exe', 'ffprobe.exe') {
        if (-not (Test-Path -LiteralPath "src-tauri/media-runtime/$binary")) {
            throw "Missing media runtime file $binary."
        }
    }

    node scripts/dependency-notices.mjs
    if ($LASTEXITCODE -ne 0) { throw 'Could not generate the third-party inventory.' }

    npm run tauri -- build --ci --bundles nsis --target x86_64-pc-windows-msvc -- --locked
    if ($LASTEXITCODE -ne 0) { throw 'Tauri release build failed.' }

    $version = (Get-Content -Raw -LiteralPath 'src-tauri/tauri.conf.json' | ConvertFrom-Json).version
    $target = 'src-tauri/target/x86_64-pc-windows-msvc/release'
    $application = Join-Path $target 'ConverterLab.exe'
    $installer = Join-Path $target "bundle/nsis/ConverterLab_${version}_x64-setup.exe"
    if (-not (Test-Path -LiteralPath $application) -or -not (Test-Path -LiteralPath $installer)) {
        throw 'The versioned x64 build outputs are missing.'
    }

    $distribution = New-Item -ItemType Directory -Force -Path "release/$version"
    $portableDir = ".build/portable-$version"
    if (Test-Path -LiteralPath $portableDir) {
        Remove-Item -LiteralPath $portableDir -Recurse -Force
    }
    $portable = New-Item -ItemType Directory -Force -Path $portableDir
    Copy-Item -LiteralPath $application,'LICENSE','THIRD_PARTY_NOTICES.md','src-tauri/media-runtime','src-tauri/download-runtime','third-party' -Destination $portable.FullName -Recurse -Force
    Copy-Item -LiteralPath 'src-tauri/assets/IBMPlexMono-OFL.txt' -Destination (Join-Path $portable.FullName 'third-party') -Force
    New-Item -ItemType File -Force -Path (Join-Path $portable.FullName 'ConverterLab.portable') | Out-Null
    Copy-Item -LiteralPath 'docs/portable-readme.txt' -Destination (Join-Path $portable.FullName 'README.txt') -Force

    $minZipTime = [DateTime]::SpecifyKind([DateTime]::new(1980, 1, 1, 0, 0, 0), [DateTimeKind]::Utc)
    Get-ChildItem -LiteralPath $portable.FullName -Recurse -Force | ForEach-Object {
        if ($_.LastWriteTimeUtc -lt $minZipTime) {
            $_.LastWriteTimeUtc = $minZipTime
        }
    }

    $setupName = "ConverterLab-$version-windows-x64-setup.exe"
    $portableName = "ConverterLab-$version-windows-x64-portable.zip"
    $exeName = "ConverterLab-$version-windows-x64.exe"
    Copy-Item -LiteralPath $installer -Destination (Join-Path $distribution.FullName $setupName) -Force
    $compactName = "ConverterLab-$version-windows-x64-compact-setup.exe"
    npm run tauri -- bundle --ci --bundles nsis --target x86_64-pc-windows-msvc --config src-tauri/tauri.compact.conf.json
    if ($LASTEXITCODE -ne 0) { throw 'Compact NSIS bundle failed.' }
    Copy-Item -LiteralPath $installer -Destination (Join-Path $distribution.FullName $compactName) -Force
    Copy-Item -LiteralPath $application -Destination (Join-Path $distribution.FullName $exeName) -Force
    $zip = Join-Path $distribution.FullName $portableName
    Compress-Archive -LiteralPath (Get-ChildItem -LiteralPath $portable.FullName | ForEach-Object FullName) -DestinationPath $zip -CompressionLevel Optimal -Force

    $source = 'release/ffmpeg-corresponding-source.zip'
    if (-not (Test-Path -LiteralPath $source)) { throw 'Matching FFmpeg source archive is required.' }
    $sourceName = "ConverterLab-$version-ffmpeg-corresponding-source.zip"
    Copy-Item -LiteralPath $source -Destination (Join-Path $distribution.FullName $sourceName) -Force
    $entries = foreach ($name in $compactName, $setupName, $portableName, $exeName, $sourceName) {
        $path = Join-Path $distribution.FullName $name
        $hash = Get-FileHash -LiteralPath $path -Algorithm SHA256
        '{0}  {1}' -f $hash.Hash.ToLowerInvariant(), $name
    }
    $entries | Set-Content -LiteralPath (Join-Path $distribution.FullName 'SHA256SUMS.txt') -Encoding ascii
    Get-ChildItem -LiteralPath $distribution.FullName | Select-Object Name, Length
}
finally {
    Pop-Location
}
