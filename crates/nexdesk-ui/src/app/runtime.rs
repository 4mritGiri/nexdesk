//! Process entry point: window options, key bindings and event loop.

use super::*;

// ============================================================================
// Run
// ============================================================================

/// Open the manager. With `connect`, the saved connection of that name is selected and its
pub fn run(engine_path: std::path::PathBuf, connect: Option<String>) {
    #[cfg(unix)]
    if let Some(name) = connect.as_deref() {
        if crate::instance::send(&format!("connect {name}")) {
            return;
        }
    }

    // Lets the session window's "+" button bring this window to the front.
    #[cfg(unix)]
    let owns_focus_socket = crate::instance::listen();
    application()
        .with_assets(crate::assets::Assets)
        .run(move |cx: &mut App| {
            cx.bind_keys([
                KeyBinding::new("backspace", InputBackspace, Some("NexDeskTextInput")),
                KeyBinding::new("delete", InputDelete, Some("NexDeskTextInput")),
                KeyBinding::new("left", InputLeft, Some("NexDeskTextInput")),
                KeyBinding::new("right", InputRight, Some("NexDeskTextInput")),
                KeyBinding::new("shift-left", InputSelectLeft, Some("NexDeskTextInput")),
                KeyBinding::new("shift-right", InputSelectRight, Some("NexDeskTextInput")),
                KeyBinding::new("cmd-a", InputSelectAll, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-a", InputSelectAll, Some("NexDeskTextInput")),
                KeyBinding::new("cmd-v", InputPaste, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-v", InputPaste, Some("NexDeskTextInput")),
                KeyBinding::new("cmd-c", InputCopy, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-c", InputCopy, Some("NexDeskTextInput")),
                KeyBinding::new("cmd-x", InputCut, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-x", InputCut, Some("NexDeskTextInput")),
                KeyBinding::new("home", InputHome, Some("NexDeskTextInput")),
                KeyBinding::new("end", InputEnd, Some("NexDeskTextInput")),
                KeyBinding::new("shift-home", InputSelectHome, Some("NexDeskTextInput")),
                KeyBinding::new("shift-end", InputSelectEnd, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-left", InputWordLeft, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-right", InputWordRight, Some("NexDeskTextInput")),
                KeyBinding::new("alt-left", InputWordLeft, Some("NexDeskTextInput")),
                KeyBinding::new("alt-right", InputWordRight, Some("NexDeskTextInput")),
                KeyBinding::new(
                    "ctrl-shift-left",
                    InputSelectWordLeft,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "ctrl-shift-right",
                    InputSelectWordRight,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "alt-shift-left",
                    InputSelectWordLeft,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "alt-shift-right",
                    InputSelectWordRight,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "ctrl-backspace",
                    InputDeleteWordBack,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "alt-backspace",
                    InputDeleteWordBack,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "ctrl-delete",
                    InputDeleteWordForward,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new("ctrl-home", InputHome, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-end", InputEnd, Some("NexDeskTextInput")),
                KeyBinding::new("up", InputHome, Some("NexDeskTextInput")),
                KeyBinding::new("down", InputEnd, Some("NexDeskTextInput")),
                KeyBinding::new("shift-up", InputSelectHome, Some("NexDeskTextInput")),
                KeyBinding::new("shift-down", InputSelectEnd, Some("NexDeskTextInput")),
                KeyBinding::new("enter", InputSubmit, Some("NexDeskTextInput")),
                KeyBinding::new("escape", AppEscape, None),
                KeyBinding::new("enter", AppConfirm, Some("NexDesk")),
                KeyBinding::new("tab", AppTabNext, Some("NexDesk")),
                KeyBinding::new("shift-tab", AppTabPrev, Some("NexDesk")),
                KeyBinding::new("ctrl-k", AppCommandPalette, None),
                KeyBinding::new("ctrl-n", AppNewConnection, None),
                KeyBinding::new("cmd-n", AppNewConnection, None),
                KeyBinding::new("ctrl-i", AppImport, None),
                KeyBinding::new("ctrl-l", AppQuickConnect, None),
                KeyBinding::new("cmd-l", AppQuickConnect, None),
                KeyBinding::new("cmd-i", AppImport, None),
                KeyBinding::new("cmd-k", AppCommandPalette, None),
            ]);

            // Reopen at the size the window had when it was last closed, never larger
            // than the screen and never below the minimum size.
            let saved = nexdesk_core::settings::Settings::load();
            let (mut w, mut h) = (1120., 720.);
            if saved.window_width >= 760 && saved.window_height >= 480 {
                w = saved.window_width as f32;
                h = saved.window_height as f32;
            }
            if let Some(d) = cx.primary_display() {
                let screen = d.bounds().size;
                w = w.min(f32::from(screen.width)).max(760.);
                h = h.min(f32::from(screen.height)).max(480.);
            }
            let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
            let window_bounds = if saved.window_maximized {
                WindowBounds::Maximized(bounds)
            } else {
                WindowBounds::Windowed(bounds)
            };

            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(window_bounds),
                    titlebar: None,
                    window_decorations: Some(WindowDecorations::Client),
                    window_background: WindowBackgroundAppearance::Transparent,
                    window_min_size: Some(size(px(760.), px(480.))),
                    app_id: Some("nexdesk".into()),
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| NexDeskApp::new(engine_path, window, cx)),
            );

            // The window opens asynchronously; everything below needs it.
            cx.spawn(async move |cx| {
                let manager = opening.await.expect("open NexDesk window");
                cx.update(|cx| {
                    cx.activate(true);

                    // `nexdesk --connect <name>` that started this manager.
                    if let Some(name) = connect.as_deref() {
                        let _ = manager.update(cx, |app, window, cx| {
                            app.connect_to_profile(name, window, cx);
                        });
                    }

                    // Repaints running times and reachability once a second.
                    cx.spawn(async move |cx| loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(1))
                            .await;
                        cx.update(|cx| {
                            let _ = manager.update(cx, |app, _window, cx| app.clock_tick(cx));
                        });
                    })
                    .detach();

                    // Brings this window to the front when the session window's "+" asks, or a question needs an answer.
                    #[cfg(unix)]
                    cx.spawn(async move |cx| loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(300))
                            .await;
                        if crate::instance::take_raise() {
                            cx.update(|cx| {
                                cx.activate(true);
                                for w in cx.windows() {
                                    let _ = w.update(cx, |_, window, _| window.activate_window());
                                }
                            });
                        }
                        // `nexdesk --connect <name>` run while this manager is open.
                        if let Some(name) = crate::instance::take_connect() {
                            cx.update(|cx| {
                                let _ = manager.update(cx, |app, window, cx| {
                                    app.connect_to_profile(&name, window, cx);
                                });
                            });
                        }
                    })
                    .detach();
                });
            })
            .detach();
        });
    #[cfg(unix)]
    if owns_focus_socket {
        crate::instance::cleanup();
    }
}
