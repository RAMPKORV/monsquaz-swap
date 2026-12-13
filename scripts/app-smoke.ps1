# Installed-app smoke on Windows: drive the built Tauri app (not the demo, not
# mocks) with tauri-driver and the Edge WebDriver that matches the installed
# WebView2 runtime, from empty data folders. The steps are in
# scripts/app-smoke.mjs, the same file the Linux smoke runs: first launch
# guidance, no opaque id, every view, the sidebar after a scroll, an existing
# event on the setup page, and a restart. The native-dialog step is skipped on
# Windows and says so. See scripts/app-smoke.sh for the Linux run.
#
# Requirements:
#   - the app binary: pnpm tauri build --debug --no-bundle
#   - node on PATH
#   - tauri-driver 2.1.0: cargo install tauri-driver --version 2.1.0 --locked
#   - msedgedriver: this script downloads it for the installed WebView2 version
#
# Usage: pwsh scripts/app-smoke.ps1 [app-binary] [screenshot-dir]
[CmdletBinding()]
param(
    [string]$App = "target/debug/monsquaz-swap.exe",
    [string]$OutDir = "target/app-smoke"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

function Fail([string]$Message) {
    Write-Host $Message -ForegroundColor Red
    exit 1
}

if (-not (Test-Path -LiteralPath $App -PathType Leaf)) {
    Fail "The app binary $App does not exist. Run: pnpm tauri build --debug --no-bundle"
}
$AppPath = (Resolve-Path -LiteralPath $App).Path
$OutPath = Join-Path $Root $OutDir

foreach ($tool in @("node", "cargo", "tauri-driver")) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        Fail "$tool is required. See the header of scripts/app-smoke.ps1."
    }
}
# tauri-driver 2.1.0 has no --version flag: it exits with "unused arguments
# left: [--version]". Ask cargo when it knows, and otherwise accept the
# installed executable, because CI restores it from a cache that holds only the
# binary.
$tauriDriverVersion = ""
$installList = (& cargo install --list 2>&1) -join "`n"
if ($installList -match '(?m)^tauri-driver v([^\s:]+)') {
    $tauriDriverVersion = $Matches[1]
}
if ($tauriDriverVersion -and $tauriDriverVersion -ne "2.1.0") {
    Fail ("tauri-driver 2.1.0 is required (found: $tauriDriverVersion): " +
        "cargo install tauri-driver --version 2.1.0 --locked")
}
if (-not $tauriDriverVersion) {
    Write-Host ("tauri-driver version is not listed by cargo (cached binary); " +
        "using the installed executable.")
}

# The installed WebView2 runtime, then the installed Edge browser. msedgedriver
# must match the runtime's version.
function Get-WebView2Version {
    $keys = @(
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        "HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
    )
    foreach ($key in $keys) {
        $value = (Get-ItemProperty -Path $key -Name pv -ErrorAction SilentlyContinue).pv
        if ($value -and $value -match '^\d+\.\d+\.\d+\.\d+$') {
            return $value
        }
    }
    $edge = "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
    if (Test-Path -LiteralPath $edge) {
        $version = (Get-Item -LiteralPath $edge).VersionInfo.ProductVersion
        if ($version -match '^(\d+\.\d+\.\d+\.\d+)') {
            return $Matches[1]
        }
    }
    return ""
}

$sources = @(
    "https://msedgedriver.microsoft.com",
    "https://msedgedriver.azureedge.net"
)
$driverDir = Join-Path $Root "target/msedgedriver"
$driverExe = Join-Path $driverDir "msedgedriver.exe"
$zip = Join-Path $driverDir "edgedriver_win64.zip"
New-Item -ItemType Directory -Force -Path $driverDir | Out-Null

$candidates = @()
$webview = Get-WebView2Version
if ($webview) { $candidates += $webview }
$edgeVersion = ""
$edgePath = "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
if (Test-Path -LiteralPath $edgePath) {
    $edgeVersion = (Get-Item -LiteralPath $edgePath).VersionInfo.ProductVersion
}
if ($edgeVersion -and $edgeVersion -match '^(\d+\.\d+\.\d+\.\d+)') {
    $candidates += $Matches[1]
}
$candidates = $candidates | Select-Object -Unique
$candidates += "LATEST_STABLE"

