# Vendored IronRDP crates

These are unmodified copies of the crates.io releases except for the marked `NexDesk patch` blocks,
wired in through `[patch.crates-io]` in the workspace `Cargo.toml`.

| crate | version | patch |
|---|---|---|
| `ironrdp-client` | 0.1.0 (ported to the IronRDP generation of `ironrdp-session` 0.13, `ironrdp-connector` 0.12, `ironrdp-pdu` 0.11) | the **graphics pipeline** (`ironrdp-egfx` 0.5, registered as a dynamic channel and advertised with `support_dyn_vc_gfx_protocol`; H.264 through Cisco's OpenH264 loaded at run time from `$NEXDESK_OPENH264`, NexDesk's data folder or the system library folders (`src/h264.rs`); without it versions 10.x are offered with AVC switched off), `RdpClient::set_clipboard_factory` (stock code hard-wires a no-op stub clipboard on Linux), `Config::set_tls_verifier`, a 15 s limit on the TCP connect (stock code waits for the OS timeout, minutes), time limits on negotiation (20 s), TLS (180 s, includes the certificate question) and sign-in (60 s), `RdpOutputEvent::Stage` so the window can say which step is running, `RdpOutputEvent::Security { nla }` (what the server chose, for the security labels), `RdpOutputEvent::Frame` with a `SharedFrame` updated in place per changed area and announced only after the window took the last one (stock code converts and queues the whole desktop on every update), `Config::set_connect_via` (SSH tunnel: TCP to the tunnel, TLS/CredSSP to the real name), `ConfigBuilder::with_lossy_compression` ("Sharp text"), and only advertising bitmap codecs this build can decode (QOI/QOIZ get advertised but not decoded when another crate enables them through feature unification) |
| `ironrdp-tls`    | 0.3.0 | `upgrade_with_verifier` and the `rustls_crate` re-export (stock 0.3 offers a callback that only runs when normal validation fails, so a changed but CA-signed certificate would slip past NexDesk's pinning) |

| crate | version | patch |
|---|---|---|
| `ironrdp-dvc` | 0.10.0 | data for a dynamic channel that is not open is dropped (warned once per channel) instead of ending the session; GNOME Remote Desktop sends audio on `AUDIO_PLAYBACK_DVC` even when the client declines it |

`ironrdp-connector` is no longer patched: 0.12 accepts servers that skip licensing and answers the connect-time bandwidth test itself. The test server (`tools/rdp-test-server`) is a separate workspace because `ironrdp-server` 0.13 is still on the older generation.

When upgrading IronRDP, re-apply these small diffs (`grep -rn "NexDesk patch" vendor`) or upstream them.
