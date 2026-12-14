# Splitter for Windows x64

Send game traffic over one connection and downloads over another. Splitter shows live network usage and lets you assign running apps to Wi-Fi, Ethernet or USB tethering.

## Install
[Download Windows setup](https://github.com/Sajadath/splitter/releases/latest/download/Splitter-Setup.exe) or [get the portable ZIP](https://github.com/Sajadath/splitter/releases/latest/download/Splitter-Portable.zip). Close older versions first. If you installed the legacy MSI, remove it in Windows Settings first. The setup wizard includes the WebView2 offline installer and creates a Start menu shortcut. The unsigned installer may trigger Windows SmartScreen.

For portable use, extract Splitter-Portable.zip and run Splitter.exe with the neighboring files intact. This edition needs Microsoft Edge WebView2 preinstalled.

## Using Splitter
Splitter requests Windows administrator approval at launch for network event tracing and routing. Disconnect other tunnels first.
Choose a running app and its adapter. Turn routing on. App rules update live. Splitter closes affected flows to allow reconnection; apps that cannot retry may lose their session. IPv6 remains on Windows.
Minimize to keep routing active in the notification area. Click the tray icon to restore, or right-click to quit. Closing stops routing but retains assignments. Reset stops routing and clears
assignments in %LOCALAPPDATA%\Splitter\settings.json.

## Updating

On launch, Splitter checks the public GitHub Releases API in the background unless disabled in Settings. When a newer stable release is available, use Update in the header or Settings. Both show download progress inside Splitter. After the SHA-256 check passes, Restart & Apply stops routing, installs the update and reopens Splitter. This may interrupt active connections. The next launch removes completed update installers and abandoned partial downloads. If GitHub is unavailable, retry from Settings.

## Network tests

**Combine** pauses all app rules and limits. Choose all available networks or a subset. New captured IPv4 TCP connections rotate between selected adapters, retrying another on connect failure. UDP uses the first available selection. Multiple simultaneous downloads or segmented transfers can use more than one link; single connections cannot exceed one link's capacity. Changes to the active pool can interrupt sessions. With no usable selection the tunnel stops and Windows routing resumes until a link returns.

Run tests individually or simultaneously. A full speed test transfers approximately 2.5 MB per adapter. ICMP replies can be filtered. Speed tests contact Cloudflare or a selected LibreSpeed server. Health checks use TCP probes to 1.1.1.1 and 8.8.8.8 and can be disabled.

The list shows connected adapters with a gateway, not a guarantee of internet reachability.
USB tethering may appear as Ethernet. Rules follow the adapter, not a Wi-Fi SSID.
Offline assignments fall back to default routing, which can consume metered data.
Routing uses a temporary system-wide TUN and local direct TCP/UDP forwarding. It is not a kill switch.
Changing the adapter list rebuilds the tunnel. The Active label reports the engine selection for observed flows. DNS and traffic from separate helper processes
may use the default connection. Protected processes, some games and VPNs may be incompatible.
ETW rates include local traffic, can miss events, and need not match adapter totals.
Do not use multiple instances.

## Build

Windows x64 with MSVC Build Tools, Windows SDK and stable Rust: run ./package.ps1 from
PowerShell 7 in this directory. Packaging downloads the engine and WebView2, and installs the Inno Setup compiler for the current user under target/inno. See RELEASING.md in the source repository for testing and publishing.
The UI embeds Lucide icons (see LICENSE-Lucide.txt). Routing uses unmodified sing-box 1.14.9;
license included alongside Splitter.exe. Upstream source: https://github.com/SagerNet/sing-box/tree/v1.14.9

