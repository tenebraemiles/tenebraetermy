# Makes assets/tenebraetermy.ico (the Windows executable's and installer's icon) from the SVG icons.
# Run again after changing assets/tenebraetermy.svg or tenebraetermy-small.svg:
#     pwsh scripts/make-windows-icon.ps1 [-QtBin C:\Qt\6.12.1\msvc2022_64\bin]
# Qt's `qml` tool draws the SVGs (scripts/windows-icon.qml); the PNGs go into the .ico as they are.

param([string] $QtBin = "")

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$qml = if ($QtBin) { Join-Path $QtBin 'qml.exe' } else { (Get-Command qml.exe).Source }
$work = Join-Path ([System.IO.Path]::GetTempPath()) "tenebraetermy-icon-$PID"
New-Item -ItemType Directory -Force $work | Out-Null

try {
    $assets = (Join-Path $root 'assets').Replace('\', '/')
    & $qml (Join-Path $PSScriptRoot 'windows-icon.qml') -- $assets $work.Replace('\', '/')
    if ($LASTEXITCODE) { throw "qml failed ($LASTEXITCODE)" }

    $sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
    $images = foreach ($size in $sizes) { , [System.IO.File]::ReadAllBytes((Join-Path $work "icon-$size.png")) }

    # ICO: a header, one 16-byte entry per image, then the images (PNG data).
    $stream = [System.IO.MemoryStream]::new()
    $writer = [System.IO.BinaryWriter]::new($stream)
    $writer.Write([uint16]0); $writer.Write([uint16]1); $writer.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    for ($i = 0; $i -lt $sizes.Count; $i++) {
        $dimension = if ($sizes[$i] -ge 256) { 0 } else { $sizes[$i] } # 0 means 256
        $writer.Write([byte]$dimension); $writer.Write([byte]$dimension)
        $writer.Write([byte]0); $writer.Write([byte]0)               # no palette, reserved
        $writer.Write([uint16]1); $writer.Write([uint16]32)         # planes, bits per pixel
        $writer.Write([uint32]$images[$i].Length); $writer.Write([uint32]$offset)
        $offset += $images[$i].Length
    }
    foreach ($image in $images) { $writer.Write($image) }
    $writer.Flush()
    $target = Join-Path $root 'assets\tenebraetermy.ico'
    [System.IO.File]::WriteAllBytes($target, $stream.ToArray())
    "wrote $target ($($stream.Length) bytes)"
} finally {
    Remove-Item -Recurse -Force $work -ErrorAction Ignore
}
