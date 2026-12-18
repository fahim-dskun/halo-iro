# Run in PowerShell 7 with Rust MSVC, Node 22+, WebView2 and vpk installed.
[CmdletBinding()]
param([string]$VpkDll, [switch]$UseVerifiedBuild, [string]$EngineUrl = 'https://codeberg.org/OpenRGB/OpenRGB/releases/download/release_1.1/OpenRGB_1.1_Windows_64_8e16de2.zip', [string]$EngineZip)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
function Invoke-Checked([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program failed with exit code $LASTEXITCODE" }
}
Push-Location -LiteralPath $root
try {
    $version = (Get-Content ui/package.json -Raw | ConvertFrom-Json).version
    if ($version -notmatch '^\d+\.\d+\.\d+(-[0-9a-zA-Z.-]+)?$') { throw 'Invalid release version' }
    if (!$UseVerifiedBuild) {
        Invoke-Checked cargo @('fmt','--check')
        Invoke-Checked cargo @('test','--workspace','--locked','--','--test-threads=1')
        Invoke-Checked cargo @('clippy','--workspace','--all-targets','--locked')
        Push-Location ui
        try {
            Invoke-Checked npm.cmd @('ci')
            Invoke-Checked npm.cmd @('test')
            Invoke-Checked npm.cmd @('run','build')
            Invoke-Checked cargo @('fmt','--manifest-path','src-tauri/Cargo.toml','--check')
            Invoke-Checked cargo @('check','--manifest-path','src-tauri/Cargo.toml','--locked')
            Invoke-Checked cargo @('test','--manifest-path','src-tauri/Cargo.toml','--locked','--lib')
            Invoke-Checked cargo @('build','--manifest-path','src-tauri/Cargo.toml','--locked','--release','--features','tauri/custom-protocol')
        } finally { Pop-Location }
    }

    $stage = Join-Path $root ("release-stage-" + [guid]::NewGuid().ToString('N'))
    $files = Join-Path $stage 'files'
    $out = Join-Path $stage 'assets'
    New-Item -ItemType Directory -Path $files,$out | Out-Null
    foreach ($name in 'halo-iro.exe','halo-iro-daemon.exe') {
        $binary = Get-Item -LiteralPath "ui/src-tauri/target/release/$name"
        if ($binary.VersionInfo.ProductVersion -ne $version) { throw "Wrong version for $name" }
        Copy-Item -LiteralPath $binary.FullName -Destination $files
    }
    if (!$EngineZip) {
        $EngineZip = Join-Path $stage 'runtime.zip'
        Invoke-WebRequest -Uri $EngineUrl -OutFile $EngineZip -MaximumRetryCount 2
    }
    Expand-Archive -LiteralPath $EngineZip -DestinationPath "$stage/runtime"
    $runtime = @(Get-ChildItem "$stage/runtime" -Recurse -File -Filter OpenRGB.exe)
    if ($runtime.Count -ne 1) { throw 'Expected one portable engine executable' }
    $pe = [IO.BinaryReader]::new([IO.File]::OpenRead($runtime[0].FullName))
    try {
        $pe.BaseStream.Position = 60
        $pe.BaseStream.Position = $pe.ReadInt32()
        if ($pe.ReadUInt32() -ne 0x4550 -or $pe.ReadUInt16() -ne 0x8664) { throw 'Expected a Windows x64 engine' }
    } finally { $pe.Dispose() }
    Copy-Item -LiteralPath $runtime[0].Directory.FullName -Destination "$files/engine" -Recurse
    $engineFiles = @(Get-ChildItem "$files/engine" -File -Recurse | ForEach-Object {
        [IO.Path]::GetRelativePath($files, $_.FullName).Replace('\','/')
    })
    if ($engineFiles -notcontains 'engine/OpenRGB.exe') { throw 'Engine layout mismatch' }
    Copy-Item -LiteralPath README.md,LICENSE -Destination $files
    New-Item -ItemType Directory -Path "$files/docs" | Out-Null
    Copy-Item -LiteralPath docs/assets,docs/screenshots -Destination "$files/docs" -Recurse
    Copy-Item -Path docs/*.md -Destination "$files/docs"
    $pack = @('pack','--packId','halo-iro','--packVersion',$version,'--packDir',$files,
        '--mainExe','halo-iro.exe','--outputDir',$out,'--channel','win','--runtime','win-x64','--noPortable',
        '--icon','ui/src-tauri/icons/icon.ico','--packAuthors','fahim-dskun, iimochiko','--yes')
    if ($VpkDll) { Invoke-Checked dotnet (@($VpkDll) + $pack) }
    else { Invoke-Checked vpk $pack }

    $zip = "$out/halo-iro-v$version-windows-x64-portable.zip"
    [IO.Compression.ZipFile]::CreateFromDirectory($files, $zip)
    $pkg = Get-Item -LiteralPath "$out/halo-iro-$version-full.nupkg"
    $feed = (Get-Content "$out/releases.win.json" -Raw | ConvertFrom-Json).Assets
    $entry = $feed | Where-Object { $_.FileName -eq $pkg.Name -and $_.Type -eq 'Full' }
    if ($entry.Version -ne $version -or $entry.PackageId -ne 'halo-iro' -or
        $entry.Size -ne $pkg.Length -or $entry.SHA256 -ne (Get-FileHash $pkg.FullName).Hash) {
        throw 'Velopack feed does not match the full package'
    }
    if (!(Test-Path "$out/halo-iro-win-Setup.exe") -or !(Test-Path "$out/RELEASES")) { throw 'Incomplete release' }
    foreach ($archive in $zip,$pkg.FullName) {
        $reader = [IO.Compression.ZipFile]::OpenRead($archive)
        try {
            foreach ($file in (@('halo-iro.exe','halo-iro-daemon.exe','README.md','LICENSE') + $engineFiles)) {
                $item = @($reader.Entries | Where-Object { ($_.FullName.Replace('\','/') -replace '^lib/[^/]+/', '') -eq $file })
                if ($item.Count -ne 1) { throw "Missing or duplicate $file in $archive" }
                $stream = $item[0].Open()
                try {
                    if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash "$files/$file").Hash) {
                        throw "Hash mismatch for $file in $archive"
                    }
                } finally { $stream.Dispose() }
            }
        } finally { $reader.Dispose() }
    }
    # assets.win.json is vpk's local publishing manifest, not an update feed.
    Remove-Item -LiteralPath "$out/assets.win.json" -ErrorAction SilentlyContinue
    $destination = Join-Path $root "release-out/v$version"
    if (Test-Path -LiteralPath $destination) { throw "Already exists: $destination. Verified new files are in $out" }
    New-Item -ItemType Directory -Force -Path "$root/release-out" | Out-Null
    Move-Item -LiteralPath $out -Destination $destination
    Get-ChildItem -LiteralPath $destination | Select-Object Name,Length
    if ((Resolve-Path -LiteralPath $stage).Path -eq $stage -and
        (Split-Path -Parent $stage) -eq $root -and (Split-Path -Leaf $stage) -match '^release-stage-[a-f0-9]{32}$') {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
} finally { Pop-Location }
