# NexDesk feature matrix

Status legend
* **Done** – implemented and covered by tests or verified on a real machine.
* **Done (unverified)** – implemented, compiles, not yet exercised against a real server / display.
* **Planned P1/P2/P3/P4** – scheduled in `docs/ROADMAP.md` (phase number).
* **Blocked** – needs something outside this repo (IronRDP feature, server component, infrastructure).
* **Out of scope** – deliberately not built (reason given).

Feasibility column: **Easy** (days, client only) · **Medium** (1–3 weeks) · **Hard** (a month+, or protocol work) · **Infra** (needs a server we would have to run).

## 1. What exists today

| Area | Typical RDP client | NexDesk | Notes |
|---|---|---|---|
| Saved connections (.rdp compatible) | yes | **Done** | New / Edit / Duplicate / Delete, `.rdp` import |
| Manager UI in GNOME Files / macOS style | n/a | **Done (unverified)** | rounded window, red/yellow/green dots, header bar with sidebar toggle, back/forward, path pill, search, grid/list switch; collapsible icon sidebar; double-click to connect. Compile-checked only; not rendered here |
| Themes: Midnight (deep navy, default), Graphite (GNOME Files grey), Light; vector icons | n/a | **Done (unverified UI)** | switch live in Preferences; icons are embedded SVGs tinted per theme, so they stay readable on dark and light |
| Preferences page + header "⋯" menu (Preferences, Keyboard Shortcuts, About) | yes | **Done (unverified UI)** | saved in `~/.config/nexdesk/settings`: theme, sidebar, default speed, full screen, key capture, drop auto-paste, system title bar, certificate policy. Applies to the next session |
| Logs: Connection / File / Alarm / Console (sidebar group) | partial | **Done** | `~/.local/share/nexdesk/logs/*.log`, 2 MiB rotation, mode 0600. Connection = started/connected/failed/ended with duration; File = copies offered/downloaded/failed; Alarm = untrusted or changed certificate, user decisions, insecure mode; Console = engine output. No passwords, clipboard text or file contents are ever logged. Search filter; tables draw 50 rows per page (pager below) so long logs stay responsive; row selection with a Bulk Actions menu (select all, copy / export selected as CSV, connect again, delete selected entries); alarms can be dismissed one by one or acknowledged together; console commands `help`, `status`, `version`, `ping <host>`, `probe` run network checks off the UI thread. Every list screen can be ordered from the header sort button (connections, devices, sessions, address-book hosts, clients, vault, each log) |
| Devices page (per computer: last activity, session count, certificate pinned, Connect, Forget key) | no | **Done (unverified UI)** | derived from saved connections plus the connection log; "online" probing is **Planned P2** |
| Address Books (named groups of connections: create, add, remove, delete, connect) | no | **Done (unverified UI)** | local file `~/.config/nexdesk/addressbooks`; renames/deletes of connections keep books consistent. Sharing/sync between users needs a server: out of scope for now |
| Session window header bar (same dots, drag, double-click maximise, edge resize, pointer cursors) | no | **Done (unverified)** | windowed mode draws its own 40 px header; `--native-frame` restores the system title bar. Full screen keeps the auto-hide pill |
| Connection speed preset (LAN / Balanced / Slow network) | yes | **Done** | also changeable during a session: ⋯ menu → Image quality (Best quality / Balanced / Low bandwidth and Automatic / Sharp text / Smooth motion); the session reconnects with it (end-to-end tested), for this session only. Per connection, saved as mstsc `connection type`. Balanced: no wallpaper, menu animations, full-window drag. Slow: also no themes/cursor effects and 16-bit colour (about half the bitmap data) |
| Process isolation per session | no | **Done** | engine crash cannot take down the manager |
| Passwords never on disk, zeroized | keyring | **Done** | handed over by environment, not argv |
| Full screen + `Ctrl+Alt+Break` | yes | **Done** | |
| In-session floating toolbar (min / restore / close / pin) | yes | **Done** | Adwaita-style pill, auto-hide, pin |
| Super / Alt+Tab to remote (X11 + Wayland) | partial | **Done (unverified)** | XInput2 grab / shortcuts-inhibit |
| Server cursor shapes | yes | **Done** | |
| Clipboard text + images | yes | **Done** | confirmed by user, both directions |
| Clipboard files and folders, both directions | partial | **Done** | confirmed by user; staged download, streamed upload; end-to-end tested against the test RDP server (files copied here arrive byte for byte; text both ways). Clipboard sync off (or a tab in the background) only stops *new local copies* from being offered: transfers under way, Send and remote → local copies continue, and a paste on the remote cannot read what was copied since |
| Drop files onto session window | yes | **Done** on X11 and native Wayland (Wayland not yet tried on a real desktop) | winit only reports drops on X11, so on Wayland `apps/rdp-viewer/src/wldnd.rs` listens with its own `wl_data_device` on winit's connection and accepts `text/uri-list`. While files are dragged over the window a frame and "Drop to send to <computer>" show; the empty transfer panel is a drop area |
| TLS verification, known hosts, changed-cert warning | yes | **Done** | system roots, else TOFU pinning; policies ask / accept-new / strict / insecure |
| X11 and Wayland | both | **Done** | clipboard through XWayland on Wayland |

