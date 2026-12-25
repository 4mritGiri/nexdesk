# NexDesk peer protocol (P5a prototype): agent + viewer

Control a Linux **X11** machine from another Linux machine, directly by IP address, with the hybrid post-quantum handshake from `docs/CRYPTO.md`.
Direct by IP, or by ID through a relay you run (`docs/RELAY.md`); no other server is involved. **Prototype: unreviewed crypto, Wayland host is new and untested on a real desktop, Windows host built but not yet run on Windows, no audio/files yet.**

## Try it (two terminals, or two laptops)
Build: `cargo build --release -p nexdesk-peer` (produces `nexdesk-agent` and `nexdesk-peer-view`).

On the machine to be controlled (must be an X11 session; on Ubuntu choose "Ubuntu on Xorg" at the login screen):
```bash
nexdesk-agent --listen 0.0.0.0:21118        # LAN; default is 127.0.0.1 (this computer only)
# prints:  agent identity: SHA256:xxxxxxxx-xxxxxxxx-...
```
On the other machine:
```bash
nexdesk-peer-view 192.168.1.50:21118
```
1. The viewer prints the agent's fingerprint and asks `Trust this agent? [y/N]`. Compare it with the one the agent printed (read it over the phone, or in person). It is then pinned in `~/.config/nexdesk/peer/known_agents`; a different identity later is refused (`--forget` resets).
2. The agent prints the viewer's fingerprint and asks `Accept? [y/N]`. Nothing is shared until you answer y. `--allow SHA256:...` pre-approves a viewer; `--no-prompt` denies everybody else; `--view-only` ignores the viewer's mouse and keyboard.
3. A window opens with the remote screen. Mouse, wheel and keys are forwarded (keys as Linux evdev codes, so layouts match when both sides are Linux).

Identities are created on first use in `~/.config/nexdesk/peer/` (files 0600, directory 0700). Prototype: stored unencrypted; they move into the vault later.

## From the manager (no terminal)
Open **Remote Control** in the sidebar.
* **Connect to a NexDesk computer:** enter the agent's address. The manager first asks the agent for its fingerprint (`nexdesk-peer-view --probe`), shows it, and only after you press *Trust and connect* starts the viewer with `--trust <that exact fingerprint>`. Already-pinned agents connect directly; a changed identity is refused.
* **Share this computer:** *Start sharing* runs `nexdesk-agent --stdio-control` as a child process. Each viewer produces an *Allow remote control?* dialog with its fingerprint; nothing is sent until you press Allow. *View only* and *Clipboard* are toggles (set them before starting). The agent stops when you press *Stop sharing* or close the manager.
* The agent and viewer binaries are looked up next to the manager, then on `PATH` (the .deb installs them together).

## Clipboard and cursor
* Text clipboard is synchronised both ways (UTF-8, at most 1 MiB per copy) through the same encrypted channel. It is off for view-only sessions, `--no-clipboard` disables it on either side, and clipboard contents are never logged. Pictures are synchronised the same way as PNG (at most 8 MiB, 8192x8192 pixels): the receiving side decodes the PNG with size limits and puts a freshly encoded copy on its clipboard, so bytes from the other computer never reach a local app directly. Text wins when a copy offers both. Both computers need this version for pictures: an older peer ends the session when it receives one. Files are not synchronised through the clipboard yet (use upload).
* The agent sends the real pointer image (XFixes), and the viewer shows it as its cursor over the remote screen.

## Viewer window
Move the pointer to the top edge of the window (or press a shortcut) to show the toolbar; it hides again after a moment.
* **1:1 / Fit:** fit scales the remote screen to the window; 1:1 shows real pixels, and pointing at a window edge scrolls when the remote screen is bigger.
* **Full / Window:** full screen. Shortcut **Ctrl+Alt+Pause**.
* **Screen n/m:** appears when the remote computer has several monitors; each press shows the next one. The mouse is mapped to the chosen monitor. If monitors are plugged in or out, the viewer is told and starts a fresh picture.
* **Ctrl+Alt+Del:** sends that key combination to the remote computer (hidden in view-only sessions). Shortcut **Ctrl+Alt+End**. The shortcut keys themselves are not forwarded.
* **Shot:** saves the remote picture as a PNG in your Pictures folder; a message at the bottom shows the path. Only your local copy is written.

