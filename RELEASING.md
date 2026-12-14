# Releasing Splitter

A normal push to `main` updates the source only. Pushing a new `v*` tag runs [Windows release](.github/workflows/release.yml). If the tests and packaging pass, it creates a **draft** with the installer, portable ZIP, two update packages and checksums. A manual workflow run on a branch only builds artifacts.

## Prepare a release

Example: replace 0.6.5 below with the next unused, higher version. Start on main with your feature changes committed. Set the package version in Cargo.toml to 0.6.5 and update both numeric versions (0,6,5,0) and both string versions (0.6.5) in assets/app.rc.

Run each command from the repository root in PowerShell. Stop if any step fails.

```powershell
cargo test --release
git add Cargo.toml Cargo.lock assets/app.rc
git diff --cached
git commit -m "Release Splitter v0.6.5"
git tag v0.6.5
git push --atomic origin main refs/tags/v0.6.5
```

Cargo refreshes Cargo.lock. Check [Actions](https://github.com/Sajadath/splitter/actions/workflows/release.yml) for a successful run on the exact tag. Do not move or reuse a published tag.

## Publish the draft

1. Test the draft on a clean Windows x64 machine, including the no-WebView2 path, administrator routing, tray, upgrade and uninstall.
2. Check bundled license notices, source availability and redistribution terms before publishing. Sign production binaries with your trusted Windows certificate before generating final checksums. The default build is unsigned.

3. Open [Releases](https://github.com/Sajadath/splitter/releases), edit the matching draft, add release notes, keep prerelease off, mark it latest and click **Publish release**. Never rename the attached files.
4. Confirm [the latest release](https://github.com/Sajadath/splitter/releases/latest) points to the new tag. Only a newer public stable release will appear in Splitter.

Alternatively, use [GitHub CLI](https://cli.github.com/manual/gh_release_edit) instead of the browser for step 3. Run `gh auth login` once. After reviewing the draft and assets:

```powershell
gh release view v0.6.5 --repo Sajadath/splitter
gh release edit v0.6.5 --repo Sajadath/splitter --draft=false --latest
```

## Local checks

Run from the project root in PowerShell 7 with stable Rust MSVC, Visual Studio C++ Build Tools and Windows SDK.

```powershell
./package.ps1
./tests/installer.ps1
./tests/updates.ps1
./tests/tray.ps1 release/Splitter/Splitter.exe
```

The installer smoke test installs into a temporary per-user directory, compares all six files and uninstalls. Use a clean account. For the optional real-network test, connect two usable adapters and run `cargo test --release --locked -- --include-ignored`. This opens TCP connections to 1.1.1.1:443.

For manual publication upload SHA256SUMS.txt and the four artifacts listed inside it. Keep the exact names of both Splitter-Update packages. The app-only package uses the first 16 hexadecimal characters of each bundled engine file's SHA-256 in its filename. Older clients still need Splitter-Setup.exe. Do not upload old MSIs or local settings.