## 2. Display and performance

| Feature | Feasibility | Status | How |
|---|---|---|---|
| Dynamic resolution on window resize | Medium | **Done** | IronRDP DisplayControl DVC; per-connection "Resize with the window" (editor → Advanced, `dynamic resolution:i:1`), resizes debounced 150 ms |
| Scaling toggle (1:1 with scrollbars / fit) | Easy | **Done** | toolbar button; edge-scroll panning, slim scroll indicators (`scale::View`) |
| Instant screenshot to `~/Pictures` | Easy | **Done** | toolbar camera; PNG, XDG pictures dir, never overwrites (`shot.rs`) |
| Send Ctrl+Alt+Del / Win+L | Easy | **Done (Win+L unverified)** | Ctrl+Alt+Del: toolbar button + Ctrl+Alt+End. Win+L: ⋯ menu → Lock remote computer |
| Pause session / lock local input | Easy | **Done** | toolbar pause: frozen picture, input blocked |
| Text-priority vs media-priority profile | Medium | **Done (unverified against a server)**: per connection "Picture": Automatic / Sharp text (RemoteFX off, lossy compression off, 32-bit, font smoothing on) / Smooth motion (RemoteFX + lossy, font smoothing off); `.rdp` key `nexdesk optimize:s:text\|motion`, engine `--optimize`. Colour depth is now 16 or 32 only (the engine rejects 24; imported 15/24 map to 16/32) | RDP perf flags (font smoothing, wallpaper, animations), colour depth 16/32, bitmap codec choice. Real "H.264 media mode" depends on RDPEGFX, see below |
| Colour depth / FPS slider | Medium | **Done (unverified against a server)** | editor → Advanced: colour depth by preset / 16 / 24 / 32 (`session bpp`), frame-rate limit none / 15 / 30 / 60 (client-side draw throttle; the stats chip counts drawn frames) |
| Multi-monitor (span or switchable tabs) | Hard | **Planned P3** | DisplayControl multi-monitor layout + one window per monitor |
| H.264 / H.265 (RDPEGFX) | Hard | **Blocked** | depends on IronRDP graphics-pipeline support; track upstream |
| Smooth, sharp picture (no lag, no blur) | Medium | **Done** (measured with `scripts/perf.sh` against the test server, not yet on a real Windows server) | The engine updates one shared picture in place (only the changed area is converted) and tells the window only when it has taken the last picture, so a busy screen no longer queues whole-desktop copies: scrolling in 64x64 tiles at 30 pictures/s, 1280x720: 104 % of a core before, 31 % after. The window opens at the desktop size plus the header in screen pixels and asks for a desktop exactly the size of its picture area, so the picture is shown 1:1; the screen's scale is passed to Windows (`desktop scale factor`). When scaling is still needed (window resized without "resize with window") it is bilinear, over all cores, instead of nearest-neighbour. `NEXDESK_PERF=1` prints drawing times |
| Graphics pipeline (RDPGFX) — needed for GNOME Remote Desktop | Hard | **Done: seen working against a GNOME laptop** (Desktop Sharing; graphics pipeline 10.7, picture shown, session stays up). It first failed because GNOME sends audio on `AUDIO_PLAYBACK_DVC` (a dynamic channel NexDesk declines) and IronRDP ended the session on data for an unknown channel; `vendor/ironrdp-dvc` now drops it with one warning. **Latency** (measured with `NEXDESK_PERF=1`, which logs engine load, graphics frames/s and codec, and input-to-picture time): without a hardware encoder GNOME sends RFX Progressive (up to 3.7 MB/s); with VA-API on the laptop it sends H.264 (AVC444v2, or AVC420 when the connection's Picture is Smooth motion, which halves the encode/decode work). Remaining delays of 0.2–1.5 s come from the GNOME side (1–3 frames/s while sending almost no data, NexDesk ≤ 20 % busy); Remmina side by side shows the same delay | IronRDP upgraded to the session 0.13 / connector 0.12 generation; the engine registers `ironrdp-egfx`. Confirmed against a GNOME laptop that, once the client offers the graphics pipeline, sign-in completes and the server opens the graphics channel (before: it hung 60 s, then hung up). The picture itself is still to be confirmed on that laptop. H.264: built, used when Cisco's OpenH264 is found (`$NEXDESK_OPENH264`, `~/.local/share/nexdesk/openh264/`, or the system library folders; only Cisco's release hashes 2.6.0/2.7.0 load, since only those binaries carry Cisco's patent licence). Then every graphics pipeline version is offered with AVC. Tested with Cisco's 2.7.0 binary: a frame encoded by OpenH264 decodes through NexDesk's decoder with the right size and colours (`NEXDESK_OPENH264=… cargo test -p ironrdp-client --features rustls,clipboard h264`), and a session loads the decoder at connect time. Not yet seen with H.264 from a real server (the test server does not send it). Without the library NexDesk offers graphics pipeline versions 10.0–10.7 with AVC switched off, plus 8.1 and 8.0 (the stock list implied AVC in every 10.x set, so without a decoder only 8.0 would have been sent); decoded codecs: RFX Progressive, RemoteFX, ClearCodec, Planar, Alpha, uncompressed (unit test: all 9 sets are advertised). All end-to-end scenarios pass on the new stack |
| HiDPI / wgpu renderer | Hard | **Planned P3** | 1:1 desktop + scale factor done (above); a GPU renderer would cut the remaining CPU cost of drawing |
| Virtual display driver injection on headless Windows | Hard | **Out of scope** | RDP cannot install drivers. Honest alternative: DisplayControl resolution (P1) plus docs for IddCx virtual display / `Set-DisplayResolution` on the server |
| Single-application streaming (RemoteApp / RAIL) | Hard | **Blocked** | needs RAIL virtual channel, not in IronRDP; server must publish the app |

## 3. Files, clipboard, transfers

| Feature | Feasibility | Status | How |
|---|---|---|---|
| Transfer progress in toolbar (bar, speed, 2 px strip when hidden, done toast) | Medium | **Done (unverified)** | File Transfers panel with per-file progress; while the panel and bar are hidden a 2 px strip along the top shows overall progress; "finished"/"failed" message when it ends |
| Transfers manager (list, pause/resume/cancel, priority, open folder) | Medium | **Done** for downloads: list, per-file **Cancel** (uploads refuse further reads, downloads stop and delete the partial file) and **Pause/Resume for downloads** (end-to-end tested: no chunk requests while paused) (uploads are read by the server, which may give up if held); **Open folder** (panel footer after a Pull: "Saved to ~/Downloads · Open folder", via `xdg-open`); **priority** (unit tested; not yet tried against Windows): every file of a Pull is listed as "Queued" at once, **Next** on a queued row downloads it next and **Cancel** skips it (cancelling the running file also skips only that file now; the rest continue) | queue in `nexdesk-clipboard` (`Transfers::enqueue` / `next_queued` / `prioritize`); CLIPRDR gives single outstanding paste, so queue is serial by protocol; uploads are read by the server in its own order and cannot be reordered |
| Resume after network drop | Hard | **Planned P3** | CLIPRDR has no resume; only possible for *downloads* via ranged `FileContentsRequest` plus a `.state` file; uploads restart. Custom resume protocol is not possible over stock RDP |
| Collision dialog (overwrite / keep both / skip / newer) | Medium | **Done** (end-to-end tested against the test RDP server: Keep both; Windows not yet) | Pull into a folder where names exist asks once: Skip / Keep newer / Keep both (default, Enter) / Replace; Escape skips; no answer in 10 min keeps both. Replace copies next to the target first so a failed copy never loses the existing file. Downloads keep the remote file time, which Keep newer compares. For Linux→Windows, Explorer itself asks |
| Clipboard history (last 5 items) | Medium | **Done (unverified against a server)** | texts that crossed the session in either direction, newest first, memory only (wiped on drop, never logged); ⋯ menu → pick one to put it on the remote clipboard for Ctrl+V, or clear (`history.rs`) |
| Compression (zstd/lz4) | Hard | **Out of scope** | CLIPRDR payload format is fixed by the server; nothing to negotiate. RDP transport compression is separate and already negotiated |
| Drive redirection (RDPDR) | Hard | **Planned P3** | needs IronRDP `rdpdr` backend; Linux folder shared as `\\tsclient\name` |
| Mount remote folder in Nautilus | Hard | **Out of scope** | would need FUSE plus an SMB/RDPDR bridge; use drive redirection instead |
| Drag file *out of* remote onto Linux file manager | Hard | **Out of scope** | not in the RDP protocol; copy + paste works |
| Large-clipboard freeze fix | Easy | **Done** | clipboard engine is its own actor thread, UI never blocks |

## 4. Security and credentials

| Feature | Feasibility | Status | How |
|---|---|---|---|
| Encrypted vault, master password (Argon2id + XChaCha20-Poly1305) | Medium | **Done** (crypto tested; UI unverified) | `nexdesk-core::vault`: 64 MiB / 3-pass Argon2id, random data key wrapped by master password and by recovery key, header + both wraps authenticated, padded body, atomic write, mode 0600, hostile-header limits. Save checkbox in the connect dialog, auto-connect with saved password, Forget password, lock / change master / delete all in Preferences, unlock at start |
| Recovery key | Medium | **Done** (52-character key, shown once, copy button, then typed back: 3 random groups of the 13 must match before the dialog closes; "Show key again" goes back; no close button or Escape) | PDF export is **Planned P2** |
| First-launch wizard (vault vs system keyring) | Easy | **Done (UI unverified)** | first start asks: NexDesk vault (recommended), desktop keyring, or don't save; "Decide later" asks again next start; an existing vault counts as chosen. Settings → Saved passwords switches later and moves saved passwords along |
| GNOME Keyring / KWallet (Secret Service) | Medium | **Done** (tested against GNOME Keyring) | `oo7` (already part of gpui), items labelled "NexDesk: <connection>" with `application=nexdesk`; one worker thread so the window never waits; Settings warns that any program in the session can read an unlocked keyring (`crates/nexdesk-ui/src/keyring.rs`) |
| Plaintext-never rule | Easy | **Done** | passwords not in profiles or `.rdp` files |
| Auto-lock after idle / on session lock | Easy | **Done** | idle auto-lock (Settings → Password vault: never / 5 / 15 / 30 / 60 min, default 15); "Lock with the screen" (default on) watches logind `LockedHint`, else GNOME ScreenSaver (`screenlock.rs`) |
| Zero-trust profile toggle (block clipboard, files, drives) | Easy | **Done** | per-connection "Zero trust": the engine never builds the clipboard backend (text, images, files) and NLA is required; stricter flags in an imported `.rdp` are honoured, never loosened. Admin policy file in P4 |
| TLS only / refuse RDP-security fallback | Easy | **Done** | per-connection `Require NLA`: only CredSSP is offered (`with_credssp(true).with_tls(false)`), so servers without NLA fail negotiation. The session card, the manager's session card and status bar show what the server actually chose (TLS, TLS · NLA), not the setting; the status bar badge shows only while sessions are open. End-to-end tested against the test server with `--nla`: a wrong password is refused with the plain explanation first (no retry loop), the right one connects |
| Find RDP computers on the local subnet | Medium | **Done** | Devices > Scan network: TCP 3389 on own /24 per interface, reverse-DNS names, Add/Connect buttons (`discover.rs`). mDNS/NetBIOS names and non-default ports are future work |
| Pre-connection baseline check | Medium | **Done (tested on error paths; no RDP server reachable during development)** | connection card ⋮ → Check Security: runs `nexdesk-rdp --check host` (no sign-in): what the server picks when offered NLA/TLS, whether it requires NLA, whether it still accepts legacy RDP security, TLS version, certificate validity/expiry, key size, weak signature, and whether it matches the pinned fingerprint (`apps/rdp-viewer/src/check.rs`). Original notes: | cert validity/expiry/key size, TLS version, NLA offered; scanning other people's networks is out of scope (legal and unreliable); the Devices scan below only probes your own subnet on request |
| PAM / polkit unlock of vault | Medium | **Planned P3** | polkit action, fingerprint if the system provides it |
| Audit log (connect, disconnect, clipboard/file events, no content) | Medium | **Done** (unit tested) | `nexdesk-core::audit`: one JSON object per line in `~/.local/share/nexdesk/audit.jsonl` (0600), written by the manager, every session engine and the clipboard engine: connection steps and outcomes, certificate and sign-in alarms, vault events, clipboard text/image copies and file transfers (direction, count and size only, never content or file names), and what the policy changed. NexDesk only appends; each line carries the SHA-256 of the line before it, so `nexdesk-rdp --verify-audit` finds an edited or removed line. A file lock keeps the chain intact with several processes writing; rotates at 8 MiB. `[audit] syslog = true` in the policy also sends every event to the system log (journald) |
| Admin policy file (fleet-wide disable features) | Medium | **Done** (unit tested) | `/etc/nexdesk/policy.toml` (`%ProgramData%\NexDesk\policy.toml` on Windows), fixed path only. `[session]` `clipboard`, `file_transfer`, `sound`, `require_nla`, `zero_trust`, `commands` (before/after commands), `tls` (lowest certificate mode); `[audit]` `syslog`. A policy only makes things stricter. Enforced below the UI: the session engine applies it to every session it starts (including reconnects and sessions started from the command line), the clipboard engine refuses files when `file_transfer = false` (not even offered to the server), and the session manager refuses to run commands. A policy file that exists but cannot be read or has an invalid line fails closed (everything off); unknown keys are ignored and reported. The connection editor shows what is set; `nexdesk-rdp --show-policy` prints it. Not signed yet |
| Kerberos / SSO | Hard | **Planned P4** | IronRDP sspi support |
| Smartcard | Hard | **Blocked** | upstream |

## 5. Workflow and connectivity

| Feature | Feasibility | Status | How |
|---|---|---|---|
| Pre/post-connection command | Easy | **Done** (shell mode not offered) | per-profile; run via argv (no shell) unless the user opts into shell mode; timeout; show output on failure. Treat profile files as untrusted: require confirm when imported |
| SSH tunnel / jump host | Medium | **Done (unverified end to end)** | editor → Advanced → SSH jump host `[user@]host[:port]`: the session window runs `ssh -N -L 127.0.0.1:<free port>:server:port` (BatchMode: keys or agent, known host keys), connects through it via the `connect_via` patch, and stops ssh with the session (also if the window dies). Certificate name and pinning use the real server. Only read from NexDesk's own store, never from imported `.rdp` files; option-like values are refused (`sshtunnel.rs`) |
| Groups, search, quick connect, tabs | Medium | **Partly done**: groups (address books), search, and **quick connect** (header ⚡ / Ctrl+L: `[DOMAIN\\]user@host[:port]`, uses a matching saved connection when there is one, otherwise an unsaved session whose password is never stored; last 6 kept in the settings, "Save as connection…" opens the editor pre-filled). Session tabs exist in the session window. **Sidebar folder tree done**: a "Folders" section lists each address book with its connections (and "Other" for the rest), with a reachability dot; a click connects, the pencil shown on hover opens the editor; folders open and close; the sidebar rows give up a few pixels on short windows, then the list scrolls (end-to-end scenario `tree`). Manager-side tabs: not planned, the session window's tabs already switch between running sessions | folder tree in sidebar, inline connect/edit icons on hover |
| Auto-reconnect | Medium | **Done** (end-to-end tested: the test server drops the connection, the session is back after ~2 s; Windows not yet) | after a drop of a session that was connected: up to 6 attempts (2, 4, 8, 15, 30, 30 s) with the same settings and password, shown on the tab; never retried after a rejected sign-in, a certificate problem or a session taken over by another user |
| Persistent layout / per-workspace window geometry | Easy | **Done** (size and maximized per connection, `~/.config/nexdesk/window-sizes`; full screen stays the connection setting) | store in profile |
| Session recording (webm/mp4) | Hard | **Planned P3** | frame tap → `ffmpeg` pipe if installed; opt-in per profile, large privacy warning, never records the password prompt window of the client |
| Remote sound (RDPSND) | Medium | **Done** (end-to-end tested against the test server; not yet heard from Windows) | connection editor → "Sound" (on by default), saved as mstsc `audiomode` (0 here, 2 off; 1 "leave on the remote computer" is kept from imported files but plays nowhere, IronRDP does not send that flag yet); `--audio here|off`. Playback through IronRDP's `rdpsnd` + `cpal` (ALSA; PipeWire/PulseAudio through their ALSA plugins); building needs `libasound2-dev`. Test server: F6 plays a 1 s 440 Hz beep; the session scenario checks the format is accepted and the beep is sent, and a manual run showed all 50 pieces received and played; with Sound off nothing is negotiated |
| Printers, USB | Hard | **Planned P4** | |
| RD Gateway | Hard | **Blocked** | upstream gateway support |
| NAT hole punching / relay (native protocol) | Infra | **Out of scope** | needs a signaling+relay server and a different (non-RDP-listener) agent on the target. Recommended instead: SSH jump host (P2) or WireGuard/Tailscale; revisit only if you want to operate infrastructure |
| VPN control (bring up a NetworkManager VPN before RDP, wait until reachable, optionally bring down after) | Medium | **Done (not tried against a live VPN)** | editor → Advanced → VPN (NetworkManager VPN and WireGuard profiles, stored by UUID); the session window runs `nmcli connection up uuid …`, shows "Connecting the VPN", waits up to 30 s for the computer, never connects without the VPN; "Disconnect VPN afterwards" only when NexDesk brought it up and the last tab using it closes. Only read from NexDesk's own store (`vpn.rs`, `vpnuse.rs`). Original notes: | `nmcli connection up/down`, polkit (no sudo), credentials stay in NetworkManager/keyring; never falls back to a direct connection if the VPN fails. Vendor-only clients (AnyConnect etc.) via the pre/post command (P1) |
| VNC and SSH protocols | Hard | **Out of scope for now** | NexDesk is an RDP client; the profile format stays protocol-tagged so it can be added later |

## 6. Packaging and quality

| Item | Status |
|---|---|
| Unit + integration tests (clipboard engine, X11 transport, TLS policy, overlay UI) | **Done** |
| GUI end-to-end test harness (Xvfb + scripted RDP server) | **Partly done**: `make e2e` / `scripts/e2e.sh` runs the manager on a private Xvfb with software Vulkan and a throwaway home (sample connections and 900 log events), and `tools/e2e` plays scenario files (keys, clicks, wheel, screenshots, repaint-time limits). Scenarios: logs (paging, bulk menu), screens (file/alarm/console, header sort), quick connect, vault + recovery check, and **session**: manager → quick connect → password → certificate prompt → picture → mouse/keyboard checked on the server side, session menu, transfer panel. The "remote computer" is `tools/rdp-test-server` (ironrdp-server, 127.0.0.1 only, test/test, throwaway certificate, colour bars + moving square, prints every input). **transfer**: files copied on the test server (F9) prefetch, pause stops chunk requests, resume continues, Pull into a Downloads folder with a clashing name asks and Keep both saves `report (1).txt` next to the untouched original, then the server drops the connection (F12) and the session reconnects. **clipboard**: text copied here is pasted on the server, text copied there (F8) reaches the local clipboard, files copied in a "file manager" here (the harness owns the X clipboard with `text/uri-list`) are uploaded and compared byte for byte. **nla**: wrong password refused with a readable message, the certificate is remembered, the right password connects, the manager shows TLS · NLA. **quality**: ⋯ menu → Image quality → Low bandwidth reconnects once, the picture comes back and keeps moving, no reconnect loop. Fixed: an upload or download chunk occasionally stalled (about 3 failing runs in 20). Cause: in `ironrdp-cliprdr` 0.7 a chunk request the library rejected got no answer at all, so the waiting transfer hung (IronRDP #1980, with #1981 checking requests against the wrong file list); 0.9 answers with an error. After the IronRDP upgrade 24 of 24 transfer runs passed. The test server still logs every chunk asked for and received. **clipboard** also covers images both ways: a PNG copied here reaches the server as a 50x20 24-bit bitmap, and a bitmap copied there (F7) arrives here as a 40x30 PNG the right way up (top and bottom colours checked). **editor**: the connection editor opens and its Sound option toggles. Still to add: Send button / drag and drop (need a file dialog and XDND / a Wayland compositor) |
| `.deb` and Flatpak | **Planned P4** (Flatpak needs portal-based file access, review clipboard staging path) |
| Signed releases, SBOM, `cargo audit` in CI | **Planned P4** |

## 7. Native remote control (own agent + protocol + servers)
Architecture and rules: `docs/REMOTE.md`. RDP stays the way to reach Windows Pro/Server; this section covers what RDP cannot.

| Feature | Feasibility | NexDesk | Notes |
|---|---|---|---|
| Control a Windows PC | Easy | **Done (via RDP)** | |
| Control Linux X11 host | Hard | **Done (prototype)** | `nexdesk-agent` + `nexdesk-peer-view`, direct IP, tested on Xvfb; screen read through MIT-SHM (about 2x faster than GetImage at 1080p); a video codec still to do (`docs/PEER.md`) |
| Control Linux Wayland host | Hard | **Built, needs testing on GNOME/KDE** | xdg-desktop-portal ScreenCast + RemoteDesktop + PipeWire (`crates/nexdesk-peer/src/platform/linux/wayland.rs`); the desktop asks the person which screen to share; no unattended use |
| Control macOS host | Hard | **Planned P5d** | ScreenCaptureKit, CGEvent, permission dialogs |
| Connect by ID, no port forwarding | Infra | **Done (prototype, relay only)** | `nexdesk-relay`, `docs/RELAY.md`; hole punching, relay auth and failover still to do |
| Direct IP access | Medium | **Done (prototype)** | agent listens on a port; default 127.0.0.1:21118 |
| Self-hosted ID + relay servers | Infra | **Done (prototype)**, Docker image and hardening planned | `nexdesk-relay` |
| NAT hole punching, relay fallback | Hard | **Planned P5c** | |
| End-to-end encryption, key pinning | Medium | **Done (prototype, unreviewed)** | Noise-style handshake, known_hosts-like pins |
| Unattended access (service, permanent password, allow-list) | Medium | **Planned P5b** | systemd / Windows service |
| Accept/deny prompt, per-session permissions, view-only | Easy | **Done (prototype)** | terminal prompt, `--allow` list, `--view-only`; per-feature toggles later |
| Windows login screen / UAC | Hard | **Planned P5d** | SYSTEM service helper |
| Privacy mode, block remote input | Hard | **Planned P5d** | |
| Audio | Medium | **Planned P5b** | Opus |
| File transfer (queue, resume) | Medium | **Partial** | NexDesk-to-NexDesk upload by drag and drop, consent + safe saving; download, file manager and resume planned |
| Clipboard text/images/files | Easy | **Text and images done (P5a prototype)**, files planned | via the `nexdesk-clipboard` X11 transport (arboard on Windows/macOS); pictures travel as PNG and are decoded and re-encoded with size limits before the local clipboard gets them |
| Chat | Easy | **Done** (NexDesk peer sessions) | viewer overlay and manager card |
| TCP tunnelling | Medium | **Planned P5b** | off by default |
| Multi-monitor, custom resolution | Medium | **Monitor switching done (prototype)**, custom resolution planned | RandR monitor list, one monitor shown at a time |
| Codec / quality / FPS selection, hardware encoders | Hard | **Planned P5a, hardware P5d** | |
| Session recording | Medium | **Planned P5b** | host consent required |
| Wake-on-LAN | Easy | **Done** (unit tested; not yet tried waking a real computer) | connection card ⋮ → Wake-on-LAN, Devices → Wake offline / bulk Wake, and "wake all". The magic packet goes to the connection's saved MAC address (connection editor → Advanced → MAC address, saved as `nexdesk mac:s:`), otherwise to the one in the ARP cache. The MAC is learned automatically when the background probe finds the computer online on this network, because the ARP cache forgets it a few minutes after the computer switches off. Broadcast to 255.255.255.255:9 only, so a computer behind a router cannot be woken |
| 2FA for incoming connections | Medium | **Planned P5c** | |
| Address book / tags / groups synced between users | Infra | **Planned P5c** | local books exist today |
| Android / iOS / web clients | Hard | **Planned P6** | separate effort |
| Web console, OIDC/LDAP, audit log (Pro) | Infra | **Planned P6** | audit log locally is P4 |
| Plugins | Hard | **Out of scope** | attack surface; revisit later |
| Interoperate with other remote-desktop products | Hard | **Out of scope** | protocol churn and licence issues; we build our own |

### Security design (see `docs/SECURITY_DESIGN.md`)
| Feature | Feasibility | NexDesk | Notes |
|---|---|---|---|
| Hybrid post-quantum key exchange (X25519 + ML-KEM-768) in the NexDesk protocol | Medium | **Done (prototype)** | `nexdesk-crypto`, tested; **needs independent crypto review** and KAT vectors before any real use |
| Dual signatures (Ed25519 + ML-DSA-65) on device identity keys | Medium | **Done (prototype)** | both must verify; fingerprint for pinning; identity store in vault still to do |
| 256-bit symmetric encryption, forward secrecy, rekeying | Easy | **Done (prototype)** | vault already uses XChaCha20-Poly1305 / Argon2id (**Done**) |
| Post-quantum protection for RDP sessions | Medium | **Planned P2** | SSH tunnel with hybrid KEX (OpenSSH 9+/10) or WireGuard PSK; RDP/TLS itself is chosen by the server |
| Quantum key distribution (QKD) | n/a | **Out of scope** | needs dedicated optical hardware |
| Consent by default, per-session permissions (default-deny) | Easy | **Planned P5a** | |
| FIDO2/WebAuthn + TOTP + device certificates (mTLS) | Medium | **Planned P5c** | |
| Signed admin policy enforced in the agent | Medium | **Planned P4/P5c** | |
| Tamper-evident (hash-chained, signed) audit log + SIEM export | Medium | **Partly done**: hash-chained, syslog export (see Audit log above); signing and OTLP planned P4 | deleting the whole file or its newest lines cannot be detected locally: use syslog forwarding for that |
| Signed releases, SBOM, cargo-audit/deny in CI, reproducible builds | Medium | **Planned P4** | |
| Protocol fuzzing, third-party pentest and crypto review before release | Medium | **Planned P5a-P5c** | release gate |
