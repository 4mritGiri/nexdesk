# NexDesk UI architecture

`crates/nexdesk-ui` is the GPUI presentation layer. It owns layout, navigation and theme. It never
makes security decisions: vault, known-host pinning and credentials stay in `nexdesk-core`.

```
crates/nexdesk-ui/src
  lib.rs            module map
  theme.rs          palettes (Midnight, Graphite, Light) and colour tokens
  navigation.rs     Screen enum + the NAV tables (PRIMARY, LOGS, SETTINGS) that drive the sidebar
  state.rs          ManagerState (profiles, sessions)
  assets.rs         embedded SVG icons
  components/       shared building blocks, no screen knowledge
    button.rs         Button (one implementation) + thin wrappers
    feedback.rs       Tone, badge, status_dot, status_pill, empty_card
    layout.rs         page_header, card, segmented, stat_card
    modal.rs          modal_overlay, modal_card
    icon.rs keys.rs pref.rs popup.rs
  shell/            permanent chrome: header, sidebar, statusbar
  screens/          one module per sidebar destination
    connections devices remote books clients vault sessions logs settings
  app/              window root
    mod.rs            NexDeskApp state and navigation
    render.rs         layout of shell + active screen + overlays
    connect.rs        password prompt, launch, disconnect
    editor.rs         connection editor, Esc handling
    vault.rs          vault unlock/create/lock, entries for the Vault screen
    remote.rs         peer protocol, agent and viewer processes
    clients.rs        Custom Clients dialog and actions
    dialogs.rs        modal dialogs
    text_input.rs     single-line text input entity
    runtime.rs        run(): window options and key bindings
```

## Rules

* Add a destination by adding a `Screen` variant, a `NavItem` in `navigation.rs`, a module in
  `screens/` and one match arm in `app/render.rs`. The sidebar, titles and search behaviour follow.
* Never hand-build a button, badge, card or popup scaffold in a screen; use `components`.
* Screens are functions of plain data (`fn x_view(data, cx) -> impl IntoElement`). State and side
  effects live in `app/`.
* Colours come from `theme`; no literal colours in screens.

## Vault screen

The vault stores one password per saved connection (XChaCha20-Poly1305, Argon2id master key). The
screen lists which connections have a saved password and lets the user forget one. Secrets are never
rendered or copied from the UI. A general secret store (email, tokens) as in the HTML prototype needs
a new vault format in `nexdesk-core` and is not part of this change.

## Custom Clients

`nexdesk-core::clients` persists clients in `~/.config/nexdesk/clients` (tab separated, written
atomically). The UI only displays and edits them.
