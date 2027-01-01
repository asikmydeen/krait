# Saanru installer for Windows (PowerShell 5.1+ or PowerShell 7+).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://raw.githubusercontent.com/asikmydeen/saanru/main/install.ps1 | iex"
#
# Or from a checkout:
#   powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1
#
# Downloads the prebuilt saanru.exe for this machine from GitHub Releases into
# %LOCALAPPDATA%\saanru\bin (override with -Dir or SAANRU_INSTALL_DIR), adds
# that directory to the user PATH, and verifies the download's SHA-256.
# If no prebuilt binary is available (or -FromSource is given) it builds the
# compiler with cargo instead.
#
# Parameters:
#   -Version <x.y.z>    release version to install (default: latest)
#   -Dir <path>         install directory (default: $env:SAANRU_INSTALL_DIR or %LOCALAPPDATA%\saanru\bin)
#   -FromSource         build with cargo instead of downloading a binary
#   -SourceDir <path>   build from this checkout (implies -FromSource)
#   -BaseUrl <url>      download release assets from this URL instead of GitHub
#   -Target <name>      override the detected platform (windows-x64, windows-arm64) or a Rust target triple
#   -NoModifyPath       do not add the install directory to the user PATH
#   -Help                 show this help
[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$Dir = "",
    [string]$Target = "",
    [string]$BaseUrl = "",
    [switch]$FromSource,
    [string]$SourceDir = "",
    [switch]$NoModifyPath,
    [switch]$Help
)

$ErrorActionPreference = "Stop"

