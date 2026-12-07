#requires -Version 7.4
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$projectDir = Split-Path -Parent $PSScriptRoot
$cacheDir = Join-Path $projectDir '.media-cache'
$sourceDir = Join-Path $cacheDir 'sources'
$releaseDir = Join-Path $projectDir 'release'
$noticeFile = Join-Path $projectDir 'third-party/ffmpeg-build.md'
$lockFile = Join-Path $projectDir 'third-party/media-lock.json'
$mediaLock = Get-Content -Raw -LiteralPath $lockFile | ConvertFrom-Json -AsHashtable
$msysDir = Join-Path $cacheDir 'msys64'
$bashExe = Join-Path $msysDir 'usr/bin/bash.exe'
$runtimeDir = Join-Path $projectDir 'src-tauri/media-runtime'
$buildDir = Join-Path $cacheDir 'ffmpeg-win64'
$ffmpegVersion = $mediaLock.ffmpeg.version
$ffmpegName = "ffmpeg-$ffmpegVersion"
$recipe = Join-Path $PSScriptRoot 'build-ffmpeg.sh'
$ffmpegSource = Join-Path $cacheDir $ffmpegName
$env:MSYSTEM = 'MINGW64'
$env:CONVERTERLAB_MEDIA_ROOT = $projectDir
$env:CONVERTERLAB_FFMPEG_VERSION = $ffmpegVersion

function Save-VerifiedFile($Url, $Destination, $Sha256) {
    if ((Test-Path -LiteralPath $Destination -PathType Leaf) -and (Get-FileHash -LiteralPath $Destination).Hash -eq $Sha256) {
        return
    }
    $temporary = "$Destination.download"
    & curl.exe --fail --silent --show-error --location --retry 2 --output $temporary $Url
    if ($LASTEXITCODE -ne 0) { throw "Download failed for $Url" }
    if ((Get-FileHash -LiteralPath $temporary).Hash -ne $Sha256) { throw "SHA-256 mismatch for $Url" }
    Move-Item -LiteralPath $temporary -Destination $Destination -Force
}

function Invoke-Msys($Script) {
    $enterProject = 'cd "$(cygpath -u "$CONVERTERLAB_MEDIA_ROOT")" && '
    & $bashExe -lc ($enterProject + $Script)
    if ($LASTEXITCODE -ne 0) { throw "MSYS2 command failed with exit code $LASTEXITCODE" }
}

function Expand-Checked($Archive, $Directory) {
    New-Item -ItemType Directory -Force -Path $Directory | Out-Null
    & tar.exe -xf $Archive -C $Directory
    if ($LASTEXITCODE -ne 0) { throw "Unable to extract $Archive" }
}

function Copy-ArchiveMember($Archive, $Member, $Destination) {
    & tar.exe -xOf $Archive $Member > $Destination
    if ($LASTEXITCODE -ne 0 -or (Get-Item -LiteralPath $Destination).Length -eq 0) {
        throw "Unable to extract license $Member from $Archive"
    }
}

New-Item -ItemType Directory -Force -Path $cacheDir,$sourceDir,$releaseDir | Out-Null
if (-not (Test-Path -LiteralPath $bashExe)) {
    $msysArchive = Join-Path $cacheDir 'msys2-base.tar.xz'
    Save-VerifiedFile $mediaLock.msys2.url $msysArchive $mediaLock.msys2.sha256
    Expand-Checked $msysArchive $cacheDir
}

Invoke-Msys 'pacman --noconfirm --needed -Sy make diffutils mingw-w64-x86_64-gcc mingw-w64-x86_64-nasm mingw-w64-x86_64-pkgconf'
$packageCache = Join-Path $msysDir 'var/cache/pacman/pkg'
$lockedPackageNames = foreach ($pkg in $mediaLock.codecBinaries.Keys) {
    $name = "mingw-w64-x86_64-$pkg-any.pkg.tar.zst"
    Save-VerifiedFile "https://repo.msys2.org/mingw/mingw64/$name" (Join-Path $packageCache $name) $mediaLock.codecBinaries[$pkg]
    '/var/cache/pacman/pkg/' + $name
}
Invoke-Msys ('pacman --noconfirm --needed -U ' + ($lockedPackageNames -join ' '))

