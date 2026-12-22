# Changelog

## Unreleased

### Changed
- gpui comes from crates.io (0.3.0) instead of Zed's `main` branch.
- UI crate reorganised into `app/`, `shell/`, `screens/` and `components/`; the 3,400 line `app.rs` is split by responsibility.
- RDP viewer: the 2,850 line `app.rs` is split into `app/` by responsibility (tabs, connection, input, layout, cursor, toolbar, files, dialogs, render, events); the visible session's state is one `Session` value instead of 30 fields copied on every tab switch.
- One `Button`, one modal scaffold, shared `badge`, `card`, `page_header`, `segmented` and `stat_card` replace per-screen copies.
- Sidebar is generated from the tables in `navigation.rs`, with live counters and a user dock.
- Connections and Sessions screens use the card and badge design.

### Added
- RDP viewer: drag a tab out of the bar to give it its own window, or drop it on another window's tabs to move it there (also in the ⋯ menu). The session keeps running.
- Vault screen (saved connection passwords, lock/unlock, forget) and Custom Clients screen.
- `nexdesk-core::clients` and `nexdesk-core::paths`.


All notable changes are listed here, newest first. Format: [Keep a Changelog](https://keepachangelog.com/), versions follow [SemVer](https://semver.org/).

## [Unreleased]
### Added
- `nexdesk --connect <NAME>` (also `-c`, `--connect=NAME`): opens the saved connection NAME and shows its password prompt (or connects at once when the unlocked vault holds the password). If a manager is already open it is asked to do this over the local focus socket (`connect <NAME>` message: only a name, never a password) and the new process exits. For launchers such as Aujar's `rdp <name>`. `nexdesk --help` lists the options; unknown arguments are now an error instead of being ignored.
- Vector (SVG path) icons in the native viewer header and chat; chat has a send button. Remote Control page of the manager redesigned: cards with icons, status pill, ID box, chat bubbles, new SVG icons.
- Native viewer window now looks and behaves like the RDP viewer: own header with traffic-light buttons, connection tab and icon tools (Ctrl+Alt+Del, copy screen, 1:1, pause/resume control, chat), drag to move, double-click to maximise, resize from the edges, floating pin-able bar in full screen. `--native-frame` keeps the system title bar.
### Fixed
- Native remote control lagged by seconds under load: the agent now sends at most 3 screen updates ahead (the viewer acknowledges each one after drawing it) and skips to the newest picture instead of queueing old ones; tile decoding in the viewer is faster; each frame is written in one system call. The window title shows the measured delay.
- Native viewer on your own computer: control is now refused (and starts off) because the remote pointer is your real pointer, which made the mouse unable to leave the window and clicks, chat and shortcuts miss. Detected by the agent's fingerprint, so an ID through a relay is recognised too. `--allow-local-control` overrides for testing.
- Native viewer: the full-screen toolbar could not be reached (a 2 px gap between the reveal zone and the bar closed it again); chat typing now uses the text the keyboard produces (works with any layout or input method).
- Relay access key: `nexdesk-relay --key-file` (or `NEXDESK_RELAY_KEY`) limits the relay to agents and viewers that know the key (HMAC challenge-response, replay-safe). Dockerfile for self-hosting: `packaging/docker/Dockerfile.relay`.
- Native remote control: agent and viewer, connect by ID through a relay, file transfer, chat, Wayland sharing (portal + PipeWire).
- Viewer overlay redesign, control toggle (Ctrl+Alt+G), chat panel.
- Platform backends layout (`platform/`), portable clipboard, key map, per-OS paths.
- Repository restructure: `apps/`, `crates/`, `docs/{product,architecture,security,adr}`, fuzz targets, CI.
