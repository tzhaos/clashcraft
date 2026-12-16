# ClashCraft

Pure-Rust native desktop network proxy workbench powered by **Mihomo (Clash Meta)**, crafted in **Apple SwiftUI / Xcode (macOS Sonoma)** design language for Windows.

## Highlights

- **Built-in Mihomo (Clash Meta) Kernel**: Ships with the official verified `mihomo.exe` kernel out-of-the-box — zero external download or setup required.
- **Classic SwiftUI / Xcode Instrument UI**: Full-height Navigator sidebar (`NavigationSplitView`), Xcode unified toolbar with center live Activity LCD pill (`● Mihomo Ready · Active Profile · ↑ / ↓`), inset grouped `Form(.grouped)` cards, authentic SwiftUI pill toggles, segmented pickers, and Apple focus rings — crisp and clean (non-Liquid-Glass).
- **Complete 7-View Proxy Workbench**:
  1. **Overview**: Dashboard quick toggles (System Proxy & TUN), active subscription quota, live Xcode Instruments dual-series throughput curve, and gateway controls.
  2. **Proxies**: Collapsible policy groups, one-click group latency testing, and semantic delay badges (`Green / Orange / Red`).
  3. **Profiles**: Remote Clash subscription URLs (`Subscription-Userinfo` quota & expiry) and local YAML profile management with atomic rollback protection.
  4. **Connections**: Real-time active socket inspector with instant filtering and one-click connection termination.
  5. **Rules**: Fast searchable routing rule table.
  6. **Logs**: Xcode Debug Console log stream viewer with severity filtering (`Info / Warning / Error`).
  7. **Settings**: Language (`System / 简体中文 / English`), Appearance (`System / Light / Dark`), Tray & Sign-in Autostart, Mixed Port, LAN sharing, and Latency Test URL.
- **Zero-Drop Tray Resident & WinINet Safety**: Closing the window hides seamlessly to the system tray without interrupting active proxy connections; quitting restores the pre-takeover Windows `WinINet` proxy snapshot automatically.
- **Standalone Data Directory**: Stores all configuration, profiles, and managed `mihomo.exe` in `%LOCALAPPDATA%\ClashCraft` (or `<exe_dir>\data` in portable mode).
