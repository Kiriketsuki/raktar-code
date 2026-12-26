$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

# Keep the largest image at the size of the Linux desktop icon.
$sizes = @(16, 24, 32, 48, 64, 128, 256)
$accent = [System.Drawing.Color]::FromArgb(0x2A, 0x63, 0xD9)
$letter = [System.Drawing.Color]::FromArgb(0xFF, 0xFF, 0xFF)
$referenceSize = 56.0
$cornerRadiusAt56 = 8.0
$fontSizeAt56 = 28.0

function New-IconPng([int]$Size) {
    $bitmap = $graphics = $path = $background = $font = $format = $foreground = $stream = $null
    try {
        $bitmap = [System.Drawing.Bitmap]::new($Size, $Size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
        $graphics.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
        $graphics.Clear([System.Drawing.Color]::Transparent)
        $radius = [single]($Size * $cornerRadiusAt56 / $referenceSize)
        $diameter = [single]($radius * 2.0)
        $path = [System.Drawing.Drawing2D.GraphicsPath]::new()
        $path.AddArc(0, 0, $diameter, $diameter, 180, 90)
        $path.AddArc($Size - $diameter, 0, $diameter, $diameter, 270, 90)
        $path.AddArc($Size - $diameter, $Size - $diameter, $diameter, $diameter, 0, 90)
        $path.AddArc(0, $Size - $diameter, $diameter, $diameter, 90, 90)
        $path.CloseFigure()
        $background = [System.Drawing.SolidBrush]::new($accent)
        $graphics.FillPath($background, $path)
        $fontSize = [single]($Size * $fontSizeAt56 / $referenceSize)
        $font = [System.Drawing.Font]::new('Segoe UI', $fontSize, [System.Drawing.FontStyle]::Regular, [System.Drawing.GraphicsUnit]::Pixel)
        $format = [System.Drawing.StringFormat]::new()
        $format.Alignment = [System.Drawing.StringAlignment]::Center
        $format.LineAlignment = [System.Drawing.StringAlignment]::Center
        $foreground = [System.Drawing.SolidBrush]::new($letter)
        $graphics.DrawString('R', $font, $foreground, [System.Drawing.RectangleF]::new(0, 0, $Size, $Size), $format)
        $stream = [System.IO.MemoryStream]::new()
        $bitmap.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
        return ,$stream.ToArray()
    } finally {
        foreach ($item in @($stream, $foreground, $format, $font, $background, $path, $graphics, $bitmap)) {
            if ($null -ne $item) { $item.Dispose() }
        }
    }
}

$images = @(foreach ($size in $sizes) { ,(New-IconPng $size) })
$stream = [System.IO.MemoryStream]::new()
$headerBytes = 6
$entryBytes = 16
$writer = $null
try {
    $writer = [System.IO.BinaryWriter]::new($stream)
    $writer.Write([uint16]0)
    $writer.Write([uint16]1)
    $writer.Write([uint16]$sizes.Count)
    $offset = $headerBytes + $entryBytes * $sizes.Count
    for ($index = 0; $index -lt $sizes.Count; $index++) {
        $size = $sizes[$index]
        $bytes = $images[$index]
        $dimension = if ($size -ge 256) { 0 } else { $size }
        $writer.Write([byte]$dimension)
        $writer.Write([byte]$dimension)
        $writer.Write([byte]0)
        $writer.Write([byte]0)
        $writer.Write([uint16]1)
        $writer.Write([uint16]32)
        $writer.Write([uint32]$bytes.Length)
        $writer.Write([uint32]$offset)
        $offset += $bytes.Length
    }
    foreach ($bytes in $images) {
        $writer.Write($bytes)
    }
    $writer.Flush()
    $output = Join-Path $PSScriptRoot 'raktar.ico'
    [System.IO.File]::WriteAllBytes($output, $stream.ToArray())
} finally {
    if ($null -ne $writer) { $writer.Dispose() }
    $stream.Dispose()
}
Write-Output "Wrote $output"
