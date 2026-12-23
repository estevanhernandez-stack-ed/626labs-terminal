# Builds the 626 Labs Agent and packs it as a Velopack release.
#
#   pwsh scripts/build-release.ps1 -Version 0.1.0
#   pwsh scripts/build-release.ps1 -Version 0.1.0 -SignFile $env:RUNNER_TEMP\signing.json
#
# Without -SignFile the output is unsigned: fine on Neb for a test, never
# for a release. With it, vpk signs every binary (agent.exe, terminal.exe,
# Update.exe, Setup.exe) through Azure Artifact Signing; the signer authenticates with
# the Azure CLI login of the calling shell. The file holds only the
# endpoint, account and profile names: no key or token.
#
# The package also carries shellext.dll (the Explorer command for the
# Windows 11 menu) and menu.msix (the package that names it). vpk does not
# sign a package file, so scripts/sign-files.ps1 signs both before vpk runs.
# Windows registers menu.msix only when it is signed.
#
# The package also carries conpty.dll and OpenConsole.exe, Microsoft's newer
# console host for the Terminal's tabs (scripts/get-conpty.ps1 downloads them
# and checks their pinned hashes). They are signed by Microsoft and stay so:
# vpk is told to leave the two alone (--signExclude), and the release job
# fails if either one is not Microsoft's in the finished package.
#
# The packId is frozen once a release ships: Velopack installs to
# %LOCALAPPDATA%\<packId>\, and a new id is a different app.

param(
    [Parameter(Mandatory)] [string] $Version,
    [string] $SignFile,
    [string] $OutDir = 'dist/release'
)

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must be X.Y.Z, got '$Version'." }
$cargoVersion = (Select-String -Path apps/agent/Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if ($cargoVersion -ne $Version) { throw "Version $Version does not match apps/agent/Cargo.toml ($cargoVersion)." }

# custom-protocol makes Tauri serve the embedded ui/ files (what the Tauri
# CLI turns on for a production build).
# Its own target folder, so a running dev copy never locks the output.
cargo build --release --locked -p agent -p terminal -p shellext --features tauri/custom-protocol --target-dir target/package
if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit $LASTEXITCODE)" }

$stage = 'dist/stage'
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage, $OutDir | Out-Null
Copy-Item target/package/release/agent.exe $stage/
Copy-Item target/package/release/terminal.exe $stage/
Copy-Item target/package/release/shellext.dll $stage/
& (Join-Path $PSScriptRoot 'get-conpty.ps1') -OutDir $stage
& (Join-Path $PSScriptRoot 'pack-menu.ps1') -Version $Version -OutFile (Join-Path $stage 'menu.msix')
foreach ($file in 'agent.exe', 'terminal.exe', 'shellext.dll', 'menu.msix', 'conpty.dll', 'OpenConsole.exe', 'conpty-LICENSE.txt') {
    if (-not (Test-Path (Join-Path $stage $file))) { throw "$file is missing from the package folder ($stage)." }
}
if ($SignFile) {
    & (Join-Path $PSScriptRoot 'sign-files.ps1') -SignFile $SignFile -Files (Join-Path $stage 'shellext.dll'), (Join-Path $stage 'menu.msix')
}

$pack = @(
    'pack'
    '--packId',      '626Labs.Agent'
    '--packVersion', $Version
    '--packDir',     $stage
    '--mainExe',     'agent.exe'
    '--packTitle',   '626 Labs Agent'
    '--packAuthors', '626Labs LLC'
    '--icon',        'apps/agent/icons/icon.ico'
    '--outputDir',   $OutDir
    # Microsoft's two files keep Microsoft's signature: see the top.
    '--signExclude', '\\(conpty\.dll|OpenConsole\.exe)$'
)
if ($SignFile) { $pack += @('--azureTrustedSignFile', $SignFile) }
Write-Host "vpk $($pack -join ' ')"
vpk @pack
if ($LASTEXITCODE -ne 0) { throw "vpk pack failed (exit $LASTEXITCODE)" }