Speed: the agent uses XDamage, so a screen that does not change costs almost nothing (it still checks once a second as a safety net). Changed areas are sent as LZ4-compressed 64x64 tiles. Shared-memory capture and a video codec are still future steps.

## Resize and reconnect
* If the shared screen changes size (resolution change, monitor plugged in), the agent sends a new `Hello` and the viewer starts a fresh picture. The session continues.
* If the connection drops, the viewer window stays open, shows "reconnecting" in the title and retries for about 90 s (1, 2, 4, 8 s steps) to the **same pinned agent identity**; a different identity is never accepted. Queued mouse and key events are discarded on reconnect, so no stale key presses are replayed.
* The agent asks its user again on a new connection, except that the same viewer identity, approved a moment ago, may come back without a new question for 60 s (`--reconnect-grace SECONDS`, `0` = always ask). The handshake still proves the identity. A connection that ends before the agent's first `Hello` (denied or refused) or with a `Bye` is final, so the host user is never nagged by a retry loop.
* A viewer whose network died silently can be refused for up to 45 s, until the agent notices the dead connection; the retry loop covers this.

## What is enforced
* Handshake first, then nothing but authenticated, encrypted records; before authentication only 16 KB frames are read, with a 10 s timeout.
* One viewer at a time; others are dropped. Failed handshakes cost the attacker a 0.5 s delay.
* Viewer checks the agent's pinned identity **before** revealing its own; agent asks consent (or allow-list) **before** sending a single pixel.
* All message sizes and tile bounds are validated before allocation; decompressed tile size must match exactly.
* The agent never logs screen contents or keystrokes; logs show only fingerprints and addresses.
* Idle peers are dropped after 45 s (viewer pings every 10 s).

## Scam shield
Remote-support scams need one thing: a stranger let in once. The agent works against that at three points:
* **Before**: the consent question says whether this viewer was ever allowed before (kept in `~/.config/nexdesk/peer/viewers`, 0600) and whether it came in by ID through the relay (from anywhere on the internet), followed by a plain warning that banks, Microsoft, Apple, police, tax offices and delivery companies never ask to control a computer. In the manager, Deny is the highlighted button and Allow stays disabled for 5 seconds for a viewer never allowed before (Enter does not answer). Over stdio the agent prints `RISK <times allowed> <direct|relay>` before `REQUEST`.
* **During**: on X11, windows whose titles look like banking, payment or password apps (`bank`, `password`, `KeePass`, `Bitwarden`, `PayPal`, `wallet`, `eSewa`, `Khalti`, … see `shield::DEFAULT_WORDS`) are painted over with grey stripes before the picture leaves this computer. Titles are read *after* each grab, and the previous rectangles are painted too, so a window that just opened, was retitled (a browser tab switched to a bank) or moved is covered in that same picture. `--shield-word W` adds words, `--no-shield` turns it off. It goes by title, so it is a safety net and not a guarantee; a hidden window behind another window also covers that part of the front window. On Wayland the desktop's own dialog decides what is shared and other windows' titles cannot be read, so nothing is hidden there.
* **Way out**: while a viewer is connected the manager shows a red bar with **End session** and **Stop and block**. Blocking ends the session at once (the viewer is told "The person at the other computer ended the session."), skips the reconnect grace and refuses that viewer from then on, even if it is on `--allow`. Over stdio: the lines `end` and `block`, answered with `ENDED <fp>` / `BLOCKED <fp>`; `SESSION <fp>` and `SESSION-END` frame every session.

Not done yet: telling a trusted family member when someone is let in or blocked, and unblocking from the manager (edit or delete the `viewers` file for now).

