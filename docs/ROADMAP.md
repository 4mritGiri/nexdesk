# Implementation plan

The overall goal and principles are in `docs/VISION.md`: one open-source tool for remote desktop, remote support, multi-protocol connections and a terminal. Phases below deliver it; **P7** (terminal and SSH) is the newest.

Order is chosen by: (1) fixes something users hit daily, (2) needs no upstream work, (3) unlocks later phases.
Details and feasibility per feature are in `docs/FEATURE_MATRIX.md`.

## Done
Sidebar: Devices, Address Books, Logs (Connection, File, Alarm, Console). Follow-ups: live log tail without Refresh, export logs (CSV, **done**: Bulk Actions → Export Selected CSV), per-transfer rows with byte counts and speed, online/latency probe on Devices, address-book import/export, tags.
Manager header bar (sidebar toggle, back/forward, search, grid/list), session header bar, speed presets (LAN / Balanced / Slow network).
Clipboard (text, images, files both ways), drag & drop, TLS verification + known hosts, in-session toolbar,
Adwaita-dark restyle of manager and viewer.

## P1 – Daily-use essentials (about 3–4 weeks)
1. **Vault** (DONE: crypto, recovery key, UI, idle auto-lock, lock with the desktop screen lock, first-start choice of password store, desktop keyring (Secret Service) backend) (`nexdesk-vault`): Argon2id (m=64 MiB, t=3, p=1) → 256-bit key wraps a random data key; data encrypted with
   XChaCha20-Poly1305; header carries version, salt, KDF params; atomic write, mode 0600; `Secret` types zeroized.
   First-launch wizard, recovery key (52 characters, **done**: typing back 3 random groups), idle auto-lock.
   Secret Service backend as the alternative; both implement `CredentialStore`.
2. ~~**Dynamic resize**~~ **Done**: per-connection toggle, DisplayControl, debounced 150 ms. Scaling toggle remains.
3. ~~**Toolbar v2**~~ **Done**: Ctrl+Alt+Del, Win+L (menu), screenshot, pause, 1:1 scaling, transfer panel with progress, 2 px strip while the bar is hidden, finished/failed message.
4. ~~**Pre/post-connection commands**~~ **Done**: argv-based, 20 s timeout, ignored in imported `.rdp` files.
5. ~~**Zero-trust profile** flag and "TLS/NLA required" flag~~ **Done**: enforced in the engine (no clipboard backend; CredSSP only).
Exit criteria: all unit tests green; manual test pass on Ubuntu X11 and Wayland against a Windows 10/11 and a Server host.

## P2 – Management and resilience (3–4 weeks)
Groups/quick connect (**done**: header ⚡, Ctrl+L)/tabs, auto-reconnect (**done**: 6 attempts, 2→30 s backoff, never after a rejected sign-in), SSH tunnel (**done**: per-connection jump host, keys/agent only), **VPN control** (**done**; NetworkManager profile picker in the connection editor, status "VPN connecting → Connected → RDP", wait-for-reachability, optional bring-down after the session; not urgent), performance profiles (text vs media, **done**: per-connection Picture setting), colour depth and FPS cap (**done**: per connection),
SSH tunnel for RDP (also the post-quantum path for RDP, see `docs/SECURITY_DESIGN.md`), transfers manager with queue and collision dialog (**done**: collision dialog, open folder, queue priority for downloads), clipboard history (**done**: last 5 texts, ⋯ menu), Wake-on-LAN (**done**: saved MAC per connection, learned while online), pre-connection baseline check (**done**), resume where I left off and a forgiving command palette (**done**), GUI e2e harness (**done**: `make e2e`, manager and session window against a local test RDP server, including Pull, pause/resume, the collision dialog, reconnect, uploads, text both ways and NLA sign-in; image clipboard and drag and drop left).

## P3 – Heavy protocol work (6–10 weeks, parts depend on IronRDP)
Drive redirection (RDPDR), multi-monitor (**spanning done**: "Use all my monitors" on X11; one window per monitor and Wayland left), wgpu renderer / HiDPI, download resume, audio, session recording, PAM/polkit unlock.

## P4 – Enterprise (ongoing)
Policy file (**done**: `/etc/nexdesk/policy.toml`, fails closed, enforced in the engines), audit log (**done**: hash-chained JSON lines, optional syslog; signing left), Kerberos/SSO, `.deb` + Flatpak, signed releases, smartcard / RD Gateway when upstream lands.

## P5 – NexDesk native remote control (months; a second product, see `docs/REMOTE.md`)
Own host agent + protocol + rendezvous/relay server so Linux/macOS machines, machines behind NAT and Windows Home can be controlled by ID.
* **P5a** direct IP, Linux X11 host agent, viewer engine, pinned-key handshake, accept prompt, clipboard, software codec. **Done so far (prototype, `docs/PEER.md`)**: agent + viewer over the hybrid handshake, X11 capture with tile diff + LZ4, mouse/keyboard/wheel via XTEST, consent/allow-list/view-only, pinning, end-to-end test on Xvfb. Since then also done (see `docs/PEER.md`): text clipboard, cursor shape, resize, reconnect, manager UI entry (Remote Control page), upload, chat, MIT-SHM capture, image clipboard and the scam shield (warnings at consent, hidden banking/password windows, Stop and block), Help me with saved helpers, and an automatic slow-connection picture. **Left**: encrypted identity store, video codec, file clipboard, scam-shield alerts to a trusted contact.
* **P5b** Wayland host (built, see docs/PEER.md; needs real-desktop testing), Windows host (built: GDI + SendInput, not yet run on Windows; service for UAC/login screen left), audio, files, chat, multi-monitor, recording, TCP tunnels, unattended service.
* **P5c** rendezvous + relay, IDs, NAT hole punching, 2FA, self-hosting docs, shared address book. **Done so far (prototype, `docs/RELAY.md`)**: `nexdesk-network` relay, connect by 9 digit ID, end-to-end handshake through the relay, limits. Left: hole punching, relay auth, failover, Docker image, 2FA.
* **P5d** Windows login screen/UAC service, privacy mode, hardware codecs, macOS host.
* **P6** mobile and web clients, enterprise server tier (OIDC/LDAP, web console, audit).
Security design (hybrid post-quantum handshake X25519+ML-KEM, dual signatures, consent-by-default, audit, supply chain): `docs/SECURITY_DESIGN.md`. The crypto crate (`crates/nexdesk-crypto`, see `docs/CRYPTO.md`) is written first and reviewed before anything else in P5. **Step 1 done (prototype, unreviewed)**: hybrid handshake + record layer + tests.
Licence decided: `MIT OR Apache-2.0`. Own-code rule: do not copy code from other remote-desktop projects.

## P7 – Terminal and SSH (see `docs/VISION.md`)
New crate `nexdesk-term`: local shell and SSH tabs, split panes, host-key pinning, port forwarding, SFTP panel, saved hosts shared with the connection manager and vault.

## Explicit non-goals (see matrix for reasons)
Virtual display driver injection, mounting remote folders in Nautilus, clipboard compression, interoperating with other remote-desktop products' native protocols (a VNC *client* entry in the connection manager is allowed, see P2). (NAT hole-punching and a relay moved into P5c; SSH tunnels for RDP stay in P2.)

## Risks
* IronRDP features (RDPEGFX, RAIL, gateway, smartcard) are upstream dependencies; we vendor-patch only small hooks.
* gpui is pre-1.0 (0.3 from crates.io): a minor release can break the API. Upgrade `gpui` and `gpui_platform` together.
* Wayland: global shortcut capture and file drops depend on compositor support; documented fallback is `--x11`.
