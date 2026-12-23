# Gets Microsoft's newer console host for the Terminal: conpty.dll and
# OpenConsole.exe, the two x64 files of the NuGet package
# Microsoft.Windows.Console.ConPTY (MIT). They are the console host that
# Windows Terminal ships. Beside terminal.exe they run every tab
# (apps/terminal/src/host.rs).
#
#   pwsh scripts/get-conpty.ps1 -OutDir dist/stage
#
# The files are not in the repo. The package is pinned by version and by the
# SHA-256 of the package file, and each of the two files by its own SHA-256.
# To move to a new version, change all four values. Each file must also be
# validly signed by Microsoft, and it keeps that signature in the release:
# nothing here or later signs it again.

param(
    [Parameter(Mandatory)] [string] $OutDir
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

$version = '1.25.261218001'
$packageSha256 = '86E2D70F26646B6D717471D31D3C66651DE9C2D96FD3E893A798E1682C9054ED'
$files = @(
    @{ Name = 'conpty.dll';      From = 'runtimes/win-x64/native/conpty.dll';             Sha256 = '0942FB3251D93A0DA10FDB14A67ADDD841ED884FA2E3198EDEBCF11A226D6A12' }
    @{ Name = 'OpenConsole.exe'; From = 'build/native/runtimes/x64/OpenConsole.exe';      Sha256 = 'DF8593637A0609B291633C5652BDF887B3D7375C2E68194F56A6593525744980' }
)

$tools = Join-Path $root "dist/tools/conpty-$version"
$package = Join-Path $tools 'conpty.zip'
$unpacked = Join-Path $tools 'package'
if (-not (Test-Path $unpacked)) {
    New-Item -ItemType Directory -Force $tools | Out-Null
    $url = "https://api.nuget.org/v3-flatcontainer/microsoft.windows.console.conpty/$version/microsoft.windows.console.conpty.$version.nupkg"
    Invoke-WebRequest -Uri $url -OutFile $package
    $hash = (Get-FileHash $package -Algorithm SHA256).Hash
    if ($hash -ne $packageSha256) {
        Remove-Item $package
        throw "The console host package has SHA-256 $hash, expected $packageSha256."
    }
    Expand-Archive $package $unpacked -Force
}

New-Item -ItemType Directory -Force $OutDir | Out-Null
foreach ($file in $files) {
    $source = Join-Path $unpacked $file.From
    if (-not (Test-Path $source)) { throw "$($file.From) is not in the console host package." }
    $hash = (Get-FileHash $source -Algorithm SHA256).Hash
    if ($hash -ne $file.Sha256) { throw "$($file.Name) has SHA-256 $hash, expected $($file.Sha256)." }
    # The file runs inside the Terminal, or as the host of every tab: it
    # must be Microsoft's.
    $signature = Get-AuthenticodeSignature $source
    $signer = if ($signature.SignerCertificate) { $signature.SignerCertificate.GetNameInfo('SimpleName', $false) } else { '' }
    if ($signature.Status -ne 'Valid' -or $signer -ne 'Microsoft Corporation') {
        throw "$($file.Name) is not validly signed by Microsoft ($($signature.Status), '$signer')."
    }
    Copy-Item $source (Join-Path $OutDir $file.Name) -Force
    Write-Host "$($file.Name): SHA-256 and Microsoft's signature are as pinned."
}
# The package names its license (MIT) and holds no license file. The text is
# the LICENSE of github.com/microsoft/terminal, which the files are built from.
Copy-Item (Join-Path $PSScriptRoot 'conpty-LICENSE.txt') (Join-Path $OutDir 'conpty-LICENSE.txt') -Force
