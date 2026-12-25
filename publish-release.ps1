# Publish all platforms together. See docs/releases.md.
[CmdletBinding(DefaultParameterSetName='Publish')]
param(
    [Parameter(Mandatory, ParameterSetName='Prepare')][switch]$Prepare,
    [Parameter(Mandatory, ParameterSetName='Publish')][long]$LinuxRun,
    [Parameter(Mandatory, ParameterSetName='Publish')][long]$MacRun,
    [Parameter(ParameterSetName='Publish')][switch]$CheckOnly
)
$ErrorActionPreference = 'Stop'
$repo = 'heyEnvy/LiteCord'
$packages = "$repo-packages"

function Invoke-LiteCordGitHub {
    & gh @args
    if ($LASTEXITCODE) { throw "GitHub command failed ($($args[0]) $($args[1])). Check for an existing draft before retrying." }
}
function Test-LiteCordFile($path) {
    $expected = ((Get-Content -LiteralPath "$path.sha256" -Raw).Trim() -split '\s+')[0]
    if (!(Get-Item -LiteralPath $path).Length -or (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $expected) {
        throw "Empty file or checksum mismatch for $path"
    }
}
function Get-LiteCordBuild($id, $workflow, $artifact, $dir) {
    $result = Invoke-LiteCordGitHub api "repos/$repo/actions/runs/$id" | ConvertFrom-Json
    if ($result.head_sha -cne $head -or $result.conclusion -ne 'success' -or
        $result.event -ne 'workflow_dispatch' -or $result.path -cne ".github/workflows/$workflow.yml" -or
        $result.head_repository.full_name -ne $repo) { throw "Run $id must be a successful $workflow build of $head." }
    Invoke-LiteCordGitHub run download $id -R $repo -n $artifact -D $dir
}
function Test-LiteCordRelease($project, $files) {
    $release = Invoke-LiteCordGitHub api "repos/$project/releases/tags/$tag" | ConvertFrom-Json
    if ($release.draft -or $release.prerelease -or $release.tag_name -cne $tag -or $release.assets.Count -ne $files.Count) {
        throw "Unexpected release or file count on $project at $tag"
    }
    foreach ($path in $files) {
        $name = Split-Path $path -Leaf
        $entry = @($release.assets | Where-Object { $_.name -ceq $name })
        $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
        if ($entry.Count -ne 1 -or $entry[0].digest -ne "sha256:$hash") { throw "Remote digest mismatch for $name" }
    }
}

Push-Location $PSScriptRoot
try {
    $version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
    if (!$version) { throw 'Missing workspace version.' }
    $tag = "v$version"
    $head = git rev-parse HEAD
    if ($LASTEXITCODE -or !$head) { throw 'Cannot identify commit.' }
    git diff --quiet HEAD --
    if ($LASTEXITCODE) { throw 'Tracked files changed. Build from the release commit.' }
    $tagged = git rev-parse --verify "$tag^{commit}"
    if ($LASTEXITCODE -or $tagged -ne $head) { throw "$tag must point to HEAD." }
    $win = "dist\LiteCordSetup-$version.exe"
    foreach ($file in @($win)) {
        Test-LiteCordFile $file
        if ((Get-Item $file).VersionInfo.ProductVersion -ne $version) { throw "Unexpected version in $file" }
    }
    $sign = Join-Path $PSScriptRoot 'target\release\litecord-sign.exe'
    if (!(Test-Path -LiteralPath $sign)) { throw 'Run build-installer.cmd first.' }
    $visibility = Invoke-LiteCordGitHub repo view $packages --json visibility --jq .visibility
    if ($visibility -ne 'PUBLIC') { throw "$packages must be public so installs need no GitHub account." }
    $versions = Invoke-LiteCordGitHub release list -R $repo --limit 100 --exclude-drafts --exclude-pre-releases --json tagName --jq '.[].tagName'
    foreach ($existing in $versions) {
        if ($existing -match '^v?(\d+\.\d+\.\d+)$' -and [version]$Matches[1] -ge [version]$version) {
            throw "$existing already published. Refusing to replace or downgrade."
        }
    }
    if ($Prepare) {
        git push "https://github.com/$repo.git" "refs/tags/$tag"
        if ($LASTEXITCODE) { throw 'Could not push tag.' }
        Invoke-LiteCordGitHub workflow run linux.yml -R $repo --ref $tag
        Invoke-LiteCordGitHub workflow run macos.yml -R $repo --ref $tag -f intel=true
        return
    }

    $remote = Invoke-LiteCordGitHub api "repos/$repo/commits/$tag" --jq .sha
    if ($remote -cne $head) { throw 'Remote tag mismatch.' }
    $out = Join-Path $PSScriptRoot "dist\$tag-$([guid]::NewGuid())"
    Get-LiteCordBuild $LinuxRun linux litecord-linux-x86_64 "$out\linux"
    Get-LiteCordBuild $MacRun macos litecord-macos "$out\macos"
    $linux = "$out\linux\LiteCord-$version-linux-x86_64.tar.gz"
    $mac = "$out\macos\LiteCord-$version-macos-universal.dmg"
    $payloads = @($win,$linux,$mac)
    foreach ($path in $payloads) { Test-LiteCordFile $path }

    # Keep /latest/download links working with byte-for-byte copies of the
    # original immutable installers. Only the signed app packages change.
    $installerHashes = [ordered]@{
        'LiteCordSetup-Linux.run' = '22cf83edf865860a580f5676329f0bf2ff88518a847d363eaebfe173ce42539f'
        'LiteCordSetup-macOS.dmg' = '4164b22bc07dfae01d5dbb305a56f8b2a1cdbffc0b88dead8ca3361593048c7c'
        'LiteCordSetup.exe' = 'bcfd3b0676c4cbd07142f30aae6a91c8de0214f512b6167d1d054dd12293d1ed'
    }
    $fixed = Join-Path $out 'installers'
    New-Item -ItemType Directory -Path $fixed -Force | Out-Null
    $installers = foreach ($name in $installerHashes.Keys) {
        Invoke-LiteCordGitHub release download v1.2.2 -R $repo -p $name -D $fixed | Out-Null
        $path = Join-Path $fixed $name
        if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $installerHashes[$name]) {
            throw "Permanent installer changed: $name. Stopping before publication."
        }
        $path
    }
    if ($CheckOnly) { Write-Output "Validated all three builds of $tag. Nothing signed or published."; return }

    $assets = @()
    foreach ($path in $payloads) {
        & $sign sign $path $version
        if ($LASTEXITCODE) { throw "Signing failed for $path." }
        $assets += @($path,"$path.sha256","$path.sig")
    }
    # Reuse only an identical package release if publishing was interrupted.
    $published = @(Invoke-LiteCordGitHub release list -R $packages --limit 100 --exclude-drafts --json tagName --jq '.[].tagName')
    if ($published -cnotcontains $tag) {
        Invoke-LiteCordGitHub release create $tag -R $packages --title "LiteCord $version packages" --notes "Signed builds for https://github.com/$repo/commit/$head" @assets
    }
    Test-LiteCordRelease $packages $assets
    $base = "https://github.com/$repo/releases/download/v1.2.2"
    $notes = @"
## Install LiteCord

[Windows]($base/LiteCordSetup.exe)  |  [macOS]($base/LiteCordSetup-macOS.dmg)  |  [Linux]($base/LiteCordSetup-Linux.run)

Keep your installer. Each run downloads and verifies the latest stable version.

- **Windows** - Open LiteCordSetup.exe.
- **macOS** - Open the disk image and run LiteCord Setup. Supports Apple Silicon and Intel.
- **Linux x86-64** - Run ``chmod +x LiteCordSetup-Linux.run && ./LiteCordSetup-Linux.run`` in the download folder.

Already using LiteCord with automatic updates enabled? No reinstall is needed. The numbered files, checksums and signatures under Assets let older versions update automatically. [Installation help](https://github.com/$repo/blob/$tag/README.md#download)
"@
    # Clients through 1.2.1 resolve these files on the latest release only.
    # Keep them even if a user skips several versions.
    $installers += $assets
    Invoke-LiteCordGitHub release create $tag -R $repo --verify-tag --latest --title "LiteCord $version" --notes $notes @installers
    Test-LiteCordRelease $repo $installers
    Write-Output "Verified https://github.com/$repo/releases/tag/$tag"
} finally { Pop-Location }
