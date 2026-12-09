# Builds Tenebraetermy for Windows and packages it: a folder that runs as it is
# (target\dist\tenebraetermy), a zip of it, and an installer if Inno Setup is installed.
#
# Run from a Visual Studio developer shell ("x64 Native Tools" or "Developer PowerShell for VS",
# for the compiler and the C++ runtime), with Qt's bin folder given or on PATH:
#     pwsh scripts/package-windows.ps1 -QtBin C:\Qt\6.12.1\msvc2022_64\bin
# Options: -SkipBuild (package what's in target\release), -NoInstaller, -Iscc <path to ISCC.exe>.

param(
    [string] $QtBin = "",
    [switch] $SkipBuild,
    [switch] $NoInstaller,
    [string] $Iscc = ""
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $QtBin) { $QtBin = Split-Path -Parent (Get-Command qmake.exe -ErrorAction Stop).Source }
$env:QMAKE = Join-Path $QtBin 'qmake.exe'
$env:PATH = "$QtBin;$env:PATH"
if (-not $env:VCToolsRedistDir) { throw 'Run this from a Visual Studio developer shell (VCToolsRedistDir is not set).' }

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
"Tenebraetermy $version"

if (-not $SkipBuild) {
    cargo build --release
    if ($LASTEXITCODE) { throw "cargo build failed ($LASTEXITCODE)" }
}

# The application folder.
$dist = Join-Path $root 'target\dist\tenebraetermy'
Remove-Item -Recurse -Force $dist -ErrorAction Ignore
New-Item -ItemType Directory -Force $dist | Out-Null
Copy-Item target\release\tenebraetermy.exe $dist

# Qt's libraries, plugins and the QML modules the interface imports. Rendering goes through
# Direct3D 11: no software OpenGL, no DXC (Direct3D 12); Windows has its own d3dcompiler_47.dll.
# The C++ runtime is copied below, so not the redistributable's installer.
& (Join-Path $QtBin 'windeployqt.exe') --release --qmldir qml --no-translations --no-opengl-sw `
    --no-system-d3d-compiler --no-system-dxc-compiler --no-compiler-runtime (Join-Path $dist 'tenebraetermy.exe')
if ($LASTEXITCODE) { throw "windeployqt failed ($LASTEXITCODE)" }

# Controls styles that aren't used on Windows (cpp/app.h picks FluentWinUI3, or Windows before
# Windows 11; both fall back to Fusion, which builds on Basic): windeployqt copies them all.
foreach ($style in 'Imagine', 'Material', 'Universal') {
    Remove-Item -Force (Join-Path $dist "Qt6QuickControls2$style.dll"), (Join-Path $dist "Qt6QuickControls2${style}StyleImpl.dll") -ErrorAction Ignore
    Remove-Item -Recurse -Force (Join-Path $dist "qml\QtQuick\Controls\$style") -ErrorAction Ignore
}

# The C++ runtime (Qt and the C++ parts are built with /MD), next to the executable, so no
# separate Visual C++ Redistributable install is needed.
$crt = Get-ChildItem (Join-Path $env:VCToolsRedistDir 'x64') -Directory -Filter 'Microsoft.VC*.CRT' | Select-Object -First 1
if (-not $crt) { throw "C++ runtime not found in $env:VCToolsRedistDir" }
Copy-Item (Join-Path $crt.FullName '*.dll') $dist

# Icon (for notifications), shell integration, licenses.
Copy-Item assets\tenebraetermy.ico $dist
New-Item -ItemType Directory -Force (Join-Path $dist 'shell-integration') | Out-Null
Copy-Item shell-integration\tenebraetermy.ps1 (Join-Path $dist 'shell-integration')
$licenses = Join-Path $dist 'licenses'
New-Item -ItemType Directory -Force $licenses | Out-Null
Copy-Item LICENSE (Join-Path $dist 'LICENSE.txt')
Copy-Item THIRD-PARTY-NOTICES.md $licenses
Copy-Item assets\icon-themes\COPYING-ICONS (Join-Path $licenses 'breeze-icons-COPYING.txt')
@"
Qt $((& $env:QMAKE -query QT_VERSION)) (https://www.qt.io) is used under the GNU Lesser General Public
License version 3 (LGPL-3.0). Its license text is in breeze-icons-COPYING.txt (the LGPL part)
and ..\LICENSE.txt (the GPL it refers to). Qt's source code is available from
https://download.qt.io/official_releases/qt/. The Qt libraries in this folder (Qt6*.dll and
the plugins) are unmodified and can be replaced with other builds of the same Qt version.

The Microsoft Visual C++ runtime libraries (msvcp140*.dll, vcruntime140*.dll, concrt140.dll)
are redistributed under the Visual Studio license terms for redistributable code.
"@ | Set-Content -Encoding utf8 (Join-Path $licenses 'Qt-and-runtime.txt')

# Portable zip.
$out = Join-Path $root 'target\dist'
$zip = Join-Path $out "tenebraetermy-$version-windows-x64.zip"
Remove-Item -Force $zip -ErrorAction Ignore
Compress-Archive -Path $dist -DestinationPath $zip
"wrote $zip"

# Installer.
if (-not $NoInstaller) {
    if (-not $Iscc) {
        $candidates = foreach ($innoVersion in 7, 6) {
            foreach ($dir in $env:ProgramFiles, ${env:ProgramFiles(x86)}, "$env:LOCALAPPDATA\Programs") {
                if ($dir) { Join-Path $dir "Inno Setup $innoVersion\ISCC.exe" }
            }
        }
        $candidates = @($candidates) + @((Get-Command ISCC.exe -ErrorAction Ignore).Source)
        $Iscc = $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    }
    if (-not $Iscc) {
        Write-Warning 'Inno Setup (ISCC.exe, version 6 or 7) not found: no installer. Install it or pass -Iscc.'
    } else {
        & $Iscc /Q "/DAppVersion=$version" "/DDistDir=$dist" "/O$out" packaging\windows\tenebraetermy.iss
        if ($LASTEXITCODE) { throw "ISCC failed ($LASTEXITCODE)" }
        "wrote $(Join-Path $out "tenebraetermy-$version-windows-x64-setup.exe")"
    }
}
