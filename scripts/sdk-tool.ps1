# Finds a Windows SDK tool (makeappx.exe, signtool.exe): the newest x64 copy
# under the Windows Kits folder. Dot-source this file, then call Get-SdkTool.
#
#   . scripts/sdk-tool.ps1
#   $signtool = Get-SdkTool -Name signtool.exe -MinVersion 10.0.22621.755

function Get-SdkTool {
    param(
        [Parameter(Mandatory)] [string] $Name,
        [version] $MinVersion
    )
    $bin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $found = Get-ChildItem (Join-Path $bin "10.*\x64\$Name") -ErrorAction SilentlyContinue |
        Sort-Object { $_.VersionInfo.FileVersionRaw } -Descending |
        Select-Object -First 1
    if (-not $found) { throw "$Name is not in the Windows SDK ($bin)." }
    $version = $found.VersionInfo.FileVersionRaw
    if ($MinVersion -and $version -lt $MinVersion) {
        throw "$Name is version $version. Version $MinVersion or later is needed."
    }
    $found.FullName
}
