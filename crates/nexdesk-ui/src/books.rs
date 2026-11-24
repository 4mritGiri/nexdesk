//! Address Books screen: list of address books with contacts.

use gpui::{div, px, Context, Entity, FontWeight, IntoElement, SharedString};

use crate::{
    app::{NexDeskApp, TextInput},
    primitives::{empty_card, toolbar_button_dyn},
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
    let mut left = div().flex().flex_col().gap_1().w(px(240.)).flex_none();
    for (i, b) in books.books.iter().enumerate() {
        let on = sel == Some(i);
        left = left.child(
            div()
                .id(SharedString::from(format!("book-{i}")))
                .h(px(38.))
                .px_3()
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .bg(if on { accent_soft() } else { bg() })
                .when(!on, |d| d.hover(|s| s.bg(row_hover())))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    this.book_sel = Some(i);
                    cx.notify();
                }))
                .child(div().text_sm().overflow_hidden().child(b.name.clone()))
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
    left = left.child(
        div()
            .mt_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().p_2().rounded(px(8.)).bg(input_bg()).child(book_input))
            .child(toolbar_button_dyn(
                "book-create".into(),
                "Create address book",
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
            )),
    );

    let mut right = div().flex_1().flex().flex_col().gap_3();
    match sel.and_then(|i| books.books.get(i).map(|b| (i, b))) {
        None => {
            right = right.child(empty_card("Select or create an address book."));
        }
        Some((bi, book)) => {
            let book_name = book.name.clone();
            let bn_delete = book_name.clone();
            right = right.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child(book_name.clone()),
                    )
                    .child(toolbar_button_dyn(
                        "book-delete".into(),
                        "Delete book",
                        true,
                        cx.listener(move |this, _e, _w, cx| {
                            this.books.delete(&bn_delete);
                            this.book_sel = None;
                            cx.notify();
                        }),
                    )),
            );
            let mut rows = div().flex().flex_col().gap_1();
            let mut any = false;
            for m in &book.members {
                let Some(pi) = profiles.iter().position(|p| &p.name == m) else {
                    continue;
                };
                any = true;
                let p = &profiles[pi];
                let (b1, m1) = (book_name.clone(), m.clone());
                rows = rows.child(
                    div()
                        .h(px(48.))
                        .px_4()
                        .rounded(px(10.))
                        .bg(panel())
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(p.name.clone()),
                        )
                        .child(
                            div()
                                .w(px(220.))
                                .text_xs()
                                .text_color(muted())
                                .child(format!("{} · {}", p.host, p.user)),
                        )
                        .child(toolbar_button_dyn(
                            format!("bk-connect-{bi}-{pi}"),
                            "Connect",
                            true,
                            cx.listener(move |this, _e, window, cx| {
                                this.selected_profile = Some(pi);
                                this.state.selected = Some(pi);
                                this.open_password_dialog(window, cx);
                            }),
                        ))
                        .child(toolbar_button_dyn(
                            format!("bk-remove-{bi}-{pi}"),
                            "Remove",
                            true,
                            cx.listener(move |this, _e, _w, cx| {
                                this.books.remove(&b1, &m1);
                                cx.notify();
                            }),
                        )),
                );
            }
            if !any {
                rows = rows.child(empty_card("This book is empty. Add connections below."));
            }
            right = right.child(rows);

            // connections that are not in this book yet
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
                            .mt_2()
                            .text_sm()
                            .text_color(muted())
                            .child("Add a connection"),
                    )
                    .child(chips);
            }
        }
    }
    div().flex().gap_6().child(left).child(right)
}