## Help me
For someone who just needs help: **Help me: show my code** on the Remote Control page (or "help me" in Ctrl+K) starts sharing and shows, in large type, what to read out over the phone: the nine-digit ID grouped in threes when a relay server is set (works from anywhere), otherwise this computer's address on the local network (same Wi-Fi or office), plus the start of the fingerprint and a reminder to allow only people you called yourself. The helper is still asked for in the consent question. While a helper is connected, the red bar has **Save as helper** with a name ("Dad"); from then on the consent question and the bar say "This is Dad, your saved helper" instead of the stranger warning (the scam warning always stays). Helpers are kept in `~/.config/nexdesk/peer/helpers` (0600, fingerprint and name). Not done yet: notifying the helper (they are phoned), and managing helpers from the manager beyond saving.

## Slow connections
The agent watches how much of the last few seconds it spent waiting for the viewer to show earlier frames. When that is more than half of a 3 s window, it switches to the **economy picture**: 16 shades of grey at 5 frames a second. On a noisy picture the tiles come out more than 3 times smaller, and the screen noise that made tiles change disappears; text and window edges stay readable. After about 10 s of hardly waiting, full colour comes back. Both switches repaint the whole screen and tell the viewer in the chat ("[NexDesk] The connection is slow: …"), so no viewer change is needed and older viewers work. Viewers that never acknowledge frames (older versions) are left alone. `--economy auto|on|off` (default `auto`); over stdio the agent prints `ECONOMY on|off` and the manager shows it.

## Design notes
* Capture: the root window (or the chosen monitor) is read through MIT-SHM into a shared memory segment, only when XDamage reports a change (at least once a second without one), diffed in 64x64 tiles, changed tiles merged per row, LZ4-compressed. When the X server cannot attach the segment (it runs on another machine, or has no MIT-SHM) the agent says so on stderr and reads with `GetImage` over the socket instead. The segment is marked for removal as soon as both sides are attached, so nothing is left behind if the agent crashes. A real video codec (VP9/H.264) is the next performance step.
* Input: XTEST (`FakeInput`). Wheel = X buttons 4-7.
* Wire format: `Msg` in `src/wire.rs` (hello, tile, cursor, clip, bye, mouse move/button/wheel, key, ping/pong).

## File transfer and chat
* Upload only (viewer to the sharing computer): drop files or folders on the viewer window. The agent's user must accept every transfer (60 s, then it counts as no); view-only sessions refuse all transfers.
* The receiver saves under `Downloads/NexDesk`, never overwrites (`name (1).ext`), never follows a symlink out of that folder, rejects absolute paths, `..`, backslashes and control characters, enforces the announced sizes exactly, writes `.part` files with mode 0600 and deletes them if the connection drops. Limits: 10,000 files, 8 GiB per file, 64 GiB per transfer.
* Flow control: 48 KiB chunks, at most 4 MiB unacknowledged. File names and contents are never logged.
* Chat: both ways, toolbar button or Ctrl+Alt+C in the viewer (typing goes to the chat while it is open, not to the remote computer); in the manager on the Remote Control page. Lines are limited to 2000 bytes, control characters removed, never logged.
* Manager protocol (`--stdio-control`): out `FILES <n> <bytes> <first name>`, `CHAT <text>`; in `files yes|no`, `chat <text>`.
* Not yet: downloading from the remote computer, a file manager, resume.

