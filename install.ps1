# Installs the latest release of AIDE on Windows.
#
#   .\install.ps1                      latest release into %LOCALAPPDATA%\Programs\aide, added to your PATH
#                                      and to the Start menu
#   .\install.ps1 -Version v0.2.0      that release
#   .\install.ps1 -Archive aide.zip    a release you downloaded yourself
#   .\install.ps1 -Dir C:\tools\aide   another folder
#   .\install.ps1 -NoPath              leave PATH alone
#   .\install.ps1 -NoMenu              leave the Start menu alone
#
# AIDE can stay open while a newer release is installed; the windows that are
# open go on with the old one until they are closed.
#
# Needs nothing but PowerShell. The release is fetched over HTTPS; with the
# GitHub CLI (`gh`) when it is installed and signed in, and with the token in
# GITHUB_TOKEN if there is one (both only spare GitHub's limit on anonymous
# requests).
param(
    [string]$Version = "latest",
    [string]$Archive = "",
    [string]$Dir = (Join-Path $env:LOCALAPPDATA "Programs\aide"),
    [switch]$NoPath,
    [switch]$NoMenu
)

$ErrorActionPreference = "Stop"
$Repo = "comfortablynumb/aide"
$Platform = "windows-x86_64"

function Get-ApiHeaders {
    $headers = @{ "User-Agent" = "aide-install"; "X-GitHub-Api-Version" = "2022-11-28" }

    if ($env:GITHUB_TOKEN) {
        $headers["Authorization"] = "Bearer $env:GITHUB_TOKEN"
    }

    return $headers
}

function Test-Gh {
    if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
        return $false
    }

    $null = & gh auth token 2>$null
    return $LASTEXITCODE -eq 0
}

# Downloads the archive of the release into $Folder with the GitHub CLI.
function Save-WithGh([string]$Folder) {
    $arguments = @("release", "download", "--repo", $Repo, "--pattern", "aide-*-$Platform.zip", "--dir", $Folder)

    if ($Version -ne "latest") {
        $arguments = @("release", "download", $Version) + $arguments[2..($arguments.Count - 1)]
    }

    & gh @arguments

    if ($LASTEXITCODE -ne 0) {
        throw "gh could not download the release"
    }
}

# Downloads the archive of the release into $Folder over HTTPS.
function Save-WithHttp([string]$Folder) {
    $release = if ($Version -eq "latest") { "releases/latest" } else { "releases/tags/$Version" }
    $headers = Get-ApiHeaders
    $found = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/$release" -Headers $headers
    $asset = $found.assets | Where-Object { $_.name -like "aide-*-$Platform.zip" } | Select-Object -First 1

    if (-not $asset) {
        throw "release $($found.tag_name) has no archive for $Platform"
    }

    $headers["Accept"] = "application/octet-stream"
    Invoke-WebRequest -Uri $asset.url -Headers $headers -OutFile (Join-Path $Folder $asset.name) -UseBasicParsing
}

# Puts the program $Source in the place of $Target. Windows lets a program
# that is running be renamed, but not replaced: the old one is moved aside,
# and deleted now or, while it runs, by the next installation. Returns
# whether it runs.
function Install-Program([string]$Source, [string]$Target) {
    $folder = Split-Path $Target
    $aside = "$Target.old-" + [Guid]::NewGuid().ToString("N").Substring(0, 8)
    New-Item -ItemType Directory -Force $folder | Out-Null
    $replaces = Test-Path $Target

    if ($replaces) {
        Move-Item $Target $aside
    }

    try {
        Copy-Item $Source $Target
    }
    catch {
        if ($replaces) {
            Move-Item $aside $Target -Force
        }

        throw
    }

    Remove-Item (Join-Path $folder "aide.exe.old-*") -Force -ErrorAction SilentlyContinue

    return Test-Path $aside
}

# Lets the program add itself to the Start menu. Releases before there was
# such an option refuse it, which is no reason to stop.
function Add-ToStartMenu([string]$Program) {
    $output = Join-Path $temp "menu.txt"
    $process = Start-Process $Program -ArgumentList "--add-to-menu" -Wait -PassThru -WindowStyle Hidden -RedirectStandardOutput $output -RedirectStandardError "$output.errors"

    if ($process.ExitCode -eq 0) {
        Write-Host "Added AIDE to the Start menu."
    }
}

function Add-ToUserPath([string]$Folder) {
    $current = [Environment]::GetEnvironmentVariable("Path", "User")
    $entries = @($current -split ";" | Where-Object { $_ })

    if ($entries -contains $Folder) {
        return
    }

    [Environment]::SetEnvironmentVariable("Path", (($entries + $Folder) -join ";"), "User")
    Write-Host "Added $Folder to your PATH; open a new terminal to use it."
}

$temp = Join-Path ([IO.Path]::GetTempPath()) ("aide-install-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $temp | Out-Null

try {
    if ($Archive) { Copy-Item $Archive $temp } elseif (Test-Gh) { Save-WithGh $temp } else { Save-WithHttp $temp }

    $package = Get-ChildItem $temp -Filter "*.zip" | Select-Object -First 1
    Expand-Archive -Path $package.FullName -DestinationPath $temp -Force
    $binary = Get-ChildItem $temp -Recurse -Filter "aide.exe" | Select-Object -First 1

    if (-not $binary) {
        throw "$($package.Name) holds no aide.exe"
    }

    $program = Join-Path $Dir "aide.exe"
    $runs = Install-Program $binary.FullName $program
    Write-Host "Installed $($package.BaseName) to $program"

    if ($runs) {
        Write-Host "AIDE is open: close its windows and start it again to use the new version."
    }

    if (-not $NoMenu) {
        Add-ToStartMenu $program
    }

    if (-not $NoPath) {
        Add-ToUserPath $Dir
    }
}
finally {
    Remove-Item -Recurse -Force $temp -ErrorAction SilentlyContinue
}
