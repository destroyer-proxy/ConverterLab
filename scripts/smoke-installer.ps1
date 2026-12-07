[CmdletBinding()]
param([Parameter(Mandatory)][string]$Installer)

$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$installerPath = (Resolve-Path -LiteralPath $Installer).Path
$sandbox = New-Item -ItemType Directory -Force -Path (Join-Path $project '.build')
$destination = Join-Path $sandbox.FullName "install-smoke-$([guid]::NewGuid().ToString('N'))"
$uninstallKeys = @(
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
    'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
)

function Get-ConverterLabRegistration {
    Get-ItemProperty -Path ($uninstallKeys | ForEach-Object { "$_\*" }) -ErrorAction SilentlyContinue |
        Where-Object DisplayName -EQ 'ConverterLab'
}

if (Get-ConverterLabRegistration) {
    throw 'An existing ConverterLab installation was found. Use a disposable Windows user to run this smoke test.'
}

$startMenu = [Environment]::GetFolderPath('Programs')
$shortcut = Join-Path $startMenu 'ConverterLab\ConverterLab.lnk'
$desktopShortcut = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'ConverterLab.lnk'
if ((Test-Path -LiteralPath $shortcut) -or (Test-Path -LiteralPath $desktopShortcut)) {
    throw 'An existing ConverterLab shortcut was found. Use a disposable Windows user to run this smoke test.'
}

$uninstaller = Join-Path $destination 'uninstall.exe'
try {
    foreach ($phase in 'installation', 'same-version reinstall') {
        $setup = Start-Process -FilePath $installerPath -ArgumentList @('/S', "/D=$destination") -WindowStyle Hidden -Wait -PassThru
        if ($setup.ExitCode -ne 0) { throw "Silent $phase failed with exit code $($setup.ExitCode)." }

        $registration = Get-ConverterLabRegistration
        if (-not $registration -or $registration.PSPath -notlike '*HKEY_CURRENT_USER*') {
            throw 'Expected a per-user Installed Apps registration.'
        }
        foreach ($file in 'ConverterLab.exe', 'media-runtime/ffmpeg.exe', 'media-runtime/ffprobe.exe', 'THIRD_PARTY_NOTICES.md', 'LICENSE') {
            if (-not (Test-Path -LiteralPath (Join-Path $destination $file))) { throw "Installed file missing: $file" }
        }
        if (-not (Test-Path -LiteralPath $shortcut)) { throw 'Start Menu shortcut missing.' }
        $shell = New-Object -ComObject WScript.Shell
        if ($shell.CreateShortcut($shortcut).TargetPath -ne (Join-Path $destination 'ConverterLab.exe')) {
            throw 'Start Menu shortcut does not point to the installed application.'
        }
        $probeVersion = & (Join-Path $destination 'media-runtime/ffprobe.exe') -version
        if ($LASTEXITCODE -ne 0) { throw 'Installed FFprobe could not start.' }
        $probeVersion | Select-Object -First 1
        Write-Output "Verified $phase and its per-user registration and Start Menu shortcut."
    }
    Write-Output "Desktop shortcut present after silent install: $(Test-Path -LiteralPath $desktopShortcut)"
}
finally {
    if (Test-Path -LiteralPath $uninstaller) {
        $removal = Start-Process -FilePath $uninstaller -ArgumentList '/S' -WindowStyle Hidden -Wait -PassThru
        if ($removal.ExitCode -ne 0) { throw "Silent uninstall failed with exit code $($removal.ExitCode)." }
        $deadline = (Get-Date).AddSeconds(30)
        while (((Get-ConverterLabRegistration) -or (Test-Path -LiteralPath $uninstaller)) -and (Get-Date) -lt $deadline) {
            Start-Sleep -Milliseconds 200
        }
        if ((Get-ConverterLabRegistration) -or (Test-Path -LiteralPath $shortcut) -or
            (Test-Path -LiteralPath (Join-Path $destination 'ConverterLab.exe'))) {
            throw 'Uninstall left the application, registration, or Start Menu shortcut present.'
        }
        Write-Output 'Verified uninstall removed the application, registration, and Start Menu shortcut.'
    }
}
