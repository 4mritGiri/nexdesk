//! Address Books screen: directories on the left, the selected directory's hosts on the right,
//! and a picker to add saved connections to a directory.

use std::collections::HashSet;

use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, FontWeight, IntoElement, SharedString,
};

use crate::{
    app::{NexDeskApp, TextInput},
    components::{
        ico, modal_overlay,
        table::{MONO_FONT, UI_FONT},
        Button,
    },
    theme::*,
};
use nexdesk_core::{books::AddressBooks, profiles::Profile};

/// Icon for a directory, guessed from its name.
fn book_icon(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if ["personal", "home", "me", "private"]
        .iter()
        .any(|k| n.contains(k))
    {
        "user"
    } else if ["server", "enterprise", "infra", "cluster", "prod", "data"]
        .iter()
        .any(|k| n.contains(k))
    {
        "network"
    } else if ["team", "shared", "client", "customer"]
        .iter()
        .any(|k| n.contains(k))
    {
        "users"
    } else {
        "briefcase"
    }
}

/// One entry in the DIRECTORIES list.
fn dir_row(
    id: SharedString,
    icon: &'static str,
    label: String,
    count: usize,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(38.))
        .px(px(12.))
        .rounded(px(9.))
        .flex()
        .items_center()
        .gap(px(10.))
        .border_1()
        .border_color(if active {
            accent().opacity(0.45)
        } else {
            gpui::transparent_black().into()
        })
        .bg(if active {
            accent_soft()
        } else {
            gpui::transparent_black().into()
        })
        .when(!active, |d| d.hover(|s| s.bg(row_hover())))
        .cursor_pointer()
        .on_click(on_click)
        .child(ico(icon, 15., if active { accent() } else { icon_color() }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active { text() } else { muted() })
                .child(label),
        )
        .child(
            div()
                .text_size(px(12.))
                .font_family(MONO_FONT)
                .text_color(if active { accent() } else { dim() })
                .child(count.to_string()),
        )
}

fn icon_color() -> gpui::Rgba {
    crate::theme::icon()
}

