function Initialize-NativeWindowApi {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class AppWindowRunNative {
    public const uint GwOwner = 4;
    public const uint WmClose = 0x0010;
    public const uint WmSetText = 0x000C;
    public const uint WmGetText = 0x000D;
    public const uint WmGetTextLength = 0x000E;
    public const string DialogClassName = "#32770";
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [StructLayout(LayoutKind.Sequential)]
    public struct WindowRect {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct WindowPoint {
        public int X;
        public int Y;
    }
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr handle, out WindowRect rect);
    [DllImport("user32.dll")]
    public static extern bool GetClientRect(IntPtr handle, out WindowRect rect);
    [DllImport("user32.dll")]
    public static extern bool ClientToScreen(IntPtr handle, ref WindowPoint point);
    [DllImport("user32.dll")]
    public static extern uint GetDpiForWindow(IntPtr handle);
    [DllImport("user32.dll")]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr handle);
    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")]
    public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")]
    public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extraInfo);
    [DllImport("user32.dll")]
    public static extern IntPtr GetWindow(IntPtr hWnd, uint uCmd);
    [DllImport("user32.dll")]
    public static extern IntPtr GetParent(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern int GetDlgCtrlID(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern bool IsWindow(IntPtr hWnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetClassName(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);
    [DllImport("user32.dll")]
    public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll")]
    public static extern bool EnumChildWindows(IntPtr hWndParent, EnumWindowsProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wParam, string lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wParam, StringBuilder lParam);
    [DllImport("user32.dll")]
    public static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

    public static IntPtr GetOwnerWindow(IntPtr handle) {
        return GetWindow(handle, GwOwner);
    }

    public static string GetControlClassName(IntPtr handle) {
        StringBuilder buffer = new StringBuilder(64);
        int length = GetClassName(handle, buffer, buffer.Capacity);
        return length > 0 ? buffer.ToString() : string.Empty;
    }

    public static string GetControlText(IntPtr handle) {
        int length = (int)SendMessage(handle, WmGetTextLength, IntPtr.Zero, IntPtr.Zero);
        if (length <= 0) {
            return string.Empty;
        }
        StringBuilder buffer = new StringBuilder(length + 1);
        SendMessage(handle, WmGetText, (IntPtr)buffer.Capacity, buffer);
        return buffer.ToString();
    }

    public static bool SetControlText(IntPtr handle, string text) {
        return SendMessage(handle, WmSetText, IntPtr.Zero, text) != IntPtr.Zero;
    }

    public static bool PostCloseWindow(IntPtr handle) {
        return PostMessage(handle, WmClose, IntPtr.Zero, IntPtr.Zero);
    }

    public static IntPtr FindChildControl(IntPtr dialogHandle, string wantedClass, int wantedCtrlId) {
        IntPtr found = IntPtr.Zero;
        EnumChildWindows(dialogHandle, (hWnd, lParam) => {
            if (!IsWindowVisible(hWnd)) {
                return true;
            }
            if (GetDlgCtrlID(hWnd) != wantedCtrlId) {
                return true;
            }
            if (string.Equals(GetControlClassName(hWnd), wantedClass, StringComparison.OrdinalIgnoreCase)) {
                found = hWnd;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static IntPtr FindDialogFolderEdit(IntPtr dialogHandle, int primaryCtrlId, int comboCtrlId) {
        IntPtr primary = FindChildControl(dialogHandle, "Edit", primaryCtrlId);
        if (primary != IntPtr.Zero) {
            return primary;
        }
        IntPtr fallback = IntPtr.Zero;
        EnumChildWindows(dialogHandle, (hWnd, lParam) => {
            if (!IsWindowVisible(hWnd)) {
                return true;
            }
            if (!string.Equals(GetControlClassName(hWnd), "Edit", StringComparison.OrdinalIgnoreCase)) {
                return true;
            }
            IntPtr parent = GetParent(hWnd);
            if (parent == IntPtr.Zero) {
                return true;
            }
            string parentClass = GetControlClassName(parent);
            if (string.Equals(parentClass, "ComboBox", StringComparison.OrdinalIgnoreCase)
                || string.Equals(parentClass, "ComboBoxEx32", StringComparison.OrdinalIgnoreCase)
                || GetDlgCtrlID(parent) == comboCtrlId) {
                fallback = hWnd;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return fallback;
    }

    public static string DescribeChildControls(IntPtr dialogHandle) {
        StringBuilder output = new StringBuilder();
        int count = 0;
        EnumChildWindows(dialogHandle, (hWnd, lParam) => {
            if (!IsWindowVisible(hWnd) || count >= 30) {
                return true;
            }
            string cls = GetControlClassName(hWnd);
            int id = GetDlgCtrlID(hWnd);
            string text = GetControlText(hWnd);
            if (text.Length > 40) {
                text = text.Substring(0, 40);
            }
            if (output.Length > 0) {
                output.Append(" | ");
            }
            output.Append(cls).Append('#').Append(id).Append("='").Append(text).Append('\'');
            count++;
            return true;
        }, IntPtr.Zero);
        return output.ToString();
    }

    public static IntPtr FindVisibleDialogForProcess(uint processId) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hWnd, lParam) => {
            if (!IsWindowVisible(hWnd)) {
                return true;
            }
            uint ownerPid = 0;
            GetWindowThreadProcessId(hWnd, out ownerPid);
            if (ownerPid != processId) {
                return true;
            }
            string className = GetControlClassName(hWnd);
            if (className == DialogClassName) {
                found = hWnd;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
"@
    [void][AppWindowRunNative]::SetProcessDpiAwarenessContext([IntPtr](-4))
}

function Get-WindowLogicalOrigin {
    param([int]$X, [int]$Y, [int]$Dpi)
    $logicalX = [int][Math]::Round(($X * 96.0) / $Dpi)
    $logicalY = [int][Math]::Round(($Y * 96.0) / $Dpi)
    return [pscustomobject]@{ X = $logicalX; Y = $logicalY }
}

function Get-WindowMetrics {
    param([IntPtr]$Handle)
    $rect = [AppWindowRunNative+WindowRect]::new()
    if (-not [AppWindowRunNative]::GetWindowRect($Handle, [ref]$rect)) {
        throw "GetWindowRect failed for window handle $Handle."
    }
    $client = [AppWindowRunNative+WindowRect]::new()
    if (-not [AppWindowRunNative]::GetClientRect($Handle, [ref]$client)) {
        throw "GetClientRect failed for window handle $Handle."
    }
    $origin = [AppWindowRunNative+WindowPoint]::new()
    if (-not [AppWindowRunNative]::ClientToScreen($Handle, [ref]$origin)) {
        throw "ClientToScreen failed for window handle $Handle."
    }
    $dpi = [AppWindowRunNative]::GetDpiForWindow($Handle)
    if ($dpi -eq 0) {
        $dpi = 96
    }
    $outerWidth = [int]($rect.Right - $rect.Left)
    $outerHeight = [int]($rect.Bottom - $rect.Top)
    $clientWidth = [int]($client.Right - $client.Left)
    $clientHeight = [int]($client.Bottom - $client.Top)
    $size = Get-WindowLogicalOrigin -X $clientWidth -Y $clientHeight -Dpi $dpi
    $clientOrigin = Get-WindowLogicalOrigin -X $origin.X -Y $origin.Y -Dpi $dpi
    $widthOffset = $outerWidth - $clientWidth
    $heightOffset = $outerHeight - $clientHeight
    $boundsX = [int]([int]$rect.Left + [int][Math]::Floor($widthOffset / 2.0))
    $boundsY = [int]([int]$rect.Top + [int][Math]::Floor($heightOffset / 2.0))
    $boundsOrigin = Get-WindowLogicalOrigin -X $boundsX -Y $boundsY -Dpi $dpi
    return [pscustomobject]@{
        Left = [int]$rect.Left
        Top = [int]$rect.Top
        Right = [int]$rect.Right
        Bottom = [int]$rect.Bottom
        OuterWidth = $outerWidth
        OuterHeight = $outerHeight
        ClientWidth = $clientWidth
        ClientHeight = $clientHeight
        ClientX = $clientOrigin.X
        ClientY = $clientOrigin.Y
        PhysicalClientX = [int]$origin.X
        PhysicalClientY = [int]$origin.Y
        BoundsX = $boundsOrigin.X
        BoundsY = $boundsOrigin.Y
        Dpi = [int]$dpi
        LogicalWidth = $size.X
        LogicalHeight = $size.Y
    }
}

function Wait-ProcessDialogWindow {
    param([int]$ProcessId, [double]$TimeoutSeconds = 15.0)
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    $pidValue = [uint32]$ProcessId
    while ([DateTime]::UtcNow -lt $deadline) {
        $handle = [AppWindowRunNative]::FindVisibleDialogForProcess($pidValue)
        if ($handle -ne [IntPtr]::Zero) {
            return $handle
        }
        Start-Sleep -Milliseconds 100
    }
    return [IntPtr]::Zero
}

function Wait-WindowClosed {
    param([IntPtr]$Handle, [double]$TimeoutSeconds = 15.0)
    if ($Handle -eq [IntPtr]::Zero) {
        return $true
    }
    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        if (-not [AppWindowRunNative]::IsWindow($Handle)) {
            return $true
        }
        Start-Sleep -Milliseconds 100
    }
    return (-not [AppWindowRunNative]::IsWindow($Handle))
}
