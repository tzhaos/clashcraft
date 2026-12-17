# ClashCraft

Pure-Rust native desktop network proxy client powered by **Mihomo (Clash Meta)** for Windows.

## Highlights

- **Built-in Mihomo (Clash Meta) Kernel**: Ships with the official verified `mihomo.exe` kernel out-of-the-box — zero external download or setup required.
- **Clean Native Desktop UI**: Collapsible sidebar (expanded, icon rail, hidden), unified page header, grouped form cards, pill toggles, segmented controls, and crisp focus rings in Light and Dark themes.
- **Complete 8-View Proxy Workbench**:
  1. **Overview**: Quick toggles (System Proxy & TUN), routing mode switcher, active subscription quota, compact throughput strip, and quick node switcher.
  2. **Nodes**: Policy groups, streaming group latency testing, region filtering, and delay badges (`Green / Orange / Red`).
  3. **Subscriptions**: Remote Clash subscription URLs (`Subscription-Userinfo` quota & expiry) and local YAML profile management with list/grid views, drag-and-drop reordering, and atomic rollback protection.
  4. **Connections**: Real-time active socket inspector with instant filtering and one-click connection termination.
  5. **Rules**: Priority custom rules (with drag-and-drop reordering) and searchable routing rule table.
  6. **Logs**: Real-time log stream viewer with severity filtering (`Info / Warning / Error`).
  7. **Network Analysis**: On-demand layered diagnosis covering local settings, direct network reachability, and subscription/node health, with possible causes, suggestions, and one-click repairs.
  8. **Settings**: Language (`System / 简体中文 / English`), Appearance (`System / Light / Dark`), Tray & Sign-in Autostart, Mixed Port, LAN sharing, Unified Delay, and Latency Test URL.
- **Zero-Drop Tray Resident & WinINet Safety**: Closing the window hides seamlessly to the system tray without interrupting active proxy connections; quitting restores the pre-takeover Windows `WinINet` proxy snapshot automatically.
- **CLI & MCP Server**: Includes `clashcraft-cli` with JSON output and a stdio MCP server (`clashcraft-cli mcp`) for automation and AI-assisted control.
- **Standalone Data Directory**: Stores all configuration, profiles, and managed `mihomo.exe` in `%LOCALAPPDATA%\ClashCraft` (or `<exe_dir>\data` in portable mode).
