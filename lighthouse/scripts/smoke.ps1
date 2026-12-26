# Starts Lighthouse on a real Windows desktop, uses each tool, and takes pictures. For the build machine:
# it changes the wallpaper and the firewall, and puts both back.
$ErrorActionPreference = 'Continue'
$out = "$PWD\pictures"; New-Item -ItemType Directory -Force $out | Out-Null
$exe = "$PWD\target\x86_64-pc-windows-msvc\release\lighthouse.exe"
$env:LIGHTHOUSE_HOME = "$env:TEMP\lh"
$log = "$out\log.txt"
function Say($s) { "$(Get-Date -Format HH:mm:ss) $s" | Tee-Object -Append $log }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public class W {
  public struct R { public int l, t, r, b; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool SystemParametersInfo(int a, int b, StringBuilder s, int c);
  [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SystemParametersInfoW")] public static extern bool SetWall(int a, int b, string s, int c);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, int f, IntPtr e);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(int f, int x, int y, int d, IntPtr e);
}
'@
[W]::SetProcessDPIAware() | Out-Null
function Shot($name) {
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $p = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($p)
  try { $g.CopyFromScreen($b.X, $b.Y, 0, 0, $p.Size); $p.Save("$out\$name.png") } catch { Say "no picture: $_" }
}
function Wall { $s = New-Object System.Text.StringBuilder 520; [W]::SystemParametersInfo(0x73, 520, $s, 0) | Out-Null; $s.ToString() }
function Tell { & $exe @args; Start-Sleep -Milliseconds 1500 }
function Load($what) {
  $p = Get-Process lighthouse -ErrorAction SilentlyContinue | Sort-Object StartTime | Select-Object -First 1
  if (!$p) { Say "NOT RUNNING at $what"; return }
  $a = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 4; $p.Refresh()
  Say ("{0}: {1:n1} MB private, {2:n1} MB working set, {3:n1}% of a core, {4} handles" -f $what, ($p.PrivateMemorySize64/1MB), ($p.WorkingSet64/1MB), (($p.TotalProcessorTime.TotalMilliseconds-$a)/40), $p.HandleCount)
}
Say (Get-CimInstance Win32_OperatingSystem | ForEach-Object { "$($_.Caption) $($_.Version)" })
(New-Object -ComObject Shell.Application).MinimizeAll(); Start-Sleep 1
[W]::SetWall(20, 0, "C:\Windows\Web\Wallpaper\Windows\img0.jpg", 3) | Out-Null; Start-Sleep 2
foreach ($n in 'AppsUseLightTheme','SystemUsesLightTheme') { Set-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize $n 0 -Type DWord }
$before = Wall; Say "wallpaper before: $before"

& $exe --shot all "$out\made-up" 1 | Out-Null; Start-Sleep 25
New-Item -ItemType Directory -Force $env:LIGHTHOUSE_HOME | Out-Null
"[town]`nname = `"Berlin`"`nregion = `"Germany`"`nlat = 52.52`nlon = 13.41`n" | Set-Content "$env:LIGHTHOUSE_HOME\widgets.toml"
Start-Process $exe -ArgumentList '--tray'; Start-Sleep 4; Load 'in the tray'
Start-Job { 1..40 | ForEach-Object { try { Invoke-WebRequest https://github.com -UseBasicParsing | Out-Null } catch {}; Start-Sleep 1 } } | Out-Null
Tell net exact; Start-Sleep 12; Shot 'net-exact'; Load 'network page'
foreach ($m in 'find','widgets','share','walls','settings') { Tell $m; Start-Sleep 1; Shot "page-$m" }
function Click($x, $y) { [W]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 300; [W]::mouse_event(2,0,0,0,0); Start-Sleep -Milliseconds 80; [W]::mouse_event(4,0,0,0,0); Start-Sleep 3 }
Tell share; Click 457 448; Click 950 138; Shot 'share-on'
$id = (Get-Process lighthouse | Sort-Object StartTime | Select-Object -First 1).Id
Say "listening: udp $((Get-NetUDPEndpoint -OwningProcess $id -ErrorAction SilentlyContinue | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" }) -join ' ') tcp $((Get-NetTCPConnection -OwningProcess $id -State Listen -ErrorAction SilentlyContinue | ForEach-Object { "$($_.LocalAddress):$($_.LocalPort)" }) -join ' ')"
Load 'sharing on'
# Can another computer reach the phone page? A container stands in for the phone; its way in goes through the firewall.
Set-NetFirewallProfile -All -Enabled True -DefaultInboundAction Block -NotifyOnListen False
New-NetFirewallRule -DisplayName 'lighthouse.exe' -Direction Inbound -Action Block -Program $exe -Profile Any | Out-Null
$to = Get-NetTCPConnection -OwningProcess $id -State Listen -ErrorAction SilentlyContinue | Where-Object LocalAddress -ne '127.0.0.1' | Select-Object -First 1
$image = 'mcr.microsoft.com/windows/nanoserver:ltsc2025'
docker pull -q $image 2>&1 | Out-Null
function Reach($what) { $r = docker run --rm $image curl.exe -s -m 8 -o NUL -w '%{http_code}' "http://$($to.LocalAddress):$($to.LocalPort)/" 2>&1; Say "phone page from outside, ${what}: $r" }
function Rules { ((Get-NetFirewallApplicationFilter -Program $exe -ErrorAction SilentlyContinue | Get-NetFirewallRule | ForEach-Object { "$($_.DisplayName) $($_.Direction) $($_.Action)" }) -join '; ') }
Start-Sleep 5; Shot 'share-shut'; Reach 'blocked'
& $exe --share-helper allow | Out-Null; Start-Sleep 6; Say "share rules: $(Rules)"; Shot 'share-allowed'; Reach 'allowed'
& $exe --share-helper forget | Out-Null; Start-Sleep 3; Say "share rules after: $(Rules)"
Tell widgets add todo
$p = Get-Process lighthouse | Sort-Object StartTime | Select-Object -First 1; $p.CloseMainWindow() | Out-Null; Start-Sleep 1
$r = New-Object W+R; [W]::GetWindowRect([W]::FindWindow([NullString]::Value, 'Lighthouse widget'), [ref]$r) | Out-Null; Say "checklist at $($r.l) $($r.t) $($r.r) $($r.b)"
Click ($r.l + 80) ($r.t + 42)
foreach ($k in 'milk', '{ENTER}', 'call the garage', '{ENTER}', 'bread', '{ESC}') { [System.Windows.Forms.SendKeys]::SendWait($k); Start-Sleep -Milliseconds 400 }
# A tap is much quicker than a click.
[W]::SetCursorPos($r.l + 80, $r.t + 135) | Out-Null; Start-Sleep -Milliseconds 300; [W]::mouse_event(2,0,0,0,0); [W]::mouse_event(4,0,0,0,0); Start-Sleep 1
[System.Windows.Forms.SendKeys]::SendWait('eggs'); Start-Sleep 1; Shot 'checklist-tap'
Click ($r.l + 23) ($r.t + 42); Shot 'checklist'
Say ("checklist kept: " + ((Select-String -Path "$env:LIGHTHOUSE_HOME\widgets.toml" -Pattern '^(text|done) = ' | ForEach-Object { $_.Line }) -join ', '))
Tell widgets; Tell widgets add clock; Tell widgets add system; Tell widgets add calendar; Tell widgets add weather
$p = Get-Process lighthouse | Sort-Object StartTime | Select-Object -First 1
$p.CloseMainWindow() | Out-Null; Start-Sleep 2; Shot 'desktop-widgets'; Load 'five widgets'
# Alt+Space
[W]::keybd_event(0x12,0,0,0); [W]::keybd_event(0x20,0,0,0); [W]::keybd_event(0x20,0,2,0); [W]::keybd_event(0x12,0,2,0); Start-Sleep 1
Shot 'launcher'
[System.Windows.Forms.SendKeys]::SendWait('note'); Start-Sleep 2; Shot 'launcher-note'
[System.Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep 1; [System.Windows.Forms.SendKeys]::SendWait('12*7'); Start-Sleep 1; Shot 'launcher-sum'
[System.Windows.Forms.SendKeys]::SendWait('{ESC}'); [System.Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep 1; Load 'launcher closed'
Tell walls use lighthouse; Start-Sleep 6; Shot 'wallpaper'; Say "wallpaper during: $(Wall)"; Load 'wallpaper runs'
Start-Process notepad -WindowStyle Maximized; Start-Sleep 4; Load 'wallpaper covered'; Stop-Process -Name notepad -ErrorAction SilentlyContinue
Tell walls use "$PWD\scripts\clip.mp4"; Start-Sleep 5; Shot 'video-1'; Start-Sleep 3; Shot 'video-2'; Load 'video runs'
Tell walls off; Start-Sleep 3; Shot 'wallpaper-off'; $after = Wall; Say "wallpaper after: $after, the same: $($after -eq $before)"
& $exe --net-helper block C:\Windows\System32\curl.exe | Out-Null; Start-Sleep 4
Say ("rules: " + ((Get-NetFirewallRule -DisplayName 'Lighthouse*' -ErrorAction SilentlyContinue | ForEach-Object { "$($_.DisplayName) $($_.Direction) $($_.Action) $($_.Enabled)" }) -join '; '))
curl.exe -s -m 5 https://github.com -o NUL; Say "curl while blocked: exit $LASTEXITCODE"
& $exe --net-helper unblock C:\Windows\System32\curl.exe | Out-Null; Start-Sleep 4
Say "rules left: $(@(Get-NetFirewallRule -DisplayName 'Lighthouse*' -ErrorAction SilentlyContinue).Count)"
curl.exe -s -m 10 https://github.com -o NUL; Say "curl after: exit $LASTEXITCODE"
Load 'at the end'
& $exe --quit; Start-Sleep 5
Say "still running: $(@(Get-Process lighthouse -ErrorAction SilentlyContinue).Count)"
Say "counting sessions left: $((logman query -ets | Select-String -Pattern 'Lighthouse').Count)"
if (Test-Path "$env:LIGHTHOUSE_HOME\crash.txt") { Copy-Item "$env:LIGHTHOUSE_HOME\crash.txt" $out; Say 'CRASHED'; Get-Content "$out\crash.txt" -TotalCount 6 }
Get-ChildItem $env:LIGHTHOUSE_HOME -Recurse -File | ForEach-Object { "$($_.Length) $($_.FullName)" } | Out-File "$out\files.txt"
Copy-Item $exe $out
Say "sha256 $((Get-FileHash $exe).Hash)"
exit 0
