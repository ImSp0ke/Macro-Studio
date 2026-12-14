#requires -Version 7.0
[CmdletBinding()]
param(
    [string] $outputRoot = (Join-Path (Split-Path -Parent $PSScriptRoot) 'dist'),
    [string] $wix = 'wix',
    [string] $uiExtension = 'WixToolset.UI.wixext'
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$Manifest = Join-Path $Root 'Cargo.toml'
$Package = cargo pkgid --manifest-path $Manifest --locked

if ($LASTEXITCODE -ne 0) { throw "Cannot identify the package in $Manifest" }

$Build = cargo build --manifest-path $Manifest --locked --release --message-format=json-render-diagnostics |
    ConvertFrom-Json | Where-Object package_id -eq $Package

if ($LASTEXITCODE -ne 0) { throw 'Macro Studio release build failed' }

$Binary = ($Build | Where-Object executable).executable
$Resources = ($Build | Where-Object reason -eq 'build-script-executed').out_dir
$App = Get-Item -LiteralPath $Binary
$Logo = Get-Item -LiteralPath (Join-Path $Resources 'MacroStudio.ico')
$Version = $App.VersionInfo.ProductVersion

$Reader = [IO.BinaryReader]::new($App.OpenRead())
try {
    $Reader.BaseStream.Position = 0x3C
    $Reader.BaseStream.Position = $Reader.ReadUInt32()
    if ($Reader.ReadUInt32() -ne 0x4550 -or $Reader.ReadUInt16() -ne 0x8664) {
        throw "Expected a Windows x64 executable at $Binary"
    }
} finally {
    $Reader.Dispose()
}

if ($App.VersionInfo.ProductName -ne 'Macro Studio' -or $Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Expected a versioned Macro Studio executable at $Binary"
}

$Output = Join-Path $outputRoot "v$Version"
$Artwork = Join-Path $Root "target\installer\v$Version"
New-Item -ItemType Directory -Force -Path $Output, $Artwork | Out-Null

#----------< Installer artwork >--------------------------------------------------
Add-Type -AssemblyName System.Drawing
$Mark = [System.Drawing.Icon]::new($Logo.FullName, 256, 256)
try {
    foreach ($panel in 'Banner', 'Dialog') {
        $Height = if ($panel -eq 'Banner') { 58 } else { 312 }
        $Bitmap = [System.Drawing.Bitmap]::new(986, 2 * $Height, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
        $Canvas = [System.Drawing.Graphics]::FromImage($Bitmap)
        try {
            $Canvas.Clear([System.Drawing.Color]::White)
            $Canvas.ScaleTransform(2, 2)
            $Canvas.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $Canvas.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias

            if ($panel -eq 'Banner') {
                $Canvas.DrawIcon($Mark, [System.Drawing.Rectangle]::new(438, 7, 44, 44))
            } else {
                $Strip = [System.Drawing.Rectangle]::new(0, 0, 160, 312)
                $Background = [System.Drawing.Drawing2D.LinearGradientBrush]::new(
                    $Strip, [System.Drawing.Color]::FromArgb(25, 50, 71), [System.Drawing.Color]::FromArgb(10, 19, 36), 90.0)
                $Wave = [System.Drawing.Pen]::new([System.Drawing.Color]::FromArgb(112, 65, 201, 255), 3)
                try {
                    $Canvas.FillRectangle($Background, $Strip)
                    $Canvas.DrawIcon($Mark, [System.Drawing.Rectangle]::new(34, 88, 92, 92))
                    $Wave.StartCap = $Wave.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
                    $Heights = 4, 9, 16, 7, 12, 26, 16, 6, 10, 19, 12, 6, 13, 24, 30, 15, 7, 13, 6, 10, 3
                    for ($i = 0; $i -lt $Heights.Count; $i++) {
                        $X = 10 + 7 * $i
                        $Canvas.DrawLine($Wave, $X, 253 - $Heights[$i], $X, 253 + $Heights[$i])
                    }
                } finally {
                    $Wave.Dispose()
                    $Background.Dispose()
                }
            }
            $Bitmap.Save((Join-Path $Artwork "$panel.bmp"), [System.Drawing.Imaging.ImageFormat]::Bmp)
        } finally {
            $Canvas.Dispose()
            $Bitmap.Dispose()
        }
    }
} finally {
    $Mark.Dispose()
}

$License = Get-Content -LiteralPath (Join-Path $Root 'LICENSE') -Raw
$Text = $License.Replace('\', '\\').Replace('{', '\{').Replace('}', '\}') -replace '\r?\n', '\par '
$Rtf = '{\rtf1\ansi{\fonttbl{\f0 Segoe UI;}}\f0\fs18 ' + $Text + '}'
Set-Content -LiteralPath (Join-Path $Artwork 'License.rtf') -Value $Rtf -Encoding ascii

#----------< Windows Installer >--------------------------------------------------
$Msi = Join-Path $Output 'MacroStudio-Setup-x64.msi'
& $wix build (Join-Path $PSScriptRoot 'MacroStudio.wxs') -arch x64 -culture en-US -ext $uiExtension -pdbtype none `
    -d "Version=$Version" -d "Binary=$($App.FullName)" -d "Icon=$($Logo.FullName)" `
    -d "Root=$Root" -d "Artwork=$Artwork" -out $Msi

if ($LASTEXITCODE -ne 0) {
    throw "WiX failed to build $Msi (exit $LASTEXITCODE)"
}

#----------< Portable distribution >--------------------------------------------------
$Exe = Join-Path $Output 'MacroStudio.exe'
$Ico = Join-Path $Output 'MacroStudio.ico'
$Zip = Join-Path $Output "MacroStudio-v$Version-windows-x64.zip"
$Notices = Join-Path $Output 'LICENSES.txt'
$Files = @($Exe, (Join-Path $PSScriptRoot 'README.md'), (Join-Path $Root 'LICENSE'),
           (Join-Path $Root 'assets\OFL.txt'), (Join-Path $Root 'assets\LICENSE-LUCIDE'))

Copy-Item -LiteralPath $App.FullName -Destination $Exe -Force
Copy-Item -LiteralPath $Logo.FullName -Destination $Ico -Force
Compress-Archive -LiteralPath $Files -DestinationPath $Zip -CompressionLevel Optimal -Force

$Sections = foreach ($item in @(@('Macro Studio','LICENSE'), @('Roboto Flex','assets\OFL.txt'), @('Lucide','assets\LICENSE-LUCIDE'))) {
    "=== $($item[0]) ==="
    ''
    Get-Content -LiteralPath (Join-Path $Root $item[1]) -Raw
    ''
}
$Sections | Set-Content -LiteralPath $Notices -Encoding utf8NoBOM

$Entries = foreach ($file in $Msi, $Exe, $Zip, $Ico, $Notices) {
    $Hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
    "$Hash  $([IO.Path]::GetFileName($file))"
}
$Entries | Set-Content -LiteralPath (Join-Path $Output 'SHA256SUMS.txt') -Encoding ascii
$Entries
