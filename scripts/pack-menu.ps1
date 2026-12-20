# Packs the menu package: the manifest that names the "Open in 626 Terminal"
# command for the Windows 11 right-click menu, with its two logos.
#
#   pwsh scripts/pack-menu.ps1 -OutFile dist/menu.msix
#   pwsh scripts/pack-menu.ps1 -Version 0.13.0 -OutFile dist/stage/menu.msix
#
# The output is unsigned. Windows registers only a signed package, so a
# release signs it with scripts/sign-files.ps1. Without -Version the version
# is the one in apps/agent/Cargo.toml.

param(
    [string] $Version,
    [Parameter(Mandatory)] [string] $OutFile
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'sdk-tool.ps1')

if (-not $Version) {
    $Version = (Select-String -Path (Join-Path $root 'apps/agent/Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
}
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must be X.Y.Z, got '$Version'." }

$work = Join-Path $root 'dist/menu-package'
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Force $work | Out-Null
Copy-Item (Join-Path $root 'packaging/menu/*') $work -Recurse

# The manifest in the repo holds a placeholder version, exactly once.
$manifest = Join-Path $work 'AppxManifest.xml'
$text = [IO.File]::ReadAllText($manifest)
$placeholder = 'Version="0.0.0.0"'
$count = ([regex]::Matches($text, [regex]::Escape($placeholder))).Count
if ($count -ne 1) { throw "The manifest must hold $placeholder once, found $count." }
[IO.File]::WriteAllText($manifest, $text.Replace($placeholder, "Version=`"$Version.0`""))

$out = [IO.Path]::GetFullPath($OutFile, (Get-Location).Path)
New-Item -ItemType Directory -Force (Split-Path $out -Parent) | Out-Null
$makeappx = Get-SdkTool -Name makeappx.exe
# /nv: the manifest names files that are not in the package (shellext.dll,
# terminal.exe). They sit in the folder given at registration.
& $makeappx pack /o /nv /d $work /p $out
if ($LASTEXITCODE -ne 0) { throw "makeappx pack failed (exit $LASTEXITCODE)" }
Write-Host "Packed $out (version $Version.0, unsigned)."