function Show-Usage {
    @"
Saanru installer for Windows

usage: install.ps1 [options]

  -Version <x.y.z>    release version to install (default: latest)
  -Dir <path>         install directory (default: `$env:SAANRU_INSTALL_DIR or %LOCALAPPDATA%\saanru\bin)
  -FromSource         build with cargo instead of downloading a binary
  -SourceDir <path>   build from this checkout (implies -FromSource)
  -BaseUrl <url>      download release assets from this URL instead of GitHub
  -Target <name>      override the detected platform (windows-x64, windows-arm64) or a Rust target triple
  -NoModifyPath       do not add the install directory to the user PATH
  -Help                 show this help

Examples:
  powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://raw.githubusercontent.com/asikmydeen/saanru/main/install.ps1 | iex"
  powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1 -Dir C:\Tools\saanru\bin
  powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1 -FromSource
"@
}

if ($Help) {
    Show-Usage
    exit 0
}

$Repo = if ($env:SAANRU_REPO) { $env:SAANRU_REPO } else { "asikmydeen/saanru" }
$RepoUrl = if ($env:SAANRU_REPO_URL) { $env:SAANRU_REPO_URL } else { "https://github.com/$Repo" }
if (-not $BaseUrl -and $env:SAANRU_BASE_URL) { $BaseUrl = $env:SAANRU_BASE_URL }
if (-not $Version -and $env:SAANRU_VERSION) { $Version = $env:SAANRU_VERSION }
if ($Version) { $Version = $Version.TrimStart("v") }
if ($Version -eq "latest") { $Version = "" }
if (-not $SourceDir -and $env:SAANRU_SOURCE_DIR) { $SourceDir = $env:SAANRU_SOURCE_DIR }
if ($SourceDir) { $FromSource = $true }
if (-not $Dir -and $env:SAANRU_INSTALL_DIR) { $Dir = $env:SAANRU_INSTALL_DIR }
if (-not $Dir) {
    if ($env:LOCALAPPDATA) {
        $Dir = Join-Path (Join-Path $env:LOCALAPPDATA "saanru") "bin"
    } elseif ($env:HOME) {
        $Dir = Join-Path (Join-Path $env:HOME ".local") "bin"
    } else {
        $Dir = Join-Path (Get-Location) "saanru-bin"
    }
}

if (-not $Target) {
    $arch = $env:PROCESSOR_ARCHITECTURE
    if (-not $arch) {
        $arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    }
    switch ($arch.ToUpperInvariant()) {
        "AMD64" { $Target = "x86_64-pc-windows-msvc" }
        "X64" { $Target = "x86_64-pc-windows-msvc" }
        "ARM64" { $Target = "aarch64-pc-windows-msvc" }
        default { throw "saanru install: unsupported architecture '$arch' (supported: x64, arm64)" }
    }
}

switch ($Target) {
    "x86_64-pc-windows-msvc" { $Asset = "saanru-windows-x64" }
    "aarch64-pc-windows-msvc" { $Asset = "saanru-windows-arm64" }
    "windows-x64" { $Asset = "saanru-windows-x64" }
    "windows-arm64" { $Asset = "saanru-windows-arm64" }
    default { throw "saanru install: unsupported target '$Target' (supported: x86_64-pc-windows-msvc, aarch64-pc-windows-msvc, windows-x64, windows-arm64)" }
}

$work = Join-Path ([System.IO.Path]::GetTempPath()) ("saanru-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $work | Out-Null

function Get-SaanruFile {
    param([string]$Url, [string]$OutFile)
    try {
        if ($PSVersionTable.PSVersion.Major -lt 6) {
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        }
        Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $OutFile -ErrorAction Stop
        return $true
    } catch {
        return $false
    }
}

function Test-SaanruChecksum {
    param([string]$File, [string]$SumsFile, [string]$Name)
    if (-not $SumsFile -or -not (Test-Path -LiteralPath $SumsFile)) {
        Write-Host "saanru install: warning: SHA256SUMS not available; skipping checksum verification"
        return
    }
    $expected = $null
    foreach ($line in Get-Content -LiteralPath $SumsFile) {
        $parts = $line.Trim() -split "\s+"
        if ($parts.Count -ge 2) {
            $fname = $parts[1].TrimStart("*")
            if ($fname -eq $Name) {
                $expected = $parts[0].ToLowerInvariant()
                break
            }
        }
    }
    if (-not $expected) {
        Write-Host "saanru install: warning: $Name not listed in SHA256SUMS; skipping checksum verification"
        return
    }
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $File).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
        throw "saanru install: checksum mismatch for $Name (expected $expected, got $actual)"
    }
    Write-Host "==> Checksum verified ($Name)"
}

function Install-SaanruBinary {
    param([string]$SourcePath)
    if (-not (Test-Path -LiteralPath $SourcePath)) {
        throw "saanru install: no saanru binary was produced"
    }
    $installPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Dir)
    New-Item -ItemType Directory -Force -Path $installPath | Out-Null
    $dest = Join-Path $installPath "saanru.exe"
    $staged = Join-Path $installPath (".saanru-install-" + [System.Guid]::NewGuid().ToString("N") + ".exe")
    try {
        Copy-Item -LiteralPath $SourcePath -Destination $staged
        try {
            $ver = & $staged version
        } catch {
            throw "saanru install: cannot run the staged compiler for ${Target}: $($_.Exception.Message)"
        }
        if ($LASTEXITCODE -ne 0) {
            throw "saanru install: cannot run the staged compiler for $Target"
        }
        if ($ver -cnotmatch '^saanru .+') {
            throw "saanru install: the staged compiler for $Target did not report a Saanru version"
        }
        if ([IO.File]::Exists($dest)) {
            [IO.File]::Replace($staged, $dest, [NullString]::Value)
        } else {
            [IO.File]::Move($staged, $dest)
        }
    } finally {
        if (Test-Path -LiteralPath $staged) {
            Remove-Item -LiteralPath $staged -Force -ErrorAction SilentlyContinue
        }
    }
    Write-Host "==> Installed $ver to $dest"
}

function Add-DirToUserPath {
    param([string]$Directory)
    if ($NoModifyPath) {
        $current = @()
        if ($env:Path) {
            $current = $env:Path.TrimEnd(";") -split ";"
        }
        if ($current -notcontains $Directory) {
            Write-Host "Note: $Directory is not on your PATH. Add it to PATH, or rerun without -NoModifyPath."
        }
        return
    }
    if ($env:OS -ne "Windows_NT") {
        return
    }
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $entries = @()
    if ($userPath) {
        $entries = $userPath.TrimEnd(";") -split ";"
    }
    if ($entries -notcontains $Directory) {
        $newPath = if ($userPath) { $userPath.TrimEnd(";") + ";" + $Directory } else { $Directory }
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        Write-Host "==> Added $Directory to the user PATH (open a new terminal to pick it up)"
    }
    $sessionPath = $env:Path
    $sessionEntries = @()
    if ($sessionPath) {
        $sessionEntries = $sessionPath.TrimEnd(";") -split ";"
    }
    if ($sessionEntries -notcontains $Directory) {
        $env:Path = if ($sessionPath) { $sessionPath.TrimEnd(";") + ";" + $Directory } else { $Directory }
    }
}

function Build-SaanruFromSource {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "saanru install: cargo not found; install Rust from https://rustup.rs and retry, or wait for a prebuilt release"
    }
    $src = $SourceDir
    if (-not $src) {
        if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
            throw "saanru install: git not found; install git or pass -SourceDir <path to a saanru checkout>"
        }
        $src = Join-Path $work "src"
        Write-Host "==> Cloning $RepoUrl"
        if ($Version) {
            & git clone --depth 1 --branch "v$Version" "$RepoUrl.git" $src
        } else {
            & git clone --depth 1 "$RepoUrl.git" $src
        }
        if ($LASTEXITCODE -ne 0) {
            throw "saanru install: git clone failed"
        }
    }
    if (-not (Test-Path -LiteralPath (Join-Path $src "Cargo.toml"))) {
        throw "saanru install: $src is not a Saanru source checkout (no Cargo.toml)"
    }
    Write-Host "==> Building saanru from source with cargo (this can take a minute)"
    & cargo build --release --manifest-path (Join-Path $src "Cargo.toml")
    if ($LASTEXITCODE -ne 0) {
        throw "saanru install: cargo build failed"
    }
    $bin = Join-Path $src "target/release/saanru.exe"
    if (-not (Test-Path -LiteralPath $bin)) {
        throw "saanru install: cargo build did not produce $bin"
    }
    Install-SaanruBinary -SourcePath $bin
    Add-DirToUserPath -Directory $Dir
}

try {
    if (-not $FromSource) {
        $archive = "$Asset.zip"
        if ($BaseUrl) {
            $base = $BaseUrl.TrimEnd("/")
            $assetUrl = "$base/$archive"
            $sumsUrl = "$base/SHA256SUMS"
        } elseif ($Version) {
            $assetUrl = "$RepoUrl/releases/download/v$Version/$archive"
            $sumsUrl = "$RepoUrl/releases/download/v$Version/SHA256SUMS"
        } else {
            $assetUrl = "$RepoUrl/releases/latest/download/$archive"
            $sumsUrl = "$RepoUrl/releases/latest/download/SHA256SUMS"
        }
        Write-Host "==> Downloading $assetUrl"
        $zip = Join-Path $work $archive
        if (Get-SaanruFile -Url $assetUrl -OutFile $zip) {
            $sums = Join-Path $work "SHA256SUMS"
            if (-not (Get-SaanruFile -Url $sumsUrl -OutFile $sums)) {
                $sums = ""
            }
            Test-SaanruChecksum -File $zip -SumsFile $sums -Name $archive
            $extract = Join-Path $work "extract"
            Expand-Archive -LiteralPath $zip -DestinationPath $extract -Force
            $exe = Get-ChildItem -LiteralPath $extract -Recurse -File -Filter "saanru.exe" | Select-Object -First 1
            if (-not $exe) {
                throw "saanru install: archive $archive did not contain saanru.exe"
            }
            Install-SaanruBinary -SourcePath $exe.FullName
            Add-DirToUserPath -Directory $Dir
            exit 0
        }
        if (Get-Command cargo -ErrorAction SilentlyContinue) {
            Write-Host "==> No prebuilt binary for $Target at $assetUrl; building from source instead"
            $FromSource = $true
        } else {
            throw "saanru install: could not download $assetUrl, and cargo is not installed; install Rust from https://rustup.rs or try again once a release is published"
        }
    }
    Build-SaanruFromSource
} finally {
    if (Test-Path -LiteralPath $work) {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}