$tried = @()
$downloaded = $false
foreach ($candidate in $candidates) {
    foreach ($source in $sources) {
        $version = $candidate
        if ($candidate -eq "LATEST_STABLE") {
            $stable = Join-Path $driverDir "LATEST_STABLE"
            try {
                Invoke-WebRequest -Uri "$source/LATEST_STABLE" -OutFile $stable -UseBasicParsing -TimeoutSec 60
                $version = (Get-Content -Raw -LiteralPath $stable).Trim()
            } catch {
                $tried += "$source/LATEST_STABLE"
                continue
            }
            if (-not ($version -match '^\d+\.\d+\.\d+\.\d+$')) {
                $tried += "$source/LATEST_STABLE (returned '$version')"
                continue
            }
        }
        $url = "$source/$version/edgedriver_win64.zip"
        $tried += $url
        try {
            Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing -TimeoutSec 180
            Expand-Archive -LiteralPath $zip -DestinationPath $driverDir -Force
        } catch {
            continue
        }
        if (Test-Path -LiteralPath $driverExe -PathType Leaf) {
            Write-Host "msedgedriver downloaded for $version from $source"
            $downloaded = $true
            break
        }
    }
    if ($downloaded) { break }
}
if (-not $downloaded) {
    Fail ("Could not download msedgedriver for WebView2 version " +
        "$(if ($webview) { $webview } else { '(not found)' }).`n" +
        "Tried:`n  " + ($tried -join "`n  ") +
        "`nIf WebView2 is missing, install the Evergreen runtime first.")
}

$driverVersion = & $driverExe --version 2>&1
if ($LASTEXITCODE -ne 0) {
    Fail "msedgedriver does not run ($driverExe): $driverVersion"
}
Write-Host "msedgedriver: $driverVersion"

# A true first launch: empty data and cache, and no stored bot token. The app
# keeps its data under %APPDATA% and its cache under %LOCALAPPDATA%.
Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $OutPath
$data = Join-Path $OutPath "data/roaming"
$local = Join-Path $OutPath "data/local"
$screens = Join-Path $OutPath "screens"
New-Item -ItemType Directory -Force -Path $data, $local, $screens | Out-Null
$env:APPDATA = $data
$env:LOCALAPPDATA = $local

# The app resolves openmpt123.exe next to its binary first (D-091). Stage the
# sidecar for this smoke, as the installer does. A missing copy is also a valid
# run: the smoke then asserts the reported degradation.
$sidecar = Join-Path (Split-Path -Parent $AppPath) "openmpt123.exe"
if (-not (Test-Path -LiteralPath $sidecar -PathType Leaf)) {
    $built = "src-tauri/binaries/openmpt123-x86_64-pc-windows-msvc.exe"
    if (Test-Path -LiteralPath $built -PathType Leaf) {
        Copy-Item -LiteralPath $built -Destination $sidecar
    } elseif (Get-Command openmpt123 -ErrorAction SilentlyContinue) {
        Copy-Item -LiteralPath (Get-Command openmpt123).Source -Destination $sidecar
    }
}
$env:MSW_SMOKE_SIDECAR = if (Test-Path -LiteralPath $sidecar -PathType Leaf) { "1" } else { "0" }
# The smoke binary must not add a sign-in item on the machine that runs it.
$env:MSW_NO_AUTOSTART = "1"

$log = Join-Path $OutPath "driver.log"
$err = Join-Path $OutPath "driver.err"
$tauriDriver = (Get-Command tauri-driver).Source
$driver = Start-Process -FilePath $tauriDriver `
    -ArgumentList "--native-driver `"$driverExe`"" `
    -RedirectStandardOutput $log -RedirectStandardError $err `
    -NoNewWindow -PassThru
$code = 1
try {
    $ready = $false
    for ($attempt = 0; $attempt -lt 100; $attempt++) {
        try {
            Invoke-WebRequest -Uri "http://127.0.0.1:4444/status" -UseBasicParsing -TimeoutSec 2 | Out-Null
            $ready = $true
            break
        } catch {
            Start-Sleep -Milliseconds 200
        }
    }
    if (-not $ready) {
        Write-Host "driver log:"
        Get-Content -ErrorAction SilentlyContinue $log, $err | Write-Host
        throw "tauri-driver did not accept a session on port 4444"
    }
    & node scripts/app-smoke.mjs $AppPath $screens
    $code = $LASTEXITCODE
} finally {
    if ($driver -and -not $driver.HasExited) {
        Stop-Process -Id $driver.Id -Force -ErrorAction SilentlyContinue
    }
}
exit $code
