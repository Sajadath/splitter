<p align="center">
  <img src="assets/Splitter.png" width="80" height="80" alt="">
</p>

<h1 align="center">Splitter</h1>

<p align="center">
  Choose which internet connection each Windows app uses.<br>
  Keep your game on Ethernet while your downloads run over Wi-Fi.
</p>

<p align="center">
  <a href="https://github.com/Sajadath/splitter/releases/latest/download/Splitter-Setup.exe"><strong>Download for Windows x64</strong></a>
  &nbsp; · &nbsp;
  <a href="https://github.com/Sajadath/splitter/releases/latest/download/Splitter-Portable.zip">Portable ZIP</a>
  &nbsp; · &nbsp;
  <a href="https://github.com/Sajadath/splitter/releases/latest">Release notes</a>
</p>

![Splitter showing a game on Ethernet and a download manager on Wi-Fi, with live traffic charts for both adapters](assets/dashboard.png)

*Dashboard preview with sample apps and traffic.*

## Linux and macOS preview

[Download the Ubuntu 24.04 and macOS 15 preview](https://github.com/Sajadath/splitter/releases/tag/preview-0.7.0-alpha.1) for testing. These packages are unsigned. Live macOS routing has not been verified across physical adapters. See the [platform guide](unix/README.md) for launch instructions, test coverage and limitations. Windows remains the stable release.

## Choose how to use your connections

| Your goal | Where to start |
| --- | --- |
| Keep a large download off your gaming connection | **Running**: assign each app to a different adapter. |
| Use multiple connections for a segmented download | **Combine**: select two or more adapters and turn on the power button. |
| Find the best connection for a call or game | **Test Network**: compare ping, jitter and packet loss on the same server. |

## Install

Splitter runs on **Windows 10 version 1809 or later and Windows 11 (x64)**. It requests administrator access at launch to monitor network traffic and manage routing.

- **[Offline installer](https://github.com/Sajadath/splitter/releases/latest/download/Splitter-Setup.exe)**: includes the Microsoft Edge WebView2 Runtime and creates a Start menu shortcut.
- **[Portable ZIP](https://github.com/Sajadath/splitter/releases/latest/download/Splitter-Portable.zip)**: requires WebView2. Extract the entire archive and run `Splitter.exe` alongside the other files.

Quit any running copy before installing. If you used the legacy MSI, uninstall it first in Windows Settings. Builds are unsigned, so Windows SmartScreen may display a warning. Each [release](https://github.com/Sajadath/splitter/releases/latest) includes a `SHA256SUMS.txt` file.

## Route apps separately

1. Connect Ethernet and Wi-Fi, then open Splitter. Disconnect other VPN tunnels before enabling routing.
2. In **Running**, select your game, set **Network** to **Ethernet**, and choose **Save rule**.
3. Select your download manager and assign it to **Wi-Fi**. Leave **Other apps** set to **Windows** to keep their default routing.
4. Click the power button in the footer. Start a download and check the **Active** label and adapter charts.

Rules take effect without restarting the app. A route change can interrupt existing sessions while apps reconnect. Rules follow the adapter, not the Wi-Fi network name. USB tethering may appear as Ethernet.

### Fine-tune a rule

| Setting | What it does |
| --- | --- |
| **Backup** | Uses a second adapter if the preferred connection becomes unavailable. |
| **Strict IPv4 routing** | Rejects the app's captured IPv4 traffic when neither selected adapter is available. Without this, traffic may fall back to a metered connection. |
| **TCP limits** | Caps download and upload separately in KB/s. Zero means unlimited. UDP is unaffected. |
| **Expires** | Removes a temporary rule after a duration in seconds, minutes or hours. |

Use **profiles** to switch between sets of rules. Star frequently used apps to keep them in **Favorites**, or filter the running list to show only apps with recent traffic.

## Combine networks

Open **Combine**, choose **All available** or select individual adapters, then click the power button. Splitter pauses per-app rules and limits, including strict rules. It distributes new IPv4 TCP connections across the selected adapters and retries another adapter if a connection fails. UDP uses the first available selection.

**Combine shares work across connections.** For example, a download manager using multiple parallel transfers can use both a 5 Mbps link and a 2 Mbps link. A single TCP connection still uses one adapter, and 7 Mbps is not guaranteed.

Splitter tracks adapters as they connect and disconnect. Changing the active set can interrupt sessions. If no selected adapter is usable, Windows routing resumes until a selected connection returns.

## Compare networks

In **Test Network**, choose a destination and select **Run** on one adapter or **Run all** to test them together. Use Cloudflare or a LibreSpeed server for throughput, or enter a custom host for latency and packet loss. A full speed test transfers about **2.5 MB per adapter**.

A server may filter ping requests even when downloads work. For a fair comparison, use the same destination and pause unrelated transfers. Optional internet health checks make TCP connections to `1.1.1.1` and `8.8.8.8` on port 443.

## Updates and controls

- **Update in place:** Splitter checks GitHub for stable releases at launch unless disabled in Settings. Choose **Update** in the header or Settings to download inside the app. Starting with v0.6.3, Splitter selects a small app package when the installed routing binaries match. Otherwise it requests the engine bundle, falling back to the offline installer for older releases. After SHA-256 verification, **Restart & Apply** stops routing and closes Splitter. A separate progress window shows installation before Splitter reopens. The next launch removes used installers and abandoned partial downloads.
- **Keep routing in the background:** enable **Close window to tray** in Settings. Click the tray icon to restore the window. Choose **Quit** from the tray menu to stop routing and keep your rules.
- **Start over:** **Reset rules** removes assignments across profiles. **Settings > Reset all** also clears preferences and favorites. Settings are stored in `%LOCALAPPDATA%\Splitter\settings.json`.

> [!IMPORTANT]
> Splitter routes captured IPv4 traffic through a temporary system-wide virtual adapter. It is not a kill switch. Windows still handles IPv6, and DNS or separate helper processes may use the default connection. Some protected apps, games and VPNs may be incompatible. Per-app counters can include local traffic and may differ from adapter totals.

## Build from source

Splitter uses Rust, Windows network APIs and Event Tracing for Windows (ETW). The interface is embedded HTML, CSS and JavaScript rendered by WebView2 through Wry. No Node.js runtime is required.

On Windows x64, install stable Rust with the MSVC toolchain, Visual Studio C++ Build Tools, the Windows SDK and PowerShell 7. From the repository root:

```powershell
cargo test --locked --release
./package.ps1
```

Packaging downloads the routing engine, WebView2 installer and Inno Setup compiler as needed. The installer, portable ZIP and checksums are written to `release/`. See [RELEASING.md](RELEASING.md) for smoke tests and publishing.

Routing uses [sing-box 1.14.9](https://github.com/SagerNet/sing-box/tree/v1.14.9), distributed unmodified with its license alongside the executable. The interface uses [Lucide icons](LICENSE-Lucide.txt).

[Report an issue](https://github.com/Sajadath/splitter/issues/new) with your Splitter version, Windows version, adapter types and steps to reproduce. Redact personal paths and network addresses from screenshots.