$ffmpegArchive = Join-Path $cacheDir "$ffmpegName.tar.xz"
$ffmpegUrl = "https://ffmpeg.org/releases/$ffmpegName.tar.xz"
Save-VerifiedFile $ffmpegUrl $ffmpegArchive $mediaLock.ffmpeg.sha256
& curl.exe --fail --silent --show-error --location --retry 2 "$ffmpegUrl.asc" --output "$ffmpegArchive.asc"
if ($LASTEXITCODE -ne 0) { throw 'FFmpeg release signature download failed' }
$keyFile = Join-Path $cacheDir 'ffmpeg-devel.asc'
& curl.exe --fail --silent --show-error --location --retry 2 'https://ffmpeg.org/ffmpeg-devel.asc' --output $keyFile
if ($LASTEXITCODE -ne 0) { throw 'FFmpeg signing key download failed' }
$env:CONVERTERLAB_FFMPEG_KEY = $mediaLock.ffmpeg.signingKey
Invoke-Msys @'
set -e -o pipefail
export GNUPGHOME="$PWD/.media-cache/ffmpeg-keyring"
mkdir -p "$GNUPGHOME"
gpg --batch --import .media-cache/ffmpeg-devel.asc
gpg --batch --status-fd 1 --verify ".media-cache/ffmpeg-$CONVERTERLAB_FFMPEG_VERSION.tar.xz.asc" ".media-cache/ffmpeg-$CONVERTERLAB_FFMPEG_VERSION.tar.xz" |
  grep -F "[GNUPG:] VALIDSIG $CONVERTERLAB_FFMPEG_KEY "
'@
if (-not (Test-Path -LiteralPath $ffmpegSource)) { Expand-Checked $ffmpegArchive $cacheDir }

foreach ($pkg in $mediaLock.codecSources.Keys) {
    $name = "$pkg.src.tar.zst"
    Save-VerifiedFile "https://repo.msys2.org/mingw/sources/$name" (Join-Path $sourceDir $name) $mediaLock.codecSources[$pkg]
}

$recipeHash = (Get-FileHash -LiteralPath $recipe).Hash
$lockHash = (Get-FileHash -LiteralPath $lockFile).Hash
$buildStamp = Join-Path $buildDir 'converterlab-build.sha256'
$buildIdentity = "$recipeHash $lockHash"
if (-not (Test-Path -LiteralPath (Join-Path $buildDir 'ffmpeg.exe')) -or
    -not (Test-Path -LiteralPath (Join-Path $buildDir 'ffprobe.exe')) -or
    -not (Test-Path -LiteralPath $buildStamp) -or
    (Get-Content -LiteralPath $buildStamp -Raw).Trim() -ne $buildIdentity) {
    Invoke-Msys 'bash scripts/build-ffmpeg.sh ".media-cache/ffmpeg-$CONVERTERLAB_FFMPEG_VERSION" .media-cache/ffmpeg-win64'
    Set-Content -LiteralPath $buildStamp -Value $buildIdentity -Encoding utf8NoBOM
}

$stagingDir = Join-Path $cacheDir ('stage-' + [guid]::NewGuid().ToString('N'))
$runtimeStage = Join-Path $stagingDir 'media-runtime'
$licenseStage = Join-Path $runtimeStage 'licenses'
$sourceStage = Join-Path $stagingDir 'corresponding-source'
$extractedSources = Join-Path $stagingDir 'license-sources'
New-Item -ItemType Directory -Force -Path $runtimeStage,$licenseStage,$sourceStage,$extractedSources | Out-Null
Copy-Item -LiteralPath (Join-Path $buildDir 'ffmpeg.exe'),(Join-Path $buildDir 'ffprobe.exe') -Destination $runtimeStage
foreach ($library in 'libavcodec','libavfilter','libavformat','libavutil','libswresample','libswscale') {
    $libraryFile = Get-ChildItem -File -LiteralPath (Join-Path $buildDir $library) -Filter '*.dll' | Select-Object -First 1
    if (-not $libraryFile) { throw "FFmpeg build lacks the $library DLL" }
    Copy-Item -LiteralPath $libraryFile.FullName -Destination $runtimeStage
}
$mingwRoot = Join-Path $msysDir 'mingw64'
$runtimeDlls = @('libmp3lame-0.dll','libmpg123-0.dll','libogg-0.dll','libvorbis-0.dll','libvorbisenc-2.dll','libvpx-1.dll','libopus-0.dll','libopenh264-8.dll','libgcc_s_seh-1.dll','libstdc++-6.dll','libwinpthread-1.dll')
foreach ($dll in $runtimeDlls) {
    Copy-Item -LiteralPath (Join-Path $mingwRoot "bin/$dll") -Destination $runtimeStage
}

