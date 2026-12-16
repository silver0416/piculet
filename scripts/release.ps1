<#
.SYNOPSIS
Builds Piculet.exe and Piculet-Setup.exe on this machine and uploads them to GitHub as a draft release.

.DESCRIPTION
Does what .github/workflows/release.yml does, without waiting for a hosted runner:

  1. Reads the version from Cargo.toml and the matching section of CHANGELOG.md.
  2. Checks that the working tree is clean and that HEAD is the pushed tip of main.
  3. Runs the tests.
  4. Builds the portable executable with local paths remapped, so that the user
     name and folder layout of this machine do not end up inside the binary.
  5. Verifies the executable: no Visual C++ runtime dependency, no local paths.
  6. Generates THIRD-PARTY-LICENSES.html.
  7. Builds the installer Piculet-Setup.exe from installer/piculet.iss with
     Inno Setup 6.2 or later (https://jrsoftware.org/isdl.php), and checks it
     for local paths too. Inno Setup is not installed by this script.
  8. Writes SHA256SUMS.txt for the three files.
  9. Creates and pushes the tag v<version>, then creates the draft release.

The in-app updater only accepts an asset named Piculet.exe and verifies it with
the SHA-256 digest GitHub computes for it. Do not rename the asset.

.PARAMETER NoUpload
Build and verify only, including the installer. Nothing is tagged, pushed, or
uploaded, and the git checks are reduced to warnings. The files are left in dist/.

.PARAMETER SkipTests
Skip the test run.

.PARAMETER Publish
Publish the release right away instead of leaving it as a draft.

.EXAMPLE
powershell -ExecutionPolicy Bypass -File scripts/release.ps1 -NoUpload

.EXAMPLE
powershell -ExecutionPolicy Bypass -File scripts/release.ps1
#>
[CmdletBinding()]
param(
    [switch]$NoUpload,
    [switch]$SkipTests,
    [switch]$Publish
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
# cargo and gh print UTF-8. Windows PowerShell would otherwise decode it with the
# system code page and break the JSON that contains non-ASCII text.
[Console]::OutputEncoding = [Text.Encoding]::UTF8

$Target = 'x86_64-pc-windows-msvc'
# Keep in step with .github/workflows/release.yml.
$AboutVersion = '0.9.3'
$AboutSha256 = '9e2942533ef1c592c4a70bdb384cae1550a3f5fc9ae40379b6662e3d2f16fe02'

$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root
$Dist = Join-Path $Root 'dist'
$BuildDir = Join-Path $Root 'target\portable'
$ToolsDir = Join-Path $Root 'target\tools'
$Utf8NoBom = New-Object System.Text.UTF8Encoding $false
$Started = Get-Date

function Write-Step([string]$Text) {
    Write-Host ''
    Write-Host "== $Text" -ForegroundColor Cyan
}

# Native commands do not throw on failure. Their stderr is left alone on purpose:
# redirecting it in Windows PowerShell 5.1 turns every line into an error record.
function Assert-ExitCode([string]$What) {
    if ($LASTEXITCODE) { throw "$What failed (exit code $LASTEXITCODE)" }
}

function Stop-OrWarn([string]$Message) {
    if ($NoUpload) { Write-Warning $Message } else { throw $Message }
}

# Fails if the file contains the user profile or repository path of this machine,
# as UTF-8/ANSI or UTF-16LE text.
function Assert-NoLocalPath([string]$Path) {
    $name = Split-Path -Leaf $Path
    # Latin-1 maps every byte to one character, so byte offsets and text offsets agree.
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($Path))
    $user = Split-Path -Leaf $env:USERPROFILE
    $needles = @(
        $env:USERPROFILE,
        $env:USERPROFILE.Replace('\', '/'),
        "\Users\$user",
        "/Users/$user",
        $Root,
        $Root.Replace('\', '/')
    ) | Select-Object -Unique
    $leaks = @()
    foreach ($needle in $needles) {
        $wide = ($needle.ToCharArray() -join [char]0)
        foreach ($form in @($needle, $wide)) {
            $at = $text.IndexOf($form, [StringComparison]::OrdinalIgnoreCase)
            if ($at -ge 0) {
                $from = [Math]::Max(0, $at - 20)
                $length = [Math]::Min(160, $text.Length - $from)
                $context = ($text.Substring($from, $length) -replace '[^\x20-\x7e]', '.')
                $leaks += "  $needle  near: $context"
                break
            }
        }
    }
    if ($leaks.Count) {
        Write-Host ($leaks -join "`n")
        throw "$name contains paths from this machine. It was not uploaded."
    }
    Write-Host "No local paths in $name"
}

# ISCC.exe from PATH, or from the default folders of Inno Setup 7, then 6
# (installed for all users or for the current user only), so that the newer
# compiler wins when both are installed.
function Find-InnoCompiler {
    $command = Get-Command 'ISCC.exe' -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($command) { return $command.Path }
    $folders = @(${env:ProgramFiles(x86)}, $env:ProgramFiles, (Join-Path $env:LOCALAPPDATA 'Programs')) |
        Where-Object { $_ }
    foreach ($major in '7', '6') {
        foreach ($folder in $folders) {
            $candidate = Join-Path $folder "Inno Setup $major\ISCC.exe"
            if (Test-Path $candidate) { return $candidate }
        }
    }
    throw ('Inno Setup 6.2 or later is required to build Piculet-Setup.exe, but ISCC.exe was not found ' +
        'on PATH or in the usual folders. Install it from https://jrsoftware.org/isdl.php, then run this script again.')
}

# ---------------------------------------------------------------- version and notes

Write-Step 'Version and changelog'
$metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
Assert-ExitCode 'cargo metadata'
$version = ($metadata.packages | Where-Object { $_.name -eq 'piculet' }).version
if (-not $version) { throw 'Could not read the piculet package version' }
$tag = "v$version"

$notes = @()
$inside = $false
foreach ($line in Get-Content (Join-Path $Root 'CHANGELOG.md') -Encoding UTF8) {
    if ($line -match '^## ') { $inside = $line.StartsWith("## [$version]"); continue }
    if ($inside) { $notes += $line }
}
$notes = ($notes -join "`n").Trim()
if (-not $notes) { throw "CHANGELOG.md has no section for $version" }
Write-Host "Version $version, $(($notes -split "`n").Count) lines of release notes"

# ---------------------------------------------------------------- git state

Write-Step 'Git state'
$dirty = @(git status --porcelain)
Assert-ExitCode 'git status'
if ($dirty.Count) { Stop-OrWarn "The working tree has $($dirty.Count) uncommitted change(s)" }

$branch = (git rev-parse --abbrev-ref HEAD).Trim()
Assert-ExitCode 'git rev-parse'
if ($branch -ne 'main') { Stop-OrWarn "The current branch is $branch, not main" }

$head = (git rev-parse HEAD).Trim()
$tagExists = $false
if (-not $NoUpload) {
    git fetch --quiet --tags origin main
    Assert-ExitCode 'git fetch'
    $remoteHead = (git rev-parse origin/main).Trim()
    if ($head -ne $remoteHead) { throw 'HEAD is not the pushed tip of origin/main. Push or pull first.' }

    $tagExists = [bool](@(git tag --list $tag).Count)
    if ($tagExists) {
        $tagged = (git rev-parse "$tag^{commit}").Trim()
        if ($tagged -ne $head) { throw "The tag $tag already exists and points to another commit. Bump the version in Cargo.toml." }
    }

    $releases = @(gh release list --limit 200 --json tagName | ConvertFrom-Json)
    Assert-ExitCode 'gh release list'
    if ($releases | Where-Object { $_.tagName -eq $tag }) {
        throw "A release for $tag already exists on GitHub. Bump the version in Cargo.toml, or delete that release first."
    }
}
Write-Host "HEAD $($head.Substring(0, 7)) on $branch"

# Looked up before the build so that a missing compiler fails right away.
Write-Step 'Inno Setup'
$iscc = Find-InnoCompiler
Write-Host $iscc

# ---------------------------------------------------------------- tests

if ($SkipTests) {
    Write-Step 'Tests skipped'
} else {
    Write-Step 'Tests'
    cargo test --locked --workspace
    Assert-ExitCode 'cargo test'
}

# ---------------------------------------------------------------- build

Write-Step 'Build the portable executable'
New-Item -ItemType Directory -Force $BuildDir, $ToolsDir, $Dist | Out-Null

# Compiled code records the paths of its source files (panic locations and the
# like). Rewrite everything under this machine's folders to neutral names. When
# several prefixes match, rustc uses the last one, so the list goes from the
# broadest prefix to the narrowest.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
$remaps = @(
    @($env:USERPROFILE, 'home'),
    @($rustupHome, 'rustup'),
    @($cargoHome, 'cargo'),
    @($Root, 'piculet')
)
$flags = foreach ($pair in $remaps) {
    $from = $pair[0].TrimEnd('\')
    if ($from.Contains("'")) { throw "Cannot remap a path that contains an apostrophe: $from" }
    "    '--remap-path-prefix=$from=$($pair[1])',"
}
$remapConfig = Join-Path $BuildDir 'remap.toml'
$toml = "[target.$Target]`nrustflags = [`n" + ($flags -join "`n") + "`n]`n"
[IO.File]::WriteAllText($remapConfig, $toml, $Utf8NoBom)

# C and C++ dependencies record __FILE__ in their assertions, which rustc does not
# see. /d1trimfile makes the MSVC compiler drop a prefix from __FILE__. The cc crate
# splits these variables on spaces, so a profile path with a space is left to the
# check below.
$cVars = @("CFLAGS_$($Target.Replace('-', '_'))", "CXXFLAGS_$($Target.Replace('-', '_'))")
$cSaved = @{}
foreach ($var in $cVars) { $cSaved[$var] = [Environment]::GetEnvironmentVariable($var) }
if ($env:USERPROFILE -notmatch '\s') {
    $trim = "/d1trimfile:$($env:USERPROFILE.TrimEnd('\'))\"
    foreach ($var in $cVars) {
        [Environment]::SetEnvironmentVariable($var, (@($cSaved[$var], $trim) | Where-Object { $_ }) -join ' ')
    }
}

try {
    # Cargo joins the rustflags arrays of both config files.
    cargo build --locked --release --config .cargo/portable.toml --config $remapConfig `
        --target $Target --target-dir $BuildDir --bin piculet
    Assert-ExitCode 'cargo build'
} finally {
    foreach ($var in $cVars) { [Environment]::SetEnvironmentVariable($var, $cSaved[$var]) }
}

$Assets = @('Piculet.exe', 'Piculet-Setup.exe', 'THIRD-PARTY-LICENSES.html')
foreach ($name in $Assets + 'SHA256SUMS.txt') {
    $old = Join-Path $Dist $name
    if (Test-Path $old) { Remove-Item $old -Confirm:$false }
}
$exe = Join-Path $Dist 'Piculet.exe'
Copy-Item (Join-Path $BuildDir "$Target\release\piculet.exe") $exe

# ---------------------------------------------------------------- verify the executable

Write-Step 'Verify the executable'
$text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe))
if ($text -match '(?i)(VCRUNTIME|MSVCP|CONCRT)\d+\w*\.dll') {
    throw "Piculet.exe depends on $($Matches[0])"
}
Write-Host 'No Visual C++ runtime dependency'
Assert-NoLocalPath $exe

# ---------------------------------------------------------------- third-party licenses

Write-Step 'Third-party licenses'
$aboutName = "cargo-about-$AboutVersion-$Target"
$about = Join-Path $ToolsDir "$aboutName\cargo-about.exe"
if (-not (Test-Path $about)) {
    $archive = Join-Path $ToolsDir "$aboutName.tar.gz"
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest "https://github.com/EmbarkStudios/cargo-about/releases/download/$AboutVersion/$aboutName.tar.gz" `
        -OutFile $archive -UseBasicParsing
    if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $AboutSha256) {
        Remove-Item $archive -Confirm:$false
        throw 'cargo-about checksum mismatch'
    }
    # The tar that ships with Windows. A GNU tar earlier on PATH (Git Bash) reads "C:" as a host name.
    & (Join-Path $env:SystemRoot 'System32\tar.exe') -xzf $archive -C $ToolsDir
    Assert-ExitCode 'tar'
}
$licenses = Join-Path $Dist 'THIRD-PARTY-LICENSES.html'
& $about generate --fail --locked about.hbs -o $licenses
Assert-ExitCode 'cargo-about'

# ---------------------------------------------------------------- installer

Write-Step 'Build the installer'
# The defaults in installer/piculet.iss are the release values; only the version and files are passed.
& $iscc "/DAppVersion=$version" "/DSourceExe=$exe" "/DLicensesHtml=$licenses" "/O$Dist" (Join-Path $Root 'installer\piculet.iss')
Assert-ExitCode 'ISCC'
$setup = Join-Path $Dist 'Piculet-Setup.exe'
if (-not (Test-Path $setup)) { throw 'ISCC did not create Piculet-Setup.exe' }
Assert-NoLocalPath $setup

# ---------------------------------------------------------------- checksums

$lines = foreach ($name in $Assets) {
    "$((Get-FileHash (Join-Path $Dist $name) -Algorithm SHA256).Hash.ToLower())  $name"
}
[IO.File]::WriteAllText((Join-Path $Dist 'SHA256SUMS.txt'), ($lines -join "`n") + "`n", $Utf8NoBom)

Write-Step 'Files'
Get-ChildItem $Dist | Where-Object { $_.Name -in ($Assets + 'SHA256SUMS.txt') } |
    ForEach-Object { Write-Host ("{0,12:N0} bytes  {1}" -f $_.Length, $_.Name) }
Write-Host ($lines -join "`n")

$elapsed = [int]((Get-Date) - $Started).TotalSeconds
if ($NoUpload) {
    Write-Host ''
    Write-Host "Built and verified in $elapsed s. Nothing was tagged or uploaded." -ForegroundColor Green
    return
}

# ---------------------------------------------------------------- tag and release

Write-Step "Release $tag"
if (-not $tagExists) {
    git tag -a $tag -m "Piculet $tag"
    Assert-ExitCode 'git tag'
}
git push origin $tag
Assert-ExitCode 'git push'

$notesFile = Join-Path $BuildDir 'notes.md'
[IO.File]::WriteAllText($notesFile, $notes + "`n", $Utf8NoBom)
$mode = @()
if (-not $Publish) { $mode = @('--draft') }
$uploads = foreach ($name in $Assets + 'SHA256SUMS.txt') { Join-Path $Dist $name }
gh release create $tag @uploads @mode --verify-tag --title "Piculet $tag" --notes-file $notesFile
Assert-ExitCode 'gh release create'

$elapsed = [int]((Get-Date) - $Started).TotalSeconds
Write-Host ''
if ($Publish) {
    Write-Host "Released $tag in $elapsed s." -ForegroundColor Green
} else {
    Write-Host "Draft release $tag created in $elapsed s. Review it on GitHub, then publish it." -ForegroundColor Green
}
