# Download the bundled OpenRGB engine and return the path of a verified zip.
# Each source has a fixed SHA-256. When the engine version changes, update the
# first source, and point the second at the first halo-iro release that ships it.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Directory,
    [object[]]$Sources = @(
        @{
            Url = 'https://codeberg.org/OpenRGB/OpenRGB/releases/download/release_1.1/OpenRGB_1.1_Windows_64_8e16de2.zip'
            Sha256 = '63291726C6FC84EB479EF2EE752E97E1187F6CE9C49FD27EEE40DED588A8172A'
        },
        # Our own portable zip has the same files in its engine folder.
        @{
            Url = 'https://github.com/fahim-dskun/halo-iro/releases/download/v1.1.13/halo-iro-v1.1.13-windows-x64-portable.zip'
            Sha256 = 'A74DD18F692D0F6277D155CF308063FA246BA7BE125E7B9F22C4D2303C5CECD9'
        }
    ),
    [int]$MaxSeconds = 120,
    [int]$Retries = 2
)
$ErrorActionPreference = 'Stop'
$index = 0
foreach ($source in $Sources) {
    $index++
    $zip = Join-Path $Directory "engine-$index.zip"
    # curl limits the whole transfer, so a server that only trickles data also fails over.
    & curl.exe --fail --silent --show-error --location --connect-timeout 20 --max-time $MaxSeconds --retry $Retries --output $zip $source.Url | Out-Host
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "Engine download failed (curl exit $LASTEXITCODE): $($source.Url)"
        continue
    }
    $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
    if ($hash -ne $source.Sha256) {
        Write-Warning "Engine checksum mismatch, got ${hash}: $($source.Url)"
        continue
    }
    Write-Host "Engine verified: $($source.Url)"
    return $zip
}
throw 'No engine source gave a verified download'