## Tests
`NEXDESK_BACKEND=x11 xvfb-run -a cargo test -p nexdesk-peer` (or `make test`) starts a real X server and checks. Without `NEXDESK_BACKEND=x11` on a Wayland desktop the agent would ask the real desktop's share dialog instead of using the test X server, and the session tests time out. It checks: the screen arrives pixel-exact, later changes arrive, mouse moves the real pointer, an unapproved viewer receives nothing, a wrong pin aborts the handshake, view-only blocks input, clipboard text both ways, clipboard pictures both ways on X11 (with garbage refused and no echo), banking windows painted over before the picture leaves (with and without a window manager's client list), Stop and block ending a live session and refusing that viewer afterwards (even on the allow list, even inside the reconnect grace), the scam-shield `RISK` line, a viewer that shows frames late getting the grey picture with a chat line and colour coming back when it keeps up, saved helpers (save, rename, remove, named in the consent warnings), the pointer image, the manager flow (probe, `--trust`, consent over stdin/stdout, deny ends the viewer), a screen resize that keeps the session, two monitors with switching and pointer mapping, an idle screen that stops producing tiles, toolbar layout and hit tests, a viewer that survives an agent restart, a folder upload with decline, no-overwrite and hostile-path refusal plus chat both ways, plus unit tests for diffing, tile bounds and hostile messages.

## Not done yet
macOS host, a Windows service (login screen, UAC, unattended), file clipboard, file download and a file manager, audio, a GUI viewer inside the manager window (the viewer is still its own window), encrypted identity storage, rate limiting beyond the delay, fuzzing.

## Windows host

**Built and type-checked, not yet run on a Windows machine.** `nexdesk-agent.exe` uses the same protocol, consent,
allow list and scam shield as on Linux; only `crates/nexdesk-peer/src/platform/windows.rs` is new.

* Picture: GDI (`BitBlt` of one monitor into a DIB section, 30 times a second, then the same tile diff and LZ4 as
  X11). The pointer is drawn into the picture. The agent asks Windows for real pixels (per-monitor DPI awareness), so
  125 % and 150 % screens are not blurred or offset.
* Monitors: `EnumDisplayMonitors`, primary first; Screen n/m switches between them as on Linux, and plugging a
  monitor in or out starts a fresh picture.
* Input: `SendInput` with scan codes, so a key keeps its position whatever the keyboard layout on either side;
  the mouse goes to absolute positions on the whole virtual screen.
* Scam shield: visible top-level windows whose title matches (banking, payment, password managers) are painted over,
  using the visible frame from DWM; windows on other virtual desktops are skipped.
* Clipboard: text and pictures through the system clipboard (the same polling as macOS).
* Limits: the agent sees the desktop of the user it runs as. UAC prompts and the lock screen are on the secure
  desktop and come through black (the picture keeps its last frame and reports an error until they close). Windows
  of programs running as administrator do not take input from a normal-user agent (UIPI); the viewer is told
  "input was blocked". Both need a service, which is planned. Desktop Duplication (faster than GDI) is planned too.
* Build: `cargo build --release -p nexdesk-peer --no-default-features` on Windows (or `make portable`).
  Here it is type-checked with `cargo check --target x86_64-pc-windows-gnu`; CI compiles it on `windows-latest`.
  The key table and the monitor and mouse arithmetic are unit tested on every system
  (`keymap::windows_scan`, `platform/win_geom.rs`).

## Wayland host

On a Wayland session the agent shares the screen through `xdg-desktop-portal` (ScreenCast + RemoteDesktop) and PipeWire.
When a viewer is accepted the desktop shows its own "share your screen" dialog; that dialog is the host-side consent, and
the person picks which screen. Mouse and keyboard are injected through the RemoteDesktop portal (skipped with `--view-only`).

* Build needs `sudo apt install libpipewire-0.3-dev clang libclang-dev`. `cargo build --no-default-features` drops Wayland support.
* Runtime needs `xdg-desktop-portal` plus your desktop's backend (GNOME: `xdg-desktop-portal-gnome`, KDE: `-kde`, wlroots: `-wlr`) and PipeWire; Ubuntu has them.
* One screen per share (the one picked in the dialog). Backend choice is automatic; force with `NEXDESK_BACKEND=x11|wayland`.
* Tested here: PipeWire frame receiving against a real daemon, the portal handshake against xdg-desktop-portal-wlr in headless sway (stopped at the compositor's screencopy, a sandbox limit). Not tested: a real GNOME/KDE dialog and RemoteDesktop input. Please report what you see.
