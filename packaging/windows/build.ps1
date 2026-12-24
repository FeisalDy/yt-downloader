# builds target\windows-installer\yt-downloader-setup.exe: the app with yt-dlp, Deno and ffmpeg
# needs Rust and Inno Setup 6
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location "$PSScriptRoot\..\.."

# yt-dlp, Deno and their licences are the same versions as in the .deb
$dockerfile = Get-Content -Raw tests/Dockerfile
function Get-Pinned($pattern) {
    if ($dockerfile -notmatch $pattern) { throw "tests/Dockerfile has no $pattern" }
    $Matches[1]
}
$ytDlp = Get-Pinned 'ARG YT_DLP=(\S+)'
$deno = Get-Pinned 'ARG DENO=(\S+)'
$v8 = Get-Pinned 'ARG V8=(\S+)'
# one of the builds that BtbN keeps for two years
$ffmpegBuild = 'autobuild-2026-11-30-12-45'
$ffmpeg = 'n9.1-7-gb19b76de55'
$ffmpegCommit = 'b19b76de5528db185d0887a931957afbb16d3194'

$out = 'target\windows-installer'
$downloads = "$out\downloads"
$files = "$out\files"
if (Test-Path $files) { Remove-Item -Recurse $files }
New-Item -ItemType Directory -Force $downloads, "$files\licenses" | Out-Null

function Get-Checked($url, $name, $sha256) {
    $file = "$downloads\$name"
    if (-not (Test-Path $file)) { Invoke-WebRequest $url -OutFile $file -MaximumRetryCount 3 -RetryIntervalSec 5 }
    $actual = (Get-FileHash $file).Hash
    if ($actual -ne $sha256) {
        Remove-Item $file
        throw "$url has the checksum $actual"
    }
    $file
}
function Get-Licence($url, $name) {
    Get-Checked $url $name (Get-Pinned "([0-9a-f]{64})  /usr/local/share/licenses/$([regex]::Escape($name))")
}

$github = 'https://github.com'
$raw = 'https://raw.githubusercontent.com'
Copy-Item (Get-Checked "$github/yt-dlp/yt-dlp/releases/download/$ytDlp/yt-dlp.exe" 'yt-dlp.exe' `
    '4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6') $files
$zip = Get-Checked "$github/denoland/deno/releases/download/v$deno/deno-x86_64-pc-windows-msvc.zip" 'deno.zip' `
    'a450f28de01bcad49005eb4a1963883e871c19a0a1f642292882e5d079f3482d'
Expand-Archive $zip $files
$zip = Get-Checked "$github/BtbN/FFmpeg-Builds/releases/download/$ffmpegBuild/ffmpeg-$ffmpeg-win64-lgpl-shared-9.1.zip" 'ffmpeg.zip' `
    '6a8af335105d39a89a4314b03d913e5e2d37a54301ba3c88e9d4a02b04fdced7'
Expand-Archive -Force $zip "$downloads\ffmpeg"
$unpacked = Get-Item "$downloads\ffmpeg\ffmpeg-$ffmpeg-*"
Copy-Item "$unpacked\bin\*" $files -Exclude 'ffplay.exe'

$licenses = "$files\licenses"
Copy-Item "$unpacked\LICENSE.txt" "$licenses\ffmpeg.txt"
Copy-Item (Get-Checked "$raw/FFmpeg/FFmpeg/$ffmpegCommit/COPYING.GPLv3" 'gpl-3.txt' `
    '8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903') $licenses
Copy-Item (Get-Licence "$raw/yt-dlp/yt-dlp/$ytDlp/THIRD_PARTY_LICENSES.txt" 'yt-dlp-third-party.txt') $licenses
Copy-Item (Get-Licence "$raw/denoland/deno/v$deno/LICENSE.md" 'deno.md') $licenses
Copy-Item (Get-Licence "$raw/v8/v8/$v8/LICENSE" 'v8.txt') $licenses
(Get-Content -Raw packaging/windows/copyright.txt).Replace('@YT_DLP@', $ytDlp).Replace('@DENO@', $deno).
    Replace('@FFMPEG@', $ffmpeg).Replace('@FFMPEG_COMMIT@', $ffmpegCommit).Replace('@FFMPEG_BUILD@', $ffmpegBuild) |
    Set-Content "$licenses\copyright.txt"

cargo build --release --bin yt-downloader
Copy-Item target\release\yt-downloader.exe $files

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" /Q "/DVersion=$version" "/DFiles=$PWD\$files" "/DOutput=$PWD\$out" `
    packaging\windows\installer.iss