/// Small grey tag next to a host name.
fn tag(label: impl Into<SharedString>) -> impl IntoElement {
    div()
        .flex_none()
        .h(px(22.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .bg(panel_2())
        .border_1()
        .border_color(border())
        .text_size(px(11.5))
        .text_color(text())
        .child(label.into())
}

/// One host row of the contacts card.
fn host_row(
    pi: usize,
    p: &Profile,
    tag_label: Option<String>,
    saved: bool,
    book: Option<String>,
    first: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let name = p.name.clone();
    div()
        .id(SharedString::from(format!("book-row-{pi}")))
        .group("book-row")
        .min_h(px(66.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(px(10.))
        .when(!first, |d| d.border_t_1().border_color(border()))
        .hover(|s| s.bg(row_hover()))
        .child(
            div()
                .flex_none()
                .size(px(36.))
                .rounded(px(9.))
                .bg(panel_2())
                .border_1()
                .border_color(border())
                .flex()
                .items_center()
                .justify_center()
                .child(ico("monitor", 16., accent())),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(text())
                                .child(p.name.clone()),
                        )
                        .when_some(tag_label, |d, t| d.child(tag(t))),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .font_family(MONO_FONT)
                        .text_color(muted())
                        .child(format!("{} · user: {}", p.host, p.user)),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.))
                .text_color(if saved { ok() } else { dim() })
                .child(ico(
                    if saved { "lock" } else { "lock-open" },
                    13.,
                    if saved { ok() } else { dim() },
                ))
                .child(if saved { "Keychain" } else { "Prompt" }),
        )
        .when_some(book, |d, book| {
            let n = name.clone();
            d.child(
                div()
                    .id(SharedString::from(format!("book-rm-{pi}")))
                    .flex_none()
                    .size(px(28.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .invisible()
                    .group_hover("book-row", |s| s.visible())
                    .hover(|s| s.bg(hover()))
                    .cursor_pointer()
                    .tooltip(|_w, cx| {
                        crate::components::dot_tooltip("Remove from this directory", danger(), cx)
                    })
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.books.remove(&book, &n);
                        this.state.status = format!("Removed {n} from {book}");
                        cx.notify();
                    }))
                    .child(ico("close", 13., dim())),
            )
        })
        .child(
            div()
                .id(SharedString::from(format!("book-connect-{pi}")))
                .flex_none()
                .h(px(30.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .bg(accent())
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(on_accent())
                .cursor_pointer()
                .hover(|s| s.bg(accent_hover()))
                .on_click(cx.listener(move |this, _e, window, cx| {
                    this.selected_profile = Some(pi);
                    this.state.selected = Some(pi);
                    this.open_password_dialog(window, cx);
                }))
                .child("Connect"),
        )
}

pub fn books_view(
    books: &AddressBooks,
    sel: Option<usize>,
    sort: Option<crate::components::table::TableSort>,
    profiles: &[Profile],
    saved: &HashSet<String>,
    book_input: Entity<TextInput>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    // ---- Left: directories
    let mut left = div()
        .w(px(256.))
        .flex_none()
        .p(px(12.))
        .rounded(px(16.))
        .bg(surface())
        .border_1()
        .border_color(border())
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .px(px(10.))
                .pt(px(6.))
                .pb(px(8.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(dim())
                .child("DIRECTORIES"),
        )
        .child(dir_row(
            "book-all".into(),
            "layers",
            "All Contacts".into(),
            profiles.len(),
            sel.is_none(),
            cx.listener(|this, _e, _w, cx| {
                this.book_sel = None;
                cx.notify();
            }),
        ));
    for (i, b) in books.books.iter().enumerate() {
        let count = b
            .members
            .iter()
            .filter(|m| profiles.iter().any(|p| &p.name == *m))
            .count();
        left = left.child(dir_row(
            SharedString::from(format!("book-{i}")),
            book_icon(&b.name),
            b.name.clone(),
            count,
            sel == Some(i),
            cx.listener(move |this, _e, _w, cx| {
                this.book_sel = Some(i);
                cx.notify();
            }),
        ));
    }
    left =
        left.child(div().h(px(1.)).my(px(8.)).mx(px(6.)).bg(border()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(32.))
                            .px(px(10.))
                            .rounded(px(8.))
                            .bg(input_bg())
                            .border_1()
                            .border_color(border())
                            .flex()
                            .items_center()
                            .text_size(px(13.))
                            .child(div().w_full().child(book_input)),
                    )
                    .child(
                        div()
                            .id("book-create")
                            .flex_none()
                            .size(px(32.))
                            .rounded(px(8.))
                            .bg(panel_2())
                            .border_1()
                            .border_color(border())
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover()))
                            .tooltip(|_w, cx| {
                                crate::components::dot_tooltip("Create directory", accent(), cx)
                            })
                            .on_click(cx.listener(|this, _e, _w, cx| {
                                let name = this.book_input.read(cx).value().to_string();
                                match this.books.create(&name) {
                                    Ok(()) => {
                                        this.book_sel =
                                            this.books.books.iter().position(|b| {
                                                b.name.eq_ignore_ascii_case(name.trim())
                                            });
                                        this.book_input.update(cx, |i, cx| i.set_value("", cx));
                                        this.state.status =
                                            format!("Created directory \"{}\"", name.trim());
                                    }
                                    Err(e) => this.state.status = e.to_string(),
                                }
                                cx.notify();
                            }))
                            .child(ico("plus", 14., accent())),
                    ),
            );

    // ---- Right: hosts of the selected directory
    let book = sel.and_then(|i| books.books.get(i));
    let first_book = |name: &str| {
        books
            .books
            .iter()
            .find(|b| b.members.iter().any(|m| m == name))
            .map(|b| b.name.clone())
    };
    let mut shown: Vec<(usize, &Profile)> = match book {
        None => profiles.iter().enumerate().collect(),
        Some(b) => profiles
            .iter()
            .enumerate()
            .filter(|(_, p)| b.members.iter().any(|m| m == &p.name))
            .collect(),
    };
    if let Some(s) = sort {
        let lc = |x: &str| x.trim().to_lowercase();
        shown.sort_by(|(_, a), (_, b)| {
            s.apply(match s.col {
                "host" => lc(&a.host).cmp(&lc(&b.host)),
                "user" => lc(&a.user).cmp(&lc(&b.user)),
                _ => lc(&a.name).cmp(&lc(&b.name)),
            })
        });
    }
    let title = book.map_or("All Contacts".to_string(), |b| b.name.clone());
    let subtitle = match book {
        None => format!("{} saved connections", shown.len()),
        Some(_) => format!("{} host entries in this directory", shown.len()),
    };

    let mut rows = div().flex().flex_col();
    if shown.is_empty() {
        rows = rows.child(
            div()
                .py(px(36.))
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(ico("book", 26., dim()))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(muted())
                        .child(if book.is_some() {
                            "This directory is empty. Use New Entry to add saved connections."
                        } else {
                            "No saved connections yet."
                        }),
                ),
        );
    }
    for (n, (pi, p)) in shown.iter().enumerate() {
        let tag_label = match book {
            None => first_book(&p.name),
            Some(_) => Some(p.domain.trim().to_string()).filter(|d| !d.is_empty()),
        };
        rows = rows.child(host_row(
            *pi,
            p,
            tag_label,
            saved.contains(&p.name),
            book.map(|b| b.name.clone()),
            n == 0,
            cx,
        ));
    }

    let mut actions = div().flex().items_center().gap_2();
    if let Some(i) = sel {
        actions = actions.child(
            div()
                .id("book-delete")
                .h(px(34.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(9.))
                .text_size(px(13.))
                .text_color(danger())
                .cursor_pointer()
                .hover(|s| s.bg(danger_soft()))
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    let name = this
                        .books
                        .books
                        .get(i)
                        .map(|b| b.name.clone())
                        .unwrap_or_default();
                    this.ask_delete_book(&name, cx);
                }))
                .child(ico("trash", 13., danger()))
                .child("Delete"),
        );
    }
    actions = actions.child(
        Button::new("book-add-entry", "New Entry")
            .icon("plus")
            .primary()
            .on_click(cx.listener(|this, _e, w, cx| {
                if this.book_sel.is_some() {
                    this.book_picker = true;
                    cx.notify();
                } else {
                    this.open_editor_new(w, cx);
                }
            })),
    );

    let right = div()
        .flex_1()
        .min_w(px(420.))
        .p(px(20.))
        .rounded(px(16.))
        .bg(surface())
        .border_1()
        .border_color(border())
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .text_size(px(17.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(text())
                                .child(title),
                        )
                        .child(div().text_size(px(12.)).text_color(muted()).child(subtitle)),
                )
                .child(actions),
        )
        .child(rows);

    div()
        .w_full()
        .font_family(UI_FONT)
        .flex()
        .items_start()
        .gap(px(20.))
        .child(left)
        .child(right)
}

