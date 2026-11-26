//! Address Books screen: two-panel layout with directories and contacts list.

use gpui::{div, px, Context, Entity, FontWeight, IntoElement, SharedString};

use crate::{
    app::{NexDeskApp, TextInput},
    components::{badge, empty_card, ico, icon_tile, toolbar_button_dyn, Button, Tone, Variant},
    theme::*,
};
use gpui::prelude::*;
use nexdesk_core::{books::AddressBooks, profiles::Profile};

pub fn books_view(
    books: &AddressBooks,
    sel: Option<usize>,
    profiles: &[Profile],
    book_input: Entity<TextInput>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    // ---- Left panel: DIRECTORIES
    let total_members: usize = books.books.iter().map(|b| b.members.len()).sum();
    let mut left = div()
        .w(px(260.))
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .p_4()
        .rounded(px(14.))
        .bg(panel())
        .border_1()
        .border_color(border())
        // Panel header
        .child(
            div()
                .text_xs()
                .text_color(muted())
                .font_weight(FontWeight::SEMIBOLD)
                .mb_2()
                .child("DIRECTORIES"),
        )
        // "All Contacts" virtual entry
        .child(
            div()
                .id("book-all")
                .h(px(36.))
                .px_3()
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .bg(if sel.is_none() { accent_soft() } else { bg() })
                .when(sel.is_some(), |d| d.hover(|s| s.bg(row_hover())))
                .cursor_pointer()
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.book_sel = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(ico(
                            "connections",
                            14.,
                            if sel.is_none() { accent() } else { icon() },
                        ))
                        .child(
                            div()
                                .text_sm()
                                .text_color(if sel.is_none() { text() } else { muted() })
                                .child("All Contacts"),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted())
                        .child(total_members.to_string()),
                ),
        );

    for (i, b) in books.books.iter().enumerate() {
        let is_on = sel == Some(i);
        left = left.child(
            div()
                .id(SharedString::from(format!("book-{i}")))
                .h(px(36.))
                .px_3()
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .bg(if is_on { accent_soft() } else { bg() })
                .when(!is_on, |d| d.hover(|s| s.bg(row_hover())))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    this.book_sel = Some(i);
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(ico("book", 14., if is_on { accent() } else { icon() }))
                        .child(
                            div()
                                .text_sm()
                                .text_color(if is_on { text() } else { muted() })
                                .overflow_hidden()
                                .child(b.name.clone()),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted())
                        .child(b.members.len().to_string()),
                ),
        );
    }

    if books.books.is_empty() {
        left = left.child(
            div()
                .text_sm()
                .text_color(muted())
                .p_2()
                .child("No address books yet."),
        );
    }

    // Create new book input at bottom of left panel
    left = left
        .child(div().h(px(1.)).my_2().bg(border()))
        .child(
            div()
                .h(px(34.))
                .px_3()
                .rounded(px(8.))
                .bg(input_bg())
                .border_1()
                .border_color(border())
                .flex()
                .items_center()
                .child(div().w_full().child(book_input)),
        )
        .child(toolbar_button_dyn(
            "book-create".into(),
            "+ Create address book",
            true,
            cx.listener(|this, _e, _w, cx| {
                let name = this.book_input.read(cx).value().to_string();
                match this.books.create(&name) {
                    Ok(()) => {
                        this.book_sel = this
                            .books
                            .books
                            .iter()
                            .position(|b| b.name.eq_ignore_ascii_case(name.trim()));
                        this.book_input.update(cx, |i, cx| i.set_value("", cx));
                        this.state.status = format!("Created address book \"{}\"", name.trim());
                    }
                    Err(e) => this.state.status = e.to_string(),
                }
                cx.notify();
            }),
        ));

    // ---- Right panel: Contacts list
    let page_title = match sel {
        None => "All Contacts".to_string(),
        Some(i) => books
            .books
            .get(i)
            .map(|b| b.name.clone())
            .unwrap_or_default(),
    };

    let members_to_show: Vec<&str> = match sel {
        None => books
            .books
            .iter()
            .flat_map(|b| b.members.iter().map(|m| m.as_str()))
            .collect(),
        Some(i) => books
            .books
            .get(i)
            .map(|b| b.members.iter().map(|m| m.as_str()).collect())
            .unwrap_or_default(),
    };

    let member_count = members_to_show.len();

    let mut right = div()
        .flex_1()
        .flex()
        .flex_col()
        .gap_3()
        // Header
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xl()
                                .font_weight(FontWeight::BOLD)
                                .child(page_title.clone()),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted())
                                .child(format!("{member_count} host entries in shared directory")),
                        ),
                )
                .child(
                    Button::new("book-add-entry", "+ New Entry")
                        .primary()
                        .on_click(cx.listener(|_this, _e, _w, _cx| {})),
                ),
        );

    // Contact rows
    if members_to_show.is_empty() {
        right = right.child(empty_card("No contacts in this directory."));
    } else {
        let mut rows = div()
            .w_full()
            .p_4()
            .rounded(px(14.))
            .bg(panel())
            .border_1()
            .border_color(border())
            .flex()
            .flex_col();

        for (ri, member_name) in members_to_show.iter().enumerate() {
            let Some(pi) = profiles.iter().position(|p| p.name == *member_name) else {
                continue;
            };
            let p = &profiles[pi];
            // Fake app label per connection index
            let app_label = [
                "Core Banking",
                "MLMS App",
                "Linux Relay",
                "Storage",
                "Workstation",
            ][pi % 5];
            let cred_type = if pi % 3 == 0 { "Keychain" } else { "Prompt" };
            let cred_tone = if pi % 3 == 0 { Tone::Ok } else { Tone::Neutral };

            let show_border = ri + 1 < members_to_show.len();
            let (_bi, _mi) = (sel.unwrap_or(0), member_name.to_string());
            rows = rows.child(
                div()
                    .h(px(56.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(show_border, |d| d.border_b_1().border_color(border()))
                    // Monitor icon
                    .child(icon_tile("monitor", accent()))
                    // Name + app + host/user
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(p.name.clone()),
                                    )
                                    .child(badge(app_label, Tone::Neutral)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted())
                                    .font_family("Monospace")
                                    .child(format!("{} · user: {}", p.host, p.user)),
                            ),
                    )
                    // Keychain/Prompt badge
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(if cred_tone == Tone::Ok { ok() } else { muted() })
                            .child(ico(
                                "key",
                                12.,
                                if cred_tone == Tone::Ok { ok() } else { muted() },
                            ))
                            .child(cred_type),
                    )
                    // Connect button
                    .child(
                        Button::new(SharedString::from(format!("book-connect-{ri}")), "Connect")
                            .primary()
                            .height(28.)
                            .on_click(cx.listener(move |this, _e, window, cx| {
                                this.selected_profile = Some(pi);
                                this.state.selected = Some(pi);
                                this.open_password_dialog(window, cx);
                            })),
                    ),
            );
        }
        right = right.child(rows);
    }

    // "Add connections" section when a specific book is selected
    if let Some(bi) = sel {
        if let Some(book) = books.books.get(bi) {
            let book_name = book.name.clone();
            let mut chips = div().flex().flex_wrap().gap_2();
            let mut addable = 0;
            for (pi, p) in profiles.iter().enumerate() {
                if book.members.iter().any(|m| m == &p.name) {
                    continue;
                }
                addable += 1;
                let (b2, n2) = (book_name.clone(), p.name.clone());
                chips = chips.child(
                    div()
                        .id(SharedString::from(format!("bk-add-{bi}-{pi}")))
                        .px_3()
                        .h(px(30.))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .bg(panel_2())
                        .text_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(hover()))
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            let _ = this.books.add(&b2, &n2);
                            cx.notify();
                        }))
                        .child(format!("+ {}", p.name)),
                );
            }
            if addable > 0 {
                right = right
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted())
                            .child("Add connections to this book"),
                    )
                    .child(chips);
            }
            right = right.child(
                Button::new(format!("book-delete-{bi}"), "Delete book")
                    .variant(Variant::Danger)
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        let name = this
                            .books
                            .books
                            .get(bi)
                            .map(|b| b.name.clone())
                            .unwrap_or_default();
                        this.books.delete(&name);
                        this.book_sel = None;
                        cx.notify();
                    })),
            );
        }
    }

    div()
        .w_full()
        .flex()
        .flex_wrap()
        .gap_4()
        .child(left)
        .child(right)
}
