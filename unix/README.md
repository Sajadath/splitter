# Splitter for Linux and macOS: 0.7.0 alpha 1

This is a **testing preview**, not a production replacement for the Windows release. Use a test machine, not a remote connection you rely on. Routing changes system-wide IPv4 routes and can disconnect existing sessions. Disconnect VPNs first. Only run one instance.

## Downloads and launch

- **Ubuntu 24.04, x86-64**: in the download directory run `sudo apt install ./Splitter-ubuntu-amd64.deb`. Open Splitter Preview from the applications menu or run `/opt/splitter/launch`.
- **macOS 15, Apple silicon**: choose `Splitter-darwin-arm64.pkg`.
- **macOS 15, Intel**: choose `Splitter-darwin-amd64.pkg`.

The Mac packages do not have Apple Developer ID signing or notarization. macOS may block installation. Do not disable system security features. The Linux package is also unsigned. Compare your download with SHA256SUMS.txt using `shasum -a 256 filename`.

Open **Applications > Splitter** on Mac or run `/opt/splitter/splitter` on Linux to monitor adapters, configure rules and test connections without routing privileges. To enable routing, quit that window and run the following command from Terminal as a **normal user**:

```sh
/opt/splitter/launch
```

The launcher requests sudo authorization for a separate routing process. Leave the terminal open. Do not start the desktop as root. Select a running executable and an adapter, save the rule and turn on Splitter. Use Combine instead to spread new TCP connections over selected adapters. Turn routing off before closing.

## Coverage and limits

- CI builds, installs and checks the dashboard and routing configuration on Ubuntu 24.04 and both Mac architectures. The Ubuntu networking test uses two isolated virtual gateways for per-app routing, Combine and restoring the default route. Physical multi-adapter tests and live macOS routing remain unverified.
- Rules use executable paths. Apps using helper processes may need multiple rules. Changes can rebuild the tunnel. Combine balances connections, not a single stream.
- IPv6, local/private traffic and some DNS traffic remain outside per-app routing. This is not a kill switch. Detection is based on IPv4 addresses, not internet reachability. A disconnected route can fall back to a metered link.
- Per-app traffic counters, process icons, health probes, tray controls, start at login and automatic updates are not included. Adapter charts and manual tests are available. Install a newer package manually.
- Quit before uninstalling. On Ubuntu run `sudo apt remove splitter-preview`. On Mac remove Splitter.app from Applications and the installed Splitter directory at `/opt/splitter`. Settings remain under `~/.config/splitter`.

## Source

The Rust desktop uses Tao, Wry, libcurl and the shared Splitter UI, profiles and TCP relays. See [the build workflow](https://github.com/Sajadath/splitter/blob/preview-0.7.0-alpha.1/.github/workflows/unix.yml) for dependencies and native tests. Packages include [sing-box 1.14.9](https://github.com/SagerNet/sing-box/tree/v1.14.9) and license notices in `/opt/splitter`.

