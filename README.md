# Splitter for Windows x64

Send game traffic over one connection and downloads over another. Splitter shows live network usage and lets you assign running apps to Wi-Fi, Ethernet or USB tethering.

## Install
Download **Splitter-Setup.exe** from GitHub Releases. Close older versions first. If you installed the legacy MSI, remove it in Windows Settings first. The setup wizard includes the WebView2 offline installer and creates a Start menu shortcut. The unsigned installer may trigger Windows SmartScreen.

For portable use, extract Splitter-Portable.zip and run Splitter.exe with the neighboring files intact. This edition needs Microsoft Edge WebView2 preinstalled.

## Using Splitter
Use Run as administrator for network event tracing and routing. Disconnect other tunnels first.
Choose a running app and its adapter. Turn routing on. App rules update live. Splitter closes affected flows to allow reconnection; apps that cannot retry may lose their session. IPv6 remains on Windows.
Minimize to keep routing active in the notification area. Click the tray icon to restore, or right-click to quit. Closing stops routing but retains assignments. Reset stops routing and clears
assignments in %LOCALAPPDATA%\Splitter\rules.json.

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

