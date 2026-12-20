# Signs files with Azure Artifact Signing, through SignTool and the signing
# client's plug-in (the "dlib"). For the files vpk does not sign: the menu
# package, and the DLL it names.
#
#   pwsh scripts/sign-files.ps1 -SignFile $env:RUNNER_TEMP\signing.json -Files a.dll, b.msix
#
# The signer authenticates with the Azure CLI login of the calling shell, as
# vpk does. The metadata file holds only the endpoint, account and profile
# names: no key or token.
#
# For a package (.msix), SignTool refuses a certificate whose subject is not
# the Publisher in the package's manifest. That refusal is wanted: Windows
# would refuse such a package on the user's machine.

param(
    [Parameter(Mandatory)] [string] $SignFile,
    [Parameter(Mandatory)] [string[]] $Files
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'sdk-tool.ps1')

# Microsoft.ArtifactSigning.Client from nuget.org, pinned by version and by
# the SHA-512 of the package file. To move to a new version, change both.
$clientVersion = '1.0.151'
$clientSha512 = '06F3C0A43FC1C5BCE3DAE7FCA81609D303E8658BC0C921DFAEC20C6762643105F2ECD7536D0F351ACEF50349FFB4E60E216937C69298DD8559D55B47D2371985'

if (-not (Test-Path $SignFile)) { throw "The signing metadata file is missing: $SignFile" }
foreach ($file in $Files) {
    if (-not (Test-Path $file)) { throw "A file to sign is missing: $file" }
}

$tools = Join-Path $root "dist/tools/artifact-signing-client-$clientVersion"
$dlib = Join-Path $tools 'bin/x64/Azure.CodeSigning.Dlib.dll'
if (-not (Test-Path $dlib)) {
    New-Item -ItemType Directory -Force $tools | Out-Null
    $package = Join-Path $tools 'client.zip'
    $url = "https://api.nuget.org/v3-flatcontainer/microsoft.artifactsigning.client/$clientVersion/microsoft.artifactsigning.client.$clientVersion.nupkg"
    Invoke-WebRequest -Uri $url -OutFile $package
    $hash = (Get-FileHash $package -Algorithm SHA512).Hash
    if ($hash -ne $clientSha512) {
        Remove-Item $package
        throw "The signing client package has SHA-512 $hash, expected $clientSha512."
    }
    Expand-Archive $package $tools -Force
}
# The plug-in runs in the signing process: it must be Microsoft's.
$dlibSignature = Get-AuthenticodeSignature $dlib
$dlibSigner = if ($dlibSignature.SignerCertificate) { $dlibSignature.SignerCertificate.GetNameInfo('SimpleName', $false) } else { '' }
if ($dlibSignature.Status -ne 'Valid' -or $dlibSigner -ne 'Microsoft Corporation') {
    throw "The signing plug-in is not validly signed by Microsoft ($($dlibSignature.Status), '$dlibSigner')."
}

# Microsoft's minimum SignTool for the plug-in.
$signtool = Get-SdkTool -Name signtool.exe -MinVersion 10.0.22621.755

& $signtool sign /v /fd SHA256 /tr 'http://timestamp.acs.microsoft.com' /td SHA256 /dlib $dlib /dmdf $SignFile @Files
if ($LASTEXITCODE -ne 0) { throw "signtool sign failed (exit $LASTEXITCODE)" }
