# installs, upgrades, uses and uninstalls the app, after packaging\windows\build.ps1
# changes the settings of the user it runs as, so it is only meant for a machine of GitHub
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot\..\.."
if (-not $env:CI) { throw 'this would replace your own YT Downloader' }

$out = "$PWD\target\windows-installer"
$app = "$env:LOCALAPPDATA\Programs\YT Downloader"
$data = "$env:LOCALAPPDATA\yt-downloader"
$videos = "$HOME\Downloads\YT Downloader"
$startup = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Startup\YT Downloader.lnk"
$menu = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\YT Downloader.lnk"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$failures = 0
$starts = 0

function Check($name, [scriptblock]$test) {
    try { $passed = & $test; $why = '' } catch { $passed = $false; $why = $_ }
    if (-not $passed) {
        $root = [Windows.Automation.AutomationElement]::RootElement
        $windows = $root.FindAll('Children', [Windows.Automation.Condition]::TrueCondition)
        $why = "$why  windows: $(($windows | ForEach-Object { "$($_.Current.ClassName) '$($_.Current.Name)'" }) -join ', ')"
    }
    if ($passed) { Write-Host "PASS  $name" } else { Write-Host "FAIL  $name  $why"; $script:failures++ }
}
function Eventually($seconds, [scriptblock]$test) {
    $end = (Get-Date).AddSeconds($seconds)
    do { if (& $test) { return $true }; Start-Sleep -Milliseconds 300 } while ((Get-Date) -lt $end)
    $false
}
function Install($setup) {
    $process = Start-Process $setup '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$out\install.log" -PassThru
    if (-not $process.WaitForExit(180000)) { $process.Kill(); throw 'the installer hangs' }
    if ($process.ExitCode) { Get-Content "$out\install.log" -Tail 30 | Out-Host }
    $process.ExitCode -eq 0
}
function Start-App {
    $script:starts++
    Start-Process "$app\yt-downloader.exe" -RedirectStandardError "$out\app-$starts.log"
}
function Installed-Version {
    (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' |
        Where-Object DisplayName -like 'YT Downloader*').DisplayVersion
}
function Running($name = 'yt-downloader') {
    @(Get-Process $name -ErrorAction Ignore | Where-Object { $_.Path -like "$env:LOCALAPPDATA\*" }).Count -gt 0
}

Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Win {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string type, string title);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
}
'@
$tray = { [Win]::FindWindow('yt-downloader-tray', [NullString]::Value) }
# the message the taskbar sends when the icon is clicked
function Click-Tray($event) { [Win]::PostMessage((& $tray), 0x8000, 0, 0x10000 + $event) | Out-Null }
$leftClick = 0x400
$rightClick = 0x7b
function Window-Shown { [Win]::FindWindow([NullString]::Value, 'YT Downloader') -ne 0 }
# presses something with this name in any window, also in menus and notifications
function Press($name) {
    $named = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, $name)
    $invoke = [Windows.Automation.InvokePattern]::Pattern
    # an item that opens another menu
    $expand = [Windows.Automation.ExpandCollapsePattern]::Pattern
    $root = [Windows.Automation.AutomationElement]::RootElement
    foreach ($window in $root.FindAll('Children', [Windows.Automation.Condition]::TrueCondition)) {
        foreach ($found in $window.FindAll('Subtree', $named)) {
            $patterns = $found.GetSupportedPatterns()
            if ($expand -in $patterns) { $found.GetCurrentPattern($expand).Expand(); return $true }
            if ($invoke -in $patterns) { $found.GetCurrentPattern($invoke).Invoke(); return $true }
        }
    }
    $false
}
# only the older PowerShell can use this part of Windows
function Notifications {
    powershell.exe -NoProfile -Command {
        [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
        [Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory('FeisalDy.YTDownloader') |
            ForEach-Object { $_.Content.GetXml() }
    }
}
function In-History($text) { (Get-Content -Raw "$data\history.json" -ErrorAction Ignore) -like "*$text*" }

& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" /Q /DQuick /DVersion=0.0.1 "/DFiles=$out\files" "/DOutput=$out\old" `
    packaging\windows\installer.iss
Check 'an older version installs' { Install "$out\old\yt-downloader-setup.exe" }
if ($failures) { exit 1 }

New-Item -ItemType Directory -Force $data, $videos | Out-Null
# notifications can be off on a server
$settings = 'HKCU:\Software\Microsoft\Windows\CurrentVersion'
foreach ($key in "$settings\PushNotifications", "$settings\Notifications\Settings") {
    if (-not (Test-Path $key)) { New-Item -Force $key | Out-Null }
}
Set-ItemProperty "$settings\PushNotifications" ToastEnabled 1
Set-ItemProperty "$settings\Notifications\Settings" NOC_GLOBAL_SETTING_TOASTS_ENABLED 1
'video' | Set-Content "$videos\kept.mp4"
'{"notify_finished": false}' | Set-Content "$data\settings.json"
ConvertTo-Json -AsArray @{
    video_id = 'AAAAAAAAAAA'; title = 'From before'; file = "$videos\kept.mp4"; quality = '720p'
} | Set-Content "$data\history.json"
Start-App
Check 'the older version runs' { Eventually 20 { (& $tray) -ne 0 } }

Check 'it upgrades while the app runs' { Install "$out\yt-downloader-setup.exe" }
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
Check 'the new version is installed' { (Installed-Version) -eq $version }
Check 'upgrading closes the app' { -not (Running) }
Check 'it is in the start menu' { Test-Path $menu }

$path = $env:PATH
$env:PATH = "$env:SystemRoot\System32"
Check 'yt-dlp runs' { & "$app\yt-dlp.exe" --version; $LASTEXITCODE -eq 0 }
Check 'Deno runs' { & "$app\deno.exe" --version; $LASTEXITCODE -eq 0 }
Check 'ffprobe runs' { & "$app\ffprobe.exe" -v error -version; $LASTEXITCODE -eq 0 }
$encoders = & "$app\ffmpeg.exe" -v error -encoders
$decoders = & "$app\ffmpeg.exe" -v error -decoders
foreach ($codec in 'aac', 'png', 'mjpeg') { Check "ffmpeg writes $codec" { $encoders -match " $codec " } }
foreach ($codec in 'webp', 'opus', 'aac') { Check "ffmpeg reads $codec" { $decoders -match " $codec " } }
# the title is made up, so this needs no internet
$title = 'Who? A/B: "x" <1|2> *\ 日本語'
$info = "$out\info.json"
@{ id = 'x'; title = $title; ext = 'mp4'; url = 'http://localhost/x.mp4'; extractor = 'x'; extractor_key = 'X'
    webpage_url = 'http://localhost' } | ConvertTo-Json | Set-Content $info
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Check 'yt-dlp makes a title with reserved characters a valid name' {
    $name = & "$app\yt-dlp.exe" --ignore-config --encoding utf-8 --load-info-json $info --print filename -o '_%(title).200B.%(ext)s'
    New-Item "$out\$name" -Force | Out-Null
    $name -like '_Who*日本語.mp4' -and (Test-Path -LiteralPath "$out\$name")
}
$env:PATH = $path
Check 'the app needs no Visual C++ package' {
    [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$app\yt-downloader.exe")) -notmatch 'VCRUNTIME140'
}
foreach ($file in 'copyright.txt', 'deno.md', 'ffmpeg.txt', 'gpl-3.txt', 'v8.txt', 'yt-dlp-third-party.txt') {
    Check "the licence $file is there" { Test-Path "$app\licenses\$file" }
}

'https://youtu.be/BBBBBBBBBBB' | Set-Clipboard
Start-App
Check 'the app runs' { Eventually 20 { (& $tray) -ne 0 } }
Start-Sleep 3
Check 'it starts without a window' { -not (Window-Shown) }
Check 'a link copied before it started is ignored' { -not (In-History 'BBBBBBBBBBB') }
Start-Process "$app\yt-downloader.exe" -Wait
Check 'opening it again shows the window' { Eventually 20 { Window-Shown } }
Check 'opening it again does not start a second one' { @(Get-Process yt-downloader).Count -eq 1 }
# it is there a moment before the app can close it
Start-Sleep 2
[Win]::PostMessage([Win]::FindWindow([NullString]::Value, 'YT Downloader'), 0x10, 0, 0) | Out-Null
Check 'the window closes' { Eventually 10 { -not (Window-Shown) } }
Check 'it keeps running without the window' { Start-Sleep 1; Running }
Click-Tray $leftClick
Check 'clicking the tray icon shows the window' { Eventually 20 { Window-Shown } }

'https://youtu.be/AAAAAAAAAAA' | Set-Clipboard
Check 'a video at another quality is offered in a notification' {
    Eventually 20 { (Notifications) -like '*From before*Download again*' }
}
Check 'its button can be pressed' { Eventually 10 { Press 'Download again' } }
Check 'pressing it starts the Download' { Eventually 20 { (Select-String -Path "$data\history.json" -Pattern AAAAAAAAAAA -AllMatches).Matches.Count -gt 1 } }
'https://youtu.be/jNQXAC9IVRw' | Set-Clipboard
Check 'a copied Video Link becomes a Download' { Eventually 20 { In-History 'jNQXAC9IVRw' } }

Click-Tray $rightClick
Check 'the tray menu can pause' { (Eventually 10 { Press 'Pause' }) -and (Eventually 10 { Press 'Until resumed' }) }
Check 'pausing is remembered for the next start' { Eventually 10 { Test-Path "$data\paused" } }
'https://youtu.be/CCCCCCCCCCC' | Set-Clipboard
Start-Sleep 3
Check 'a link copied while Paused is ignored' { -not (In-History 'CCCCCCCCCCC') }
Click-Tray $rightClick
Check 'the tray menu can resume' { (Eventually 10 { Press 'Resume' }) -and (Eventually 10 { -not (Test-Path "$data\paused") }) }

Check 'a Download runs yt-dlp' { Eventually 40 { Running 'yt-dlp' } }
Click-Tray $rightClick
Check 'the tray menu can quit' { (Eventually 10 { Press 'Quit' }) -and (Eventually 10 { -not (Running) }) }
Check 'quitting stops yt-dlp, Deno and ffmpeg' {
    Eventually 5 { -not (Running 'yt-dlp') -and -not (Running 'deno') -and -not (Running 'ffmpeg') }
}
Check 'the app sets its own temporary folder for yt-dlp' { Test-Path "$env:TEMP\yt-downloader" }
Check 'quitting closes its notifications' { -not (Notifications) }
Check 'upgrading keeps the history' { In-History 'From before' }
Check 'upgrading keeps the settings' { (Get-Content -Raw "$data\settings.json") -match '"notify_finished": false' }

# as the app does when it is set to start with the computer
Copy-Item $menu $startup
Start-App
Check 'it runs again' { Eventually 20 { (& $tray) -ne 0 } }
Start-Process "$app\unins000.exe" '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
# the uninstaller continues in a copy of itself
Check 'uninstalling removes the app, also while it runs' { Eventually 60 { -not (Test-Path $app) } }
Check 'uninstalling closes the app' { -not (Running) }
Check 'it no longer starts with the computer' { -not (Test-Path $startup) }
Check 'it is no longer in the start menu' { -not (Test-Path $menu) }
Check 'uninstalling keeps downloaded files' { Test-Path "$videos\kept.mp4" }
Check 'uninstalling keeps the settings and history' { (Test-Path "$data\settings.json") -and (In-History 'From before') }

if ($failures) {
    Get-ChildItem "$out\app-*.log" | ForEach-Object { Write-Host "== $($_.Name)"; Get-Content $_ | Out-Host }
    Get-Content "$data\history.json" -ErrorAction Ignore | Out-Host
}
Write-Host "RESULT $(if ($failures) { 'FAILED' } else { 'PASSED' }) ($failures failures)"
exit $failures
