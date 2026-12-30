Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Shot {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
  [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
  public struct RECT { public int Left, Top, Right, Bottom; }
  public const uint KEYUP = 2;
  public static void CtrlV() {
    keybd_event(0x11, 0, 0, UIntPtr.Zero);
    keybd_event(0x56, 0, 0, UIntPtr.Zero);
    keybd_event(0x56, 0, KEYUP, UIntPtr.Zero);
    keybd_event(0x11, 0, KEYUP, UIntPtr.Zero);
  }
}
"@

function Capture($hwnd, $path) {
  $r = New-Object Shot+RECT
  $null = [Shot]::GetWindowRect($hwnd, [ref]$r)
  $w = $r.Right - $r.Left
  $h = $r.Bottom - $r.Top
  $bmp = New-Object System.Drawing.Bitmap($w, $h)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.Left, $r.Top, 0, 0, (New-Object System.Drawing.Size($w, $h)))
  $g.Dispose()
  $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}

$exe = "$env:USERPROFILE\Desktop\MemForge"
$wt = Get-Process WindowsTerminal -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -match "memforge" } | Select-Object -First 1
if (-not $wt) { throw "MemForge terminal window not found" }
$hwnd = [IntPtr]$wt.MainWindowHandle

$null = [Shot]::SetForegroundWindow($hwnd)
Start-Sleep -Milliseconds 800
if ([Shot]::GetForegroundWindow() -ne $hwnd) { throw "focus failed" }

$ws = New-Object -ComObject WScript.Shell

# Leave the console input first: F-keys only switch screens when not editing.
$ws.SendKeys("{ESC}")
Start-Sleep -Milliseconds 400

# 1. Dashboard
$ws.SendKeys("{F1}")
Start-Sleep -Milliseconds 700
Capture $hwnd "$exe\preview-1-dashboard.png"
"1/3 dashboard"

# 2. Processes
$ws.SendKeys("{F2}")
Start-Sleep -Milliseconds 900
Capture $hwnd "$exe\preview-2-processes.png"
"2/3 processes"

# 3. Console: paste a Russian DSL command and run it
$ws.SendKeys("{F6}")
Start-Sleep -Milliseconds 700
# F6 switches to the Console screen; Enter focuses its input line.
$ws.SendKeys("{ENTER}")
Start-Sleep -Milliseconds 400
# Build the Cyrillic text from code points (the .ps1 is UTF-8 without BOM,
# so literal Cyrillic would be mangled by Windows PowerShell 5.1).
$cmd = -join ([char[]](0x43F,0x43E,0x43A,0x430,0x436,0x438,0x20,0x43F,0x440,0x43E,0x446,0x435,0x441,0x441,0x44B))
Set-Clipboard -Value $cmd
Start-Sleep -Milliseconds 300
[Shot]::CtrlV()
Start-Sleep -Milliseconds 600
$ws.SendKeys("{ENTER}")
Start-Sleep -Seconds 4
Capture $hwnd "$exe\preview-3-console.png"
"3/4 console"

# 4. Slash completion popup: blur the input, refocus it, paste "/"
$ws.SendKeys("{ESC}")
Start-Sleep -Milliseconds 400
$ws.SendKeys("{ENTER}")
Start-Sleep -Milliseconds 500
Set-Clipboard -Value "/"
Start-Sleep -Milliseconds 200
[Shot]::CtrlV()
Start-Sleep -Milliseconds 900
Capture $hwnd "$exe\preview-4-slash.png"
"4/4 slash popup"
