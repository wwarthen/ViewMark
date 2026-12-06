# Generates assets/app.ico: the Markdown mark (M and down arrow) in a rounded square.
# Run from the repository root: powershell -ExecutionPolicy Bypass -File tools\make-icon.ps1
Add-Type -AssemblyName System.Drawing

$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$pngs = @()
foreach ($s in $sizes) {
    $bmp = New-Object System.Drawing.Bitmap $s, $s
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.Clear([System.Drawing.Color]::Transparent)

    # Rounded square background.
    $r = [Math]::Max(2, $s * 0.18)
    $inset = [Math]::Max(0.5, $s * 0.03)
    $w = $s - 2 * $inset
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddArc($inset, $inset, 2 * $r, 2 * $r, 180, 90)
    $path.AddArc($inset + $w - 2 * $r, $inset, 2 * $r, 2 * $r, 270, 90)
    $path.AddArc($inset + $w - 2 * $r, $inset + $w - 2 * $r, 2 * $r, 2 * $r, 0, 90)
    $path.AddArc($inset, $inset + $w - 2 * $r, 2 * $r, 2 * $r, 90, 90)
    $path.CloseFigure()
    $bg = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 36, 41, 47))
    $g.FillPath($bg, $path)

    # "M" drawn as a polyline, and a down arrow, on a 16-unit grid.
    $u = $s / 16.0
    $white = [System.Drawing.Color]::White
    $pen = New-Object System.Drawing.Pen $white, ([Math]::Max(1.2, 1.7 * $u))
    $pen.LineJoin = 'Miter'
    $pts = @(
        (New-Object System.Drawing.PointF (3.0 * $u), (11.5 * $u)),
        (New-Object System.Drawing.PointF (3.0 * $u), (4.5 * $u)),
        (New-Object System.Drawing.PointF (5.75 * $u), (8.0 * $u)),
        (New-Object System.Drawing.PointF (8.5 * $u), (4.5 * $u)),
        (New-Object System.Drawing.PointF (8.5 * $u), (11.5 * $u))
    )
    $g.DrawLines($pen, [System.Drawing.PointF[]]$pts)
    $brush = New-Object System.Drawing.SolidBrush $white
    $shaft = New-Object System.Drawing.RectangleF (11.4 * $u), (4.5 * $u), ([Math]::Max(1.2, 1.7 * $u)), (4.0 * $u)
    $g.FillRectangle($brush, $shaft)
    $arrow = @(
        (New-Object System.Drawing.PointF (9.6 * $u), (8.0 * $u)),
        (New-Object System.Drawing.PointF (14.9 * $u), (8.0 * $u)),
        (New-Object System.Drawing.PointF (12.25 * $u), (11.7 * $u))
    )
    $g.FillPolygon($brush, [System.Drawing.PointF[]]$arrow)
    $g.Dispose()

    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $pngs += , $ms.ToArray()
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
