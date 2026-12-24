$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

# The placeholder mark of the app: a rounded accent square with the panel colour "R".
$sizes = @(16, 24, 32, 48, 64, 128, 256)
$accent = [System.Drawing.Color]::FromArgb(0x2A, 0x63, 0xD9)
$letter = [System.Drawing.Color]::FromArgb(0xFF, 0xFF, 0xFF)
$cornerRadiusAt56 = 8.0
$fontSizeAt56 = 28.0

function New-IconPng([int]$Size) {
    $bitmap = [System.Drawing.Bitmap]::new($Size, $Size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $graphics.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
    $graphics.Clear([System.Drawing.Color]::Transparent)
    $radius = [single]($Size * $cornerRadiusAt56 / 56.0)
    $diameter = [single]($radius * 2.0)
    $path = [System.Drawing.Drawing2D.GraphicsPath]::new()
    $path.AddArc(0, 0, $diameter, $diameter, 180, 90)
    $path.AddArc($Size - $diameter, 0, $diameter, $diameter, 270, 90)
    $path.AddArc($Size - $diameter, $Size - $diameter, $diameter, $diameter, 0, 90)
    $path.AddArc(0, $Size - $diameter, $diameter, $diameter, 90, 90)
    $path.CloseFigure()
    $background = [System.Drawing.SolidBrush]::new($accent)
    $graphics.FillPath($background, $path)
    $fontSize = [single]($Size * $fontSizeAt56 / 56.0)
    $font = [System.Drawing.Font]::new('Segoe UI', $fontSize, [System.Drawing.FontStyle]::Regular, [System.Drawing.GraphicsUnit]::Pixel)
    $format = [System.Drawing.StringFormat]::new()
    $format.Alignment = [System.Drawing.StringAlignment]::Center
    $format.LineAlignment = [System.Drawing.StringAlignment]::Center
    $foreground = [System.Drawing.SolidBrush]::new($letter)
    $graphics.DrawString('R', $font, $foreground, [System.Drawing.RectangleF]::new(0, 0, $Size, $Size), $format)
    $stream = [System.IO.MemoryStream]::new()
    $bitmap.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    $bytes = $stream.ToArray()
    foreach ($item in @($format, $foreground, $font, $background, $path, $graphics, $bitmap, $stream)) {
        $item.Dispose()
    }
    return ,$bytes
}

$images = @(foreach ($size in $sizes) { ,(New-IconPng $size) })
$stream = [System.IO.MemoryStream]::new()
$writer = [System.IO.BinaryWriter]::new($stream)
$writer.Write([uint16]0)
$writer.Write([uint16]1)
$writer.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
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
$writer.Dispose()
$stream.Dispose()
Write-Output "Wrote $output"