/// "New Entry" for a directory: saved connections that are not in it yet.
pub fn book_picker_view(
    books: &AddressBooks,
    sel: usize,
    profiles: &[Profile],
    cx: &mut Context<NexDeskApp>,
) -> AnyElement {
    let Some(book) = books.books.get(sel) else {
        return div().into_any_element();
    };
    let book_name = book.name.clone();
    let available: Vec<&Profile> = profiles
        .iter()
        .filter(|p| !book.members.iter().any(|m| m == &p.name))
        .collect();
    let mut list = div()
        .id("book-picker-list")
        .max_h(px(360.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(4.));
    if available.is_empty() {
        list = list.child(
            div()
                .py(px(20.))
                .text_size(px(13.))
                .text_color(muted())
                .child("Every saved connection is already in this directory."),
        );
    }
    for (i, p) in available.iter().enumerate() {
        let (b, n) = (book_name.clone(), p.name.clone());
        list = list.child(
            div()
                .id(SharedString::from(format!("book-pick-{i}")))
                .h(px(50.))
                .px(px(10.))
                .rounded(px(9.))
                .flex()
                .items_center()
                .gap(px(12.))
                .cursor_pointer()
                .hover(|s| s.bg(row_hover()))
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    match this.books.add(&b, &n) {
                        Ok(()) => this.state.status = format!("Added {n} to {b}"),
                        Err(e) => this.state.status = e.to_string(),
                    }
                    cx.notify();
                }))
                .child(ico("monitor", 15., accent()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text())
                                .child(p.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.5))
                                .font_family(MONO_FONT)
                                .text_color(muted())
                                .child(format!("{} · {}", p.host, p.user)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_size(px(12.))
                        .text_color(accent())
                        .child(ico("plus", 12., accent()))
                        .child("Add"),
                ),
        );
    }
    modal_overlay(
        div()
            .w(px(460.))
            .p(px(20.))
            .rounded(px(16.))
            .bg(popover())
            .border_1()
            .border_color(border_strong())
            .shadow_lg()
            .font_family(UI_FONT)
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(text())
                                    .child(format!("Add to {book_name}")),
                            )
                            .child(
                                div().text_size(px(12.)).text_color(muted()).child(format!(
                                    "{} saved connections available",
                                    available.len()
                                )),
                            ),
                    )
                    .child(
                        div()
                            .id("book-picker-close")
                            .size(px(28.))
                            .rounded(px(7.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover()))
                            .on_click(cx.listener(|this, _e, _w, cx| {
                                this.book_picker = false;
                                cx.notify();
                            }))
                            .child(ico("close", 14., muted())),
                    ),
            )
            .child(list)
            .child(div().h(px(1.)).bg(border()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("book-picker-new")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(13.))
                            .text_color(accent())
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _e, w, cx| {
                                this.book_picker = false;
                                this.open_editor_new(w, cx);
                            }))
                            .child(ico("plus", 13., accent()))
                            .child("Create a new connection"),
                    )
                    .child(
                        Button::new("book-picker-done", "Done").on_click(cx.listener(
                            |this, _e, _w, cx| {
                                this.book_picker = false;
                                cx.notify();
                            },
                        )),
                    ),
            ),
    )
    .into_any_element()
}
