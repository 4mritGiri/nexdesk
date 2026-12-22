# Viewer behaviour (nexdesk-rdp)

| Action | How |
|---|---|
| Toggle full screen | **Ctrl+Alt+Break** (same as mstsc) |
| Start full screen | `--fullscreen`, or `screen mode id:i:2` in the profile/.rdp file |
| Ctrl+Alt+Del on the remote | **Ctrl+Alt+End** |
| Give a tab its own window | Drag it out of the bar, or ⋯ > **Move tab to new window** |
| Put a tab into another window | Drop it on that window's tabs, or ⋯ > **Move tab to window** |
| Keep Super / Alt+Tab local | `--no-key-capture` |

## Tabs and windows
A tab moves between windows with its connection running: all windows belong to one process, and
only the picture changes place. The process ends with its last window. New connections open in
the window used last. `--new-window` starts a separate process, so its tabs cannot be moved to
the other windows.

A Wayland client is never told where its windows are. When a tab is let go outside its window,
NexDesk waits 150 ms for one of its other windows to report the pointer: on that window's bar the
tab moves there, anywhere else it gets a new window. The desktop chooses where that window opens;
on X11 it opens under the pointer.

## Keyboard capture
While the window is **full screen and focused**, Super, Alt+Tab, Alt+F4 etc. go to the remote machine
(mstsc's default "only when using the full screen"). Capture is released when the window loses focus
or leaves full screen.

* X11: XInput2 `XIGrabDevice` on the master keyboard.
* Wayland: `zwp_keyboard_shortcuts_inhibit_v1`. GNOME shows a notice; **Super+Escape** is GNOME's own
  "restore shortcuts" escape hatch. Compositors without that protocol: capture is skipped (a warning is logged,
  run with `NEXDESK_LOG=warn`).

## Cursor
Server cursor shapes (`PointerBitmap`) are converted from premultiplied to straight alpha and shown as a
native custom cursor. Previously they were ignored and a server "hide" request left the cursor invisible.
