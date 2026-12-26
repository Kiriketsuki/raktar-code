function Initialize-NativeWindowApi {
    Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
public static class AppWindowRunNative {
    public const uint GwOwner = 4;
    public const uint WmClose = 0x0010;
    public const uint WmSetText = 0x000C;
    public const uint WmGetText = 0x000D;
    public const uint WmGetTextLength = 0x000E;
    public const uint SwpNoZOrder = 0x0004;
    public const uint SwpNoActivate = 0x0010;
    public const uint InputMouse = 0;
    public const uint InputKeyboard = 1;
    public const uint KeyEventKeyUp = 0x0002;
    public const uint KeyEventUnicode = 0x0004;
    public const uint MouseEventMove = 0x0001;
    public const uint MouseEventLeftDown = 0x0002;
    public const uint MouseEventLeftUp = 0x0004;
    public const uint MouseEventWheel = 0x0800;
    public const uint MouseEventVirtualDesk = 0x4000;
    public const uint MouseEventAbsolute = 0x8000;
    public const int SmXVirtualScreen = 76;
    public const int SmYVirtualScreen = 77;
    public const int SmCxVirtualScreen = 78;
    public const int SmCyVirtualScreen = 79;
    public const ushort VkControl = 0x11;
    public const ushort VkShift = 0x10;
    public const string DialogClassName = "#32770";
    public const string ConsoleClassName = "ConsoleWindowClass";
    public const string TerminalClassName = "CASCADIA_HOSTING_WINDOW_CLASS";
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
    [StructLayout(LayoutKind.Sequential)]
    public struct MouseInput {
        public int Dx;
        public int Dy;
        public uint MouseData;
        public uint Flags;
        public uint Time;
        public UIntPtr ExtraInfo;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct KeyboardInput {
        public ushort Vk;
        public ushort Scan;
        public uint Flags;
        public uint Time;
        public UIntPtr ExtraInfo;
    }
    [StructLayout(LayoutKind.Explicit)]
    public struct InputUnion {
        [FieldOffset(0)] public MouseInput Mouse;
        [FieldOffset(0)] public KeyboardInput Keyboard;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct InputRecord {
        public uint Type;
        public InputUnion Data;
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
    public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")]
    public static extern uint SendInput(uint count, InputRecord[] inputs, int size);
    [DllImport("user32.dll")]
    public static extern int GetSystemMetrics(int nIndex);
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
    public static extern bool IsZoomed(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern bool IsWindow(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetClassName(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);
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

    private static readonly object WatcherLock = new object();
    private static readonly HashSet<long> WatcherBaseline = new HashSet<long>();
    private static readonly Dictionary<long, string> WatcherSightingsByHandle = new Dictionary<long, string>();
    private static readonly List<long> WatcherSightingOrder = new List<long>();
    private static volatile bool WatcherRunning = false;
    private static Thread WatcherThread = null;

    public static bool MoveAndResizeWindow(IntPtr handle, int x, int y, int width, int height) {
        return SetWindowPos(handle, IntPtr.Zero, x, y, width, height, SwpNoZOrder | SwpNoActivate);
    }

    public static void SendMouseWheel(int delta) {
        mouse_event(MouseEventWheel, 0, 0, unchecked((uint)delta), UIntPtr.Zero);
    }

    private static bool SendMouseInput(int dx, int dy, uint flags) {
        InputRecord[] arr = new InputRecord[1];
        arr[0].Type = InputMouse;
        arr[0].Data.Mouse.Dx = dx;
        arr[0].Data.Mouse.Dy = dy;
        arr[0].Data.Mouse.Flags = flags;
        int size = Marshal.SizeOf(typeof(InputRecord));
        return SendInput(1, arr, size) == 1;
    }

    private static bool MoveMouseAbsolute(int screenX, int screenY) {
        int vx = GetSystemMetrics(SmXVirtualScreen);
        int vy = GetSystemMetrics(SmYVirtualScreen);
        int vw = Math.Max(1, GetSystemMetrics(SmCxVirtualScreen));
        int vh = Math.Max(1, GetSystemMetrics(SmCyVirtualScreen));
        int normX = (int)Math.Round(((screenX - vx) * 65535.0) / Math.Max(1, vw - 1));
        int normY = (int)Math.Round(((screenY - vy) * 65535.0) / Math.Max(1, vh - 1));
        return SendMouseInput(normX, normY, MouseEventMove | MouseEventAbsolute | MouseEventVirtualDesk);
    }

    public static bool MoveMouseToScreen(int x, int y) {
        return MoveMouseAbsolute(x, y);
    }

    public static bool SendMouseDrag(int startX, int startY, int endX, int endY, int steps) {
        int count = Math.Max(2, steps);
        if (!MoveMouseAbsolute(startX, startY)) { return false; }
        Thread.Sleep(80);
        if (!SendMouseInput(0, 0, MouseEventLeftDown)) { return false; }
        Thread.Sleep(120);
        for (int step = 1; step <= count; step++) {
            double t = step / (double)count;
            int x = (int)Math.Round(startX + (endX - startX) * t);
            int y = (int)Math.Round(startY + (endY - startY) * t);
            if (!MoveMouseAbsolute(x, y)) {
                SendMouseInput(0, 0, MouseEventLeftUp);
                return false;
            }
            Thread.Sleep(30);
        }
        Thread.Sleep(120);
        bool released = SendMouseInput(0, 0, MouseEventLeftUp);
        Thread.Sleep(200);
        return released;
    }

    public static int CountVisibleTopWindowsForProcess(uint processId) {
        int count = 0;
        EnumWindows((hWnd, lParam) => {
            if (!IsWindowVisible(hWnd)) { return true; }
            uint ownerPid = 0;
            GetWindowThreadProcessId(hWnd, out ownerPid);
            if (ownerPid != processId) { return true; }
            if (GetWindow(hWnd, GwOwner) != IntPtr.Zero) { return true; }
            WindowRect rect;
            if (!GetWindowRect(hWnd, out rect)) { return true; }
            if (rect.Right <= rect.Left || rect.Bottom <= rect.Top) { return true; }
            count++;
            return true;
        }, IntPtr.Zero);
        return count;
    }

    public static bool SendUnicodeText(string text) {
        if (string.IsNullOrEmpty(text)) {
            return true;
        }
        int size = Marshal.SizeOf(typeof(InputRecord));
        foreach (char ch in text) {
            InputRecord[] pair = new InputRecord[2];
            pair[0].Type = InputKeyboard;
            pair[0].Data.Keyboard.Scan = (ushort)ch;
            pair[0].Data.Keyboard.Flags = KeyEventUnicode;
            pair[1].Type = InputKeyboard;
            pair[1].Data.Keyboard.Scan = (ushort)ch;
            pair[1].Data.Keyboard.Flags = KeyEventUnicode | KeyEventKeyUp;
            if (SendInput(2, pair, size) != 2) {
                return false;
            }
            Thread.Sleep(5);
        }
        return true;
    }

    public static bool SendVirtualKey(ushort vk, bool ctrl, bool shift) {
        List<InputRecord> list = new List<InputRecord>();
        if (ctrl) { list.Add(MakeKeyRecord(VkControl, 0)); }
        if (shift) { list.Add(MakeKeyRecord(VkShift, 0)); }
        list.Add(MakeKeyRecord(vk, 0));
        list.Add(MakeKeyRecord(vk, KeyEventKeyUp));
        if (shift) { list.Add(MakeKeyRecord(VkShift, KeyEventKeyUp)); }
        if (ctrl) { list.Add(MakeKeyRecord(VkControl, KeyEventKeyUp)); }
        InputRecord[] arr = list.ToArray();
        int size = Marshal.SizeOf(typeof(InputRecord));
        return SendInput((uint)arr.Length, arr, size) == (uint)arr.Length;
    }

    private static InputRecord MakeKeyRecord(ushort vk, uint flags) {
        InputRecord rec = new InputRecord();
        rec.Type = InputKeyboard;
        rec.Data.Keyboard.Vk = vk;
        rec.Data.Keyboard.Flags = flags;
        return rec;
    }

    public static List<long> ListVisibleConsoleHandles() {
        List<long> handles = new List<long>();
        EnumWindows((hWnd, lParam) => {
            if (!IsWindowVisible(hWnd)) { return true; }
            string cls = GetControlClassName(hWnd);
            if (cls == ConsoleClassName || cls == TerminalClassName) {
                handles.Add(hWnd.ToInt64());
            }
            return true;
        }, IntPtr.Zero);
        return handles;
    }

    public static void InitializeConsoleWatcher() {
        StopConsoleWatcher();
        lock (WatcherLock) {
            WatcherBaseline.Clear();
            WatcherSightingsByHandle.Clear();
            WatcherSightingOrder.Clear();
            foreach (long h in ListVisibleConsoleHandles()) {
                WatcherBaseline.Add(h);
            }
            WatcherRunning = true;
        }
        WatcherThread = new Thread(RunConsoleWatcher);
        WatcherThread.IsBackground = true;
        WatcherThread.Start();
    }

    public static void StartConsoleWatcher() {
        if (WatcherRunning) {
            return;
        }
        InitializeConsoleWatcher();
    }

    public static void AddConsoleHandlesToBaseline(long[] handles) {
        if (handles == null || handles.Length == 0) {
            return;
        }
        lock (WatcherLock) {
            foreach (long h in handles) {
                WatcherBaseline.Add(h);
                WatcherSightingsByHandle.Remove(h);
            }
        }
    }

    public static void StopConsoleWatcher() {
        WatcherRunning = false;
        if (WatcherThread != null) {
            try { WatcherThread.Join(1000); } catch { }
            WatcherThread = null;
        }
    }

    public static string[] GetConsoleSightings() {
        lock (WatcherLock) {
            List<string> results = new List<string>();
            foreach (long h in WatcherSightingOrder) {
                string desc;
                if (WatcherSightingsByHandle.TryGetValue(h, out desc)) {
                    results.Add(desc);
                }
            }
            return results.ToArray();
        }
    }

    private static void RunConsoleWatcher() {
        while (WatcherRunning) {
            EnumWindows((hWnd, lParam) => {
                if (!IsWindowVisible(hWnd)) { return true; }
                string cls = GetControlClassName(hWnd);
                if (cls != ConsoleClassName && cls != TerminalClassName) { return true; }
                long key = hWnd.ToInt64();
                lock (WatcherLock) {
                    if (WatcherBaseline.Contains(key)) { return true; }
                    if (!WatcherSightingsByHandle.ContainsKey(key)) {
                        uint pid = 0;
                        GetWindowThreadProcessId(hWnd, out pid);
                        StringBuilder titleBuf = new StringBuilder(128);
                        GetWindowText(hWnd, titleBuf, titleBuf.Capacity);
                        string desc = "pid=" + pid + ";class=" + cls + ";title=" + titleBuf.ToString();
                        WatcherSightingsByHandle[key] = desc;
                        WatcherSightingOrder.Add(key);
                    }
                }
                return true;
            }, IntPtr.Zero);
            Thread.Sleep(25);
        }
    }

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
