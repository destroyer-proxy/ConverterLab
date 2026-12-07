#requires -Version 7.4
$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$cache = Join-Path $project '.media-cache/downloader'
$target = Join-Path $project 'src-tauri/download-runtime'
$locked = Get-Content -Raw -LiteralPath (Join-Path $project 'third-party/downloader-lock.json') | ConvertFrom-Json -AsHashtable
New-Item -ItemType Directory -Force -Path $cache | Out-Null

function Get-LockedAsset($Key) {
    $asset = $locked[$Key]
    $file = Join-Path $cache $asset.file
    if (-not (Test-Path -LiteralPath $file -PathType Leaf) -or (Get-FileHash -LiteralPath $file).Hash -ne $asset.sha256) {
        $partial = "$file.download"
        & curl.exe --fail --silent --show-error --location --retry 2 --output $partial $asset.url
        if ($LASTEXITCODE -ne 0) { throw "Download failed for $Key" }
        if ((Get-FileHash -LiteralPath $partial).Hash -ne $asset.sha256) { throw "SHA-256 mismatch for $Key" }
        Move-Item -LiteralPath $partial -Destination $file -Force
    }
    $file
}

$pythonArchive = Get-LockedAsset 'python'
$ytWheel = Get-LockedAsset 'yt-dlp'
$ejsWheel = Get-LockedAsset 'yt-dlp-ejs'
$quickJs = Get-LockedAsset 'quickjs'
$quickJsLicense = Get-LockedAsset 'quickjs-license'
$staging = Join-Path $cache ('stage-' + [guid]::NewGuid().ToString('N'))
$runtime = Join-Path $staging 'download-runtime'
$packages = Join-Path $runtime 'packages'
$licenses = Join-Path $runtime 'licenses'
New-Item -ItemType Directory -Force -Path $runtime,$packages,$licenses | Out-Null
& tar.exe -xf $pythonArchive -C $runtime
if ($LASTEXITCODE -ne 0) { throw 'Unable to extract the verified Python embedded archive' }
$python = Join-Path $runtime 'python.exe'
$signature = Get-AuthenticodeSignature -LiteralPath $python
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'CN=Python Software Foundation(?:,|$)') {
    throw 'Unexpected Authenticode signature for embedded Python'
}

Copy-Item -LiteralPath $ytWheel,$ejsWheel -Destination $packages
Copy-Item -LiteralPath $quickJs -Destination (Join-Path $runtime 'qjs.exe')
Copy-Item -LiteralPath $quickJsLicense -Destination (Join-Path $licenses 'QuickJS-NG-LICENSE.txt')
$pathConfig = Get-ChildItem -File -LiteralPath $runtime -Filter 'python*._pth' | Select-Object -First 1
if (-not $pathConfig) { throw 'Missing embedded Python path configuration' }
$stdlib = $pathConfig.Name.Replace('._pth', '.zip')
@($stdlib, '.', 'packages/yt_dlp.whl', 'packages/yt_dlp_ejs.whl') | Set-Content -LiteralPath $pathConfig.FullName -Encoding ascii

foreach ($entry in @{ 'yt-dlp' = $ytWheel; 'yt-dlp-ejs' = $ejsWheel }.GetEnumerator()) {
    $members = & tar.exe -tf $entry.Value
    if ($LASTEXITCODE -ne 0) { throw "Cannot inspect $($entry.Key) wheel" }
    $licensePath = $members | Where-Object { $_ -match '^[^/]+\.dist-info/licenses/LICENSE$' } | Select-Object -First 1
    if (-not $licensePath) { throw "License missing from pinned $($entry.Key) wheel" }
    & tar.exe -xOf $entry.Value $licensePath > (Join-Path $licenses "$($entry.Key)-LICENSE.txt")
    if ($LASTEXITCODE -ne 0) { throw "Cannot read $($entry.Key) license" }
}
$licenseNotice = Join-Path $project 'third-party/downloader-runtime.md'
Copy-Item -LiteralPath $licenseNotice -Destination (Join-Path $runtime 'SOURCE-AND-LICENSES.md')
$version = & $python -I -m yt_dlp --version
if ($LASTEXITCODE -ne 0 -or $version -ne $locked['yt-dlp'].cliVersion) { throw 'yt-dlp did not start or reported an unexpected version' }
$ejsVersion = & $python -I -c "from importlib.metadata import version; from importlib.resources import files; assert files('yt_dlp_ejs').joinpath('yt').is_dir(); print(version('yt-dlp-ejs'))"
if ($LASTEXITCODE -ne 0 -or $ejsVersion -ne $locked['yt-dlp-ejs'].version) { throw 'The bundled EJS scripts are missing or incompatible' }
$quickJsVersion = & (Join-Path $runtime 'qjs.exe') --version
if ($LASTEXITCODE -ne 0 -or $quickJsVersion -notmatch ([regex]::Escape($locked.quickjs.version))) { throw 'The supplied QuickJS-NG executable did not start' }

if (Test-Path -LiteralPath $target) {
    $resolved = (Resolve-Path -LiteralPath $target).Path
    if ($resolved -ne $target) { throw 'Unexpected path for the existing downloader runtime' }
    Move-Item -LiteralPath $resolved -Destination (Join-Path $staging 'previous-runtime')
}
Move-Item -LiteralPath $runtime -Destination $target
Write-Output "Prepared yt-dlp $version, EJS $ejsVersion and $quickJsVersion"
