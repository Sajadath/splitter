# Releasing Splitter

Create an empty GitHub repository and enable Actions. Only source files belong in Git. Keep installers and archives in Releases.

1. Commit to main. Match the version in Cargo.toml, Cargo.lock and assets/app.rc.
2. Push main and a matching version tag (for example v0.4.0).
3. Review the Windows release workflow. A manual run builds artifacts without publishing. A tag push creates a draft with the setup EXE, portable ZIP, both component updates and SHA256SUMS.txt.
4. Test the draft on a clean Windows x64 machine, including the no-WebView2 path, administrator routing, tray, upgrade and uninstall.
5. Check bundled license notices, source availability and redistribution terms before publishing. Sign production binaries with your trusted Windows certificate before generating final checksums. The default build is unsigned.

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
