# Generates assets/app.ico: a rendered page (a "#" heading mark, a blue heading bar and lines
# of text) on a dark rounded square.
# Run from the repository root: powershell -ExecutionPolicy Bypass -File tools\make-icon.ps1
#
# Sizes up to 32 px are drawn from hand-made pixel layouts, so they stay sharp. Larger sizes are drawn from a 64-unit layout with rounded ends
# and a slanted "#".
Add-Type -AssemblyName System.Drawing

$bgColor = [System.Drawing.Color]::FromArgb(255, 0x1f, 0x23, 0x28)
$white = [System.Drawing.Color]::White
$blue = [System.Drawing.Color]::FromArgb(255, 0x44, 0x93, 0xf8)
$gray = [System.Drawing.Color]::FromArgb(255, 0x91, 0x98, 0xa1)

function New-RoundRect([double]$x, [double]$y, [double]$w, [double]$h, [double]$r) {
    $r = [Math]::Min($r, [Math]::Min($w, $h) / 2)
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    if ($r -le 0) { $p.AddRectangle((New-Object System.Drawing.RectangleF $x, $y, $w, $h)); return $p }
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    return $p
}

# Pixel layouts for the small sizes: x, y, width, height of each part. The "#" is two uprights
# and two crossbars, the heading bar is centred on it, and three text lines sit below. 32 px
# uses the 16 px layout at double scale.
$layouts = @{
    16 = @{ hash = @(@(3, 2, 1, 6), @(6, 2, 1, 6), @(2, 3, 6, 1), @(2, 6, 6, 1)); bar = @(9, 4, 5, 2)
            lines = @(@(2, 9, 12, 1), @(2, 11, 10, 1), @(2, 13, 7, 1)); radius = 3 }
    20 = @{ hash = @(@(4, 3, 1, 7), @(7, 3, 1, 7), @(3, 4, 6, 1), @(3, 7, 6, 1)); bar = @(11, 5, 6, 2)
            lines = @(@(3, 12, 14, 1), @(3, 14, 12, 1), @(3, 16, 9, 1)); radius = 4 }
    24 = @{ hash = @(@(4, 3, 2, 9), @(9, 3, 2, 9), @(3, 4, 9, 2), @(3, 9, 9, 2)); bar = @(14, 6, 7, 3)
            lines = @(@(3, 14, 18, 2), @(3, 17, 15, 2), @(3, 20, 11, 2)); radius = 4.5 }
}

function Draw-Small($g, [int]$s) {
    $k = if ($s -eq 32) { 2 } else { 1 }
    $l = $layouts[[int]($s / $k)]
    $g.SmoothingMode = 'AntiAlias'
    $g.FillPath((New-Object System.Drawing.SolidBrush $bgColor), (New-RoundRect 0 0 $s $s ($l.radius * $k)))
    $g.SmoothingMode = 'None'
    $fill = {
        param($color, $r)
        $g.FillRectangle((New-Object System.Drawing.SolidBrush $color), [int]($r[0] * $k), [int]($r[1] * $k), [int]($r[2] * $k), [int]($r[3] * $k))
    }
    foreach ($r in $l.hash) { & $fill $white $r }
    & $fill $blue $l.bar
    foreach ($r in $l.lines) { & $fill $gray $r }
}

function Draw-Large($g, [int]$s) {
    $u = $s / 64.0
    $g.SmoothingMode = 'AntiAlias'
    $g.FillPath((New-Object System.Drawing.SolidBrush $bgColor), (New-RoundRect (2 * $u) (2 * $u) (60 * $u) (60 * $u) (12 * $u)))
    $pen = New-Object System.Drawing.Pen $white, (4 * $u)
    $pen.StartCap = 'Round'; $pen.EndCap = 'Round'
    $g.DrawLine($pen, [float](16 * $u), [float](12 * $u), [float](13 * $u), [float](30 * $u))
    $g.DrawLine($pen, [float](25 * $u), [float](12 * $u), [float](22 * $u), [float](30 * $u))
    $g.DrawLine($pen, [float](10 * $u), [float](18 * $u), [float](28 * $u), [float](18 * $u))
    $g.DrawLine($pen, [float](9 * $u), [float](25 * $u), [float](27 * $u), [float](25 * $u))
    $g.FillPath((New-Object System.Drawing.SolidBrush $blue), (New-RoundRect (33 * $u) (15 * $u) (21 * $u) (7 * $u) (3.5 * $u)))
    $grayBrush = New-Object System.Drawing.SolidBrush $gray
    foreach ($line in @(@(37, 44), @(45, 38), @(53, 28))) {
        $g.FillPath($grayBrush, (New-RoundRect (10 * $u) ($line[0] * $u) ($line[1] * $u) (4.5 * $u) (2.25 * $u)))
    }
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$pngs = @()
$outDir = if ($args.Count -gt 0) { $args[0] } else { $null }
foreach ($s in $sizes) {
    $bmp = New-Object System.Drawing.Bitmap $s, $s
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.Clear([System.Drawing.Color]::Transparent)
    # Pixel edges at whole coordinates, so a square from 0 to the size covers every pixel.
    $g.PixelOffsetMode = 'Half'
    if ($s -le 32) { Draw-Small $g $s } else { Draw-Large $g $s }
    $g.Dispose()

    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $pngs += , $ms.ToArray()
    # Optional: also write each size as a PNG, for previewing.
    if ($outDir) { $bmp.Save((Join-Path $outDir "icon-$s.png"), [System.Drawing.Imaging.ImageFormat]::Png) }
    $bmp.Dispose()
}

# ICO container with PNG-compressed entries.
$out = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter $out
$bw.Write([UInt16]0); $bw.Write([UInt16]1); $bw.Write([UInt16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $s = $sizes[$i]; $len = $pngs[$i].Length
    $dim = if ($s -ge 256) { 0 } else { $s }
    $bw.Write([byte]$dim); $bw.Write([byte]$dim); $bw.Write([byte]0); $bw.Write([byte]0)
    $bw.Write([UInt16]1); $bw.Write([UInt16]32); $bw.Write([UInt32]$len); $bw.Write([UInt32]$offset)
    $offset += $len
}
foreach ($p in $pngs) { $bw.Write($p) }
$bw.Flush()
[System.IO.File]::WriteAllBytes((Join-Path (Get-Location) "assets\app.ico"), $out.ToArray())
Write-Output "Wrote assets\app.ico"
