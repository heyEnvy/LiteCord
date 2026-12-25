# Publish LiteCord

The stable release of heyEnvy/LiteCord is the single version pointer. Feature three downloads in the release notes and README, one per platform.
Keep all three signed versioned packages and their checksum and signature files
on every stable release too. Clients through 1.2.1 look for those nine files on
the latest release, even if they skipped several versions. GitHub lists them
under Assets alongside the three installers and its own generated archives.

New clients use heyEnvy/LiteCord-packages for the same nine files. Keep this
repository public with a default branch and immutable releases enabled. Never
upload the private update key to GitHub.

## Permanent installers

Use the three original online installers from v1.2.2 for every app version.
They resolve the latest stable version when opened. The publisher checks their
SHA-256 hashes and attaches identical copies so older latest-download links
keep working. The numbered Windows EXE is an update payload for the app.
Do not replace it with the online installer.

## Release from the maintainer's Windows account

1. Merge the reviewed changes. Update the workspace version and lockfile for each new
   release. Use a clean checkout of that commit, with GitHub CLI signed in and the
   original DPAPI-protected signing key present. Run the Windows build and tests.
2. Tag that same commit and start both read-only GitHub Actions builds.

   ```powershell
   .\build-installer.cmd
   cargo test --locked -p litecord-setup
   git tag -a v1.2.3 -m "LiteCord 1.2.3"  # Example only. Use the actual new version.
   .\publish-release.ps1 -Prepare
   gh run list -R heyEnvy/LiteCord --commit (git rev-parse HEAD)
   ```

3. Check both jobs and the macOS smoke-test screenshots. Use the numeric run IDs
   for Linux and macOS with the commands below. The check downloads fresh artifacts,
   checks the workflow identity, commit, success status and local checksums. Inspect
   the files before publishing. Replace the example numbers with the actual IDs.

   ```powershell
   .\publish-release.ps1 -LinuxRun 123 -MacRun 456 -CheckOnly
   .\publish-release.ps1 -LinuxRun 123 -MacRun 456
   ```

The publisher signs each payload locally and checks GitHub's uploaded SHA-256 digests
before publishing the installers. A failed package upload must never advance Latest.
If interrupted, inspect any drafts and the existing tags before retrying. The script
can reuse an identical published package release. It never replaces a stable release.
Run the package-manager workflow after publication to refresh Scoop and winget.

Test all three downloads on fresh accounts and run the previous installer again after
each release. Check launch, settings retention, update and clean uninstall. On macOS
test Intel and Apple Silicon. On Linux test x86-64 with WebKitGTK 4.1.
