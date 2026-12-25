# Publish the Windows release from a tested, tagged checkout under the maintainer's account.
[CmdletBinding()]
param([switch]$CheckOnly)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    $repo = 'heyEnvy/LiteCord'
    $safe = 'safe.directory=' + $PSScriptRoot.Replace('\','/')
    $version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
    if (!$version) { throw 'Missing workspace version.' }
    $tag = "v$version"
    $branch = "release/$version"
    $head = git -c $safe rev-parse HEAD
    if ($LASTEXITCODE -or !$head) { throw 'Cannot identify the release commit.' }
    $tagged = git -c $safe rev-parse "$tag^{commit}"
    if ($LASTEXITCODE -or $tagged -ne $head) { throw 'The release tag must point to HEAD.' }
    $ref = git -c $safe rev-parse "refs/heads/$branch"
    if ($LASTEXITCODE -or $ref -ne $head) { throw 'Wrong release branch.' }
    git -c $safe diff --quiet HEAD --
    if ($LASTEXITCODE) { throw 'Tracked files changed after the release commit.' }
    $web = 'dist\LiteCordSetup.exe'
    $package = "dist\LiteCordSetup-$version.exe"
    foreach ($file in $web,$package) {
        $hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
        if ($hash -ne ((Get-Content "$file.sha256" -Raw).Trim() -split '\s+')[0]) { throw "Checksum mismatch for $file" }
        if ((Get-Item $file).VersionInfo.ProductVersion -ne $version) { throw "Unexpected version in $file" }
    }
    $sign = Join-Path $PSScriptRoot 'target\release\litecord-sign.exe'
    if (!(Test-Path -LiteralPath $sign)) { throw 'Build the installer before publishing.' }
    if ($CheckOnly) { Write-Output "Local checks passed for $tag"; return }
    gh auth status --hostname github.com
    if ($LASTEXITCODE) { throw 'Sign into GitHub CLI with gh auth login first.' }
    $latest = gh release list -R $repo --limit 100 --exclude-drafts --exclude-pre-releases --json tagName --jq '.[].tagName'
    if ($LASTEXITCODE) { throw 'Could not check published releases.' }
    foreach ($existing in $latest) {
        if ($existing -match '^v?(\d+\.\d+\.\d+)$' -and [version]$Matches[1] -ge [version]$version) {
            throw "Release $existing is already published. Stopping to avoid replacing or downgrading it."
        }
    }
    & $sign sign $package $version
    if ($LASTEXITCODE) { throw 'Signing failed. The update has not been published.' }
    git -c $safe push --atomic "https://github.com/$repo.git" "refs/heads/$branch" "refs/tags/$tag"
    if ($LASTEXITCODE) { throw 'Could not push the branch and tag.' }
    $assets = @($web,"$web.sha256",$package,"$package.sha256","$package.sig")
    $notes = "Windows users can keep using LiteCord. Automatic updates apply on restart. For a new installation, download [LiteCordSetup.exe](https://github.com/$repo/releases/latest/download/LiteCordSetup.exe)."
    if ($version -eq '1.2.1') { $notes = "Fixes Discord 403 errors when sending messages on Windows. $notes" }
    gh release create $tag -R $repo --verify-tag --latest --title "LiteCord $version" --notes $notes @assets
    if ($LASTEXITCODE) { throw 'Release creation failed. Check GitHub for a partial draft before retrying.' }
    gh release view $tag -R $repo --json url,isDraft,assets --jq '{url,isDraft,files:[.assets[].name]}'
    if ($LASTEXITCODE) { throw 'Could not verify the published release.' }
} finally {
    Pop-Location
}