$ffmpegExe = Join-Path $runtimeStage 'ffmpeg.exe'
$ffprobeExe = Join-Path $runtimeStage 'ffprobe.exe'
$versionReport = & $ffmpegExe -version
if ($LASTEXITCODE -ne 0 -or $versionReport[0] -notlike "ffmpeg version $ffmpegVersion*") { throw 'The staged FFmpeg executable did not run' }
& $ffprobeExe -version | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'The staged FFprobe executable did not run' }
$protocols = & $ffmpegExe -hide_banner -protocols
if ($LASTEXITCODE -ne 0 -or ($protocols.Where({$_.StartsWith('  ') -and $_.Trim() -notin @('file', 'pipe')}).Count -gt 0)) {
    throw 'An unexpected protocol is enabled in the bundled FFmpeg'
}
$versionReport | Set-Content -LiteralPath (Join-Path $sourceStage 'FFMPEG-BUILD.txt') -Encoding utf8NoBOM
& $ffmpegExe -L | Set-Content -LiteralPath (Join-Path $licenseStage 'FFmpeg-license-report.txt') -Encoding utf8NoBOM
foreach ($name in 'COPYING.LGPLv2.1','COPYING.GPLv2','LICENSE.md') {
    Copy-Item -LiteralPath (Join-Path $ffmpegSource $name) -Destination (Join-Path $licenseStage "FFmpeg-$name")
}
foreach ($pkg in 'libogg','opus','openh264','libgcc','libstdc++','libwinpthread') {
    Copy-Item -LiteralPath (Join-Path $mingwRoot "share/licenses/$pkg") -Destination $licenseStage -Recurse
}

$licensePackages = @(
    @{ Path='mingw-w64-lame'; Version='4.0'; Package='4.0-1'; Format='gz'; Licenses=@('LICENSE','COPYING') },
    @{ Path='mingw-w64-libvorbis'; Version='1.3.7'; Package='1.3.7-3'; Format='gz'; Licenses=@('COPYING') },
    @{ Path='mingw-w64-libvpx'; Version='1.17.0'; Package='1.17.0-1'; Format='gz'; Licenses=@('LICENSE','PATENTS') },
    @{ Path='mingw-w64-mpg123'; Version='1.33.7'; Package='1.33.7-2'; Format='bz2'; Licenses=@('COPYING') }
)
foreach ($pkg in $licensePackages) {
    $component = $pkg.Path.Replace('mingw-w64-', '')
    $prefix = "$component-$($pkg.Version)"
    Expand-Checked (Join-Path $sourceDir "$($pkg.Path)-$($pkg.Package).src.tar.zst") $extractedSources
    $originalArchive = Join-Path $extractedSources "$($pkg.Path)/$prefix.tar.$($pkg.Format)"
    foreach ($license in $pkg.Licenses) {
        Copy-ArchiveMember $originalArchive "$prefix/$license" (Join-Path $licenseStage "$component-$license.txt")
    }
}

Copy-Item -LiteralPath $noticeFile -Destination (Join-Path $runtimeStage 'SOURCE-AND-LICENSES.md')
Copy-Item -LiteralPath $ffmpegArchive,"$ffmpegArchive.asc",$recipe,$noticeFile,$lockFile -Destination $sourceStage
foreach ($pkg in $mediaLock.codecSources.Keys) {
    Copy-Item -LiteralPath (Join-Path $sourceDir "$pkg.src.tar.zst") -Destination $sourceStage
}
Copy-Item -LiteralPath $licenseStage -Destination $sourceStage -Recurse
$sourceArchive = Join-Path $releaseDir 'ffmpeg-corresponding-source.zip'
Compress-Archive -Path (Join-Path $sourceStage '*') -DestinationPath $sourceArchive -CompressionLevel NoCompression -Force

if (Test-Path -LiteralPath $runtimeDir) {
    $resolvedRuntime = (Resolve-Path -LiteralPath $runtimeDir).Path
    if ($resolvedRuntime -ne $runtimeDir) { throw 'Unexpected path for the media runtime directory' }
    Move-Item -LiteralPath $resolvedRuntime -Destination (Join-Path $stagingDir 'previous-runtime')
}
Move-Item -LiteralPath $runtimeStage -Destination $runtimeDir
Get-FileHash -LiteralPath $sourceArchive -Algorithm SHA256
