function Measure-DarkButtonStrip {
    param([string]$WindowImagePath, $Metrics)
    Add-Type -AssemblyName System.Drawing
    $bitmap = [System.Drawing.Bitmap]::new($WindowImagePath)
    try {
        $scale = $Metrics.Dpi / 96.0
        $leftOffset = [int](($Metrics.OuterWidth - $Metrics.ClientWidth) / 2)
        $topOffset = [int](($Metrics.OuterHeight - $Metrics.ClientHeight) / 2)
        $stripWidth = [int][Math]::Round($WindowControlCount * $WindowControlWidthLogical * $scale)
        $barHeight = [int][Math]::Round($TopBarHeightLogical * $scale)
        $x0 = [Math]::Max(0, $leftOffset + $Metrics.ClientWidth - $stripWidth)
        $y0 = [Math]::Max(0, $topOffset)
        $x1 = [Math]::Min($bitmap.Width, $leftOffset + $Metrics.ClientWidth)
        $y1 = [Math]::Min($bitmap.Height, $topOffset + $barHeight)
        $bright = 0
        $count = 0
        for ($y = $y0; $y -lt $y1; $y++) {
            for ($x = $x0; $x -lt $x1; $x++) {
                $color = $bitmap.GetPixel($x, $y)
                if ($color.R -ge $DarkButtonBrightLimit -and $color.G -ge $DarkButtonBrightLimit -and $color.B -ge $DarkButtonBrightLimit) {
                    $bright++
                }
                $count++
            }
        }
        $panelX = [Math]::Min($bitmap.Width - 1, $leftOffset + 4)
        $panelY = [Math]::Min($bitmap.Height - 1, $topOffset + 4)
        $panel = $bitmap.GetPixel($panelX, $panelY)
        return [pscustomobject]@{
            BrightPixels = $bright
            Pixels = $count
            PanelR = [int]$panel.R
            PanelG = [int]$panel.G
            PanelB = [int]$panel.B
        }
    } finally {
        $bitmap.Dispose()
    }
}

function Save-Screenshots {
    param([IntPtr]$WindowHandle, [string]$OutputDir, [string]$ScreenName, [string]$WindowName)
    Add-Type -AssemblyName System.Drawing
    Add-Type -AssemblyName System.Windows.Forms
    $metrics = Get-WindowMetrics -Handle $WindowHandle
    $virtualScreen = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $screenBitmap = [System.Drawing.Bitmap]::new([int]$virtualScreen.Width, [int]$virtualScreen.Height)
    try {
        $graphics = [System.Drawing.Graphics]::FromImage($screenBitmap)
        try {
            $graphics.CopyFromScreen([int]$virtualScreen.Left, [int]$virtualScreen.Top, 0, 0, $screenBitmap.Size)
        } finally {
            $graphics.Dispose()
        }
        $screenPath = Join-Path $OutputDir $ScreenName
        $screenBitmap.Save($screenPath, [System.Drawing.Imaging.ImageFormat]::Png)
        $left = [Math]::Max($metrics.Left, [int]$virtualScreen.Left)
        $top = [Math]::Max($metrics.Top, [int]$virtualScreen.Top)
        $right = [Math]::Min($metrics.Right, [int]$virtualScreen.Right)
        $bottom = [Math]::Min($metrics.Bottom, [int]$virtualScreen.Bottom)
        $width = $right - $left
        $height = $bottom - $top
        if ($width -le 0 -or $height -le 0) {
            throw 'The window rectangle does not intersect the screen.'
        }
        $crop = [System.Drawing.Rectangle]::new(($left - [int]$virtualScreen.Left), ($top - [int]$virtualScreen.Top), $width, $height)
        $windowBitmap = $screenBitmap.Clone($crop, $screenBitmap.PixelFormat)
        try {
            $windowPath = Join-Path $OutputDir $WindowName
            $windowBitmap.Save($windowPath, [System.Drawing.Imaging.ImageFormat]::Png)
        } finally {
            $windowBitmap.Dispose()
        }
    } finally {
        $screenBitmap.Dispose()
    }
}

