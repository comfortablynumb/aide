# Installs the latest release of AIDE on Windows.
#
#   .\install.ps1                      latest release into %LOCALAPPDATA%\Programs\aide, added to your PATH
#   .\install.ps1 -Version v0.2.0      that release
#   .\install.ps1 -Dir C:\tools\aide   another folder
#   .\install.ps1 -NoPath              leave PATH alone
#
# Needs nothing but PowerShell. The release is fetched over HTTPS; with the
# GitHub CLI (`gh`) when it is installed and signed in, and with the token in
# GITHUB_TOKEN if there is one (both only spare GitHub's limit on anonymous
# requests).
param(
    [string]$Version = "latest",
    [string]$Dir = (Join-Path $env:LOCALAPPDATA "Programs\aide"),
    [switch]$NoPath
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
    if (Test-Gh) { Save-WithGh $temp } else { Save-WithHttp $temp }

    $archive = Get-ChildItem $temp -Filter "aide-*-$Platform.zip" | Select-Object -First 1
    Expand-Archive -Path $archive.FullName -DestinationPath $temp -Force
    $binary = Get-ChildItem $temp -Recurse -Filter "aide.exe" | Select-Object -First 1

    if (-not $binary) {
        throw "$($archive.Name) holds no aide.exe"
    }

    New-Item -ItemType Directory -Force $Dir | Out-Null
    Copy-Item $binary.FullName (Join-Path $Dir "aide.exe") -Force
    Write-Host "Installed $($archive.BaseName) to $(Join-Path $Dir 'aide.exe')"

    if (-not $NoPath) {
        Add-ToUserPath $Dir
    }
}
finally {
    Remove-Item -Recurse -Force $temp -ErrorAction SilentlyContinue
}
