# Publish LiteCord

The stable release of heyEnvy/LiteCord is the single version pointer. Only attach
LiteCordSetup.exe, LiteCordSetup-macOS.dmg and LiteCordSetup-Linux.run. GitHub adds
its own source archives and attestation. Keep the public packages repository
heyEnvy/LiteCord-packages under the same owner with a default branch and immutable
releases enabled. Never upload the private update key to GitHub.

## First release after 1.2.1

The original Windows web installer and older clients hardcode the old download paths.
The default three-file release requires those users to download a new installer once.
For a gradual migration, optionally use `-Bridge` on the first release to also attach
the legacy files. Leave it as Latest long enough for installed copies to update, then
publish the next version normally. Anyone who skips the transition still needs the
new installer once. Keep the previous immutable releases intact.

## Release from the maintainer's Windows account

1. Merge the reviewed changes. Update the workspace version and lockfile for each new
   release. Use a clean checkout of that commit, with GitHub CLI signed in and the
   original DPAPI-protected signing key present. Run the Windows build and tests.
2. Tag that same commit and start both read-only GitHub Actions builds.

   ```powershell
   .\build-installer.cmd
   cargo test --locked -p litecord-setup
   git tag -a v1.2.2 -m "LiteCord 1.2.2"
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