function Send-OverlayToggleKey {
    param([IntPtr]$Handle)
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 150
        if ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -ne $Handle.ToInt64()) {
            return $false
        }
        Add-Type -AssemblyName System.Windows.Forms
        [System.Windows.Forms.SendKeys]::SendWait('^b')
        return $true
    } catch {
        return $false
    }
}

function Send-DraftLines {
    param([IntPtr]$Handle, [string]$Keys)
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 150
        if ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -ne $Handle.ToInt64()) {
            return $false
        }
        Add-Type -AssemblyName System.Windows.Forms
        [System.Windows.Forms.SendKeys]::SendWait($Keys)
        return $true
    } catch {
        return $false
    }
}

function Send-LogicalClick {
    param([IntPtr]$Handle, [double]$LogicalX, [double]$LogicalY)
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 150
        if ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -ne $Handle.ToInt64()) {
            return $false
        }
        $metrics = Get-WindowMetrics -Handle $Handle
        $scale = $metrics.Dpi / 96.0
        $x = [int][Math]::Round($metrics.PhysicalClientX + $LogicalX * $scale)
        $y = [int][Math]::Round($metrics.PhysicalClientY + $LogicalY * $scale)
        [void][AppWindowRunNative]::SetCursorPos($x - 1, $y)
        Start-Sleep -Milliseconds 100
        [void][AppWindowRunNative]::SetCursorPos($x, $y)
        Start-Sleep -Milliseconds 150
        [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 80
        [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 150
        return $true
    } catch {
        return $false
    }
}

function Send-ScreenDrag {
    param(
        [IntPtr]$Handle,
        [int]$StartX,
        [int]$StartY,
        [int]$EndX,
        [int]$EndY,
        [int]$Steps = 8
    )
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 150
        if ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -ne $Handle.ToInt64()) {
            return $false
        }
        [void][AppWindowRunNative]::SetCursorPos($StartX, $StartY)
        Start-Sleep -Milliseconds 100
        [AppWindowRunNative]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 80
        for ($step = 1; $step -le $Steps; $step++) {
            $t = $step / [double]$Steps
            $x = [int][Math]::Round($StartX + ($EndX - $StartX) * $t)
            $y = [int][Math]::Round($StartY + ($EndY - $StartY) * $t)
            [void][AppWindowRunNative]::SetCursorPos($x, $y)
            Start-Sleep -Milliseconds 30
        }
        [AppWindowRunNative]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 200
        return $true
    } catch {
        return $false
    }
}

function Send-Keys {
    param([IntPtr]$Handle, [string]$Keys)
    try {
        [void][AppWindowRunNative]::SetForegroundWindow($Handle)
        Start-Sleep -Milliseconds 150
        if ([AppWindowRunNative]::GetForegroundWindow().ToInt64() -ne $Handle.ToInt64()) {
            return $false
        }
        Add-Type -AssemblyName System.Windows.Forms
        [System.Windows.Forms.SendKeys]::SendWait($Keys)
        return $true
    } catch {
        return $false
    }
}

function Save-SettingsScreenshots {
    param([IntPtr]$Handle, [string]$ArtifactRoot, [string]$Stem, [int[]]$Points)
    for ($index = 0; $index -lt $Points.Count; $index += 2) {
        $sent = Send-LogicalClick -Handle $Handle -LogicalX $Points[$index] -LogicalY $Points[$index + 1]
        if (-not $sent) {
            Add-SummaryLine "- Settings pictures ${Stem}: skipped because the runner did not send the click."
            return
        }
        Start-Sleep -Milliseconds $KeyPressSettleMilliseconds
    }
    try {
        Save-Screenshots -WindowHandle $Handle -OutputDir $ArtifactRoot -ScreenName "screen-$Stem.png" -WindowName "window-$Stem.png"
        Add-SummaryLine "- Settings pictures: screen-$Stem.png and window-$Stem.png."
    } catch {
        Add-Failure "Settings pictures $Stem failed: $($_.Exception.Message)"
    }
}
