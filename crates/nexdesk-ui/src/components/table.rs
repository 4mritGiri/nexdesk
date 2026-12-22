//! The shared data table: sortable column headers, optional row checkboxes with a
//! bulk-action bar, row hover/active states and horizontal scrolling on narrow windows.
//!
//! Screens own their data and do the sorting themselves (they know the value types);
//! the table only draws, and records sort and selection in [`Tables`] on the app.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

use gpui::{
    anchored, deferred, div, point, prelude::*, px, Anchor, AnyElement, App, ClickEvent, Context,
    FontWeight, IntoElement, MouseButton, SharedString, Window,
};

use super::icon::ico;
use crate::{app::NexDeskApp, theme::*};

pub const UI_FONT: &str = "Inter";
pub const MONO_FONT: &str = "Monospace";

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
type SharedClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Which column a table is ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableSort {
    pub col: &'static str,
    pub asc: bool,
}

impl TableSort {
    pub const fn asc(col: &'static str) -> Self {
        Self { col, asc: true }
    }

    /// Apply the direction to an ascending comparison.
    pub fn apply(self, o: std::cmp::Ordering) -> std::cmp::Ordering {
        if self.asc {
            o
        } else {
            o.reverse()
        }
    }
}

/// Sort and selection of every table, keyed by table id. Lives on the app so it
/// survives re-renders and screen switches.
#[derive(Default)]
pub struct Tables {
    sort: HashMap<&'static str, TableSort>,
    selected: HashMap<&'static str, HashSet<SharedString>>,
    /// Last row ticked by a click, the start of a Shift+click range.
    anchor: HashMap<&'static str, SharedString>,
    /// Table whose "Select" menu is open.
    pub menu: Option<&'static str>,
    /// Table whose "Bulk Actions" menu is open.
    pub bulk_menu: Option<&'static str>,
    /// Current page (0-based) of paged tables.
    page: HashMap<&'static str, usize>,
}

/// Rows per page of a paged table. Drawing only one page keeps long logs responsive:
/// every row is a dozen elements and the whole window re-renders on hover.
pub const PAGE_SIZE: usize = 50;

impl Tables {
    /// Current sort of `table`, or `default` when the user has not picked one.
    pub fn sort(&self, table: &'static str, default: Option<TableSort>) -> Option<TableSort> {
        self.sort.get(table).copied().or(default)
    }

    /// Rows of `table` to draw when it has `total` rows (clamps a page left behind
    /// by a shorter list).
    pub fn page_range(&self, table: &'static str, total: usize) -> Range<usize> {
        let pages = total.div_ceil(PAGE_SIZE).max(1);
        let p = self.page.get(table).copied().unwrap_or(0).min(pages - 1);
        let start = p * PAGE_SIZE;
        start..(start + PAGE_SIZE).min(total)
    }

    /// Forget the chosen order (back to the screen's default).
    pub fn reset_sort(&mut self, table: &'static str) {
        self.sort.remove(table);
        self.page.remove(table);
    }

    pub fn set_page(&mut self, table: &'static str, page: usize) {
        self.page.insert(table, page);
    }

    /// Same column flips direction; a new column starts ascending.
    pub fn toggle_sort(
        &mut self,
        table: &'static str,
        col: &'static str,
        current: Option<TableSort>,
    ) {
        let next = match current {
            Some(s) if s.col == col => TableSort { col, asc: !s.asc },
            _ => TableSort::asc(col),
        };
        self.sort.insert(table, next);
        self.page.remove(table);
    }

    pub fn selected(&self, table: &'static str) -> Option<&HashSet<SharedString>> {
        self.selected.get(table)
    }

    pub fn is_selected(&self, table: &'static str, key: &str) -> bool {
        self.selected.get(table).is_some_and(|s| s.contains(key))
    }

    pub fn toggle(&mut self, table: &'static str, key: SharedString) {
        let set = self.selected.entry(table).or_default();
        if !set.remove(&key) {
            set.insert(key);
        }
    }

    pub fn set_all(&mut self, table: &'static str, keys: &[SharedString], on: bool) {
        let set = self.selected.entry(table).or_default();
        for k in keys {
            if on {
                set.insert(k.clone());
            } else {
                set.remove(k);
            }
        }
    }

    /// Tick or untick `key`. With `range`, tick everything between the previous
    /// clicked row and `key` (in display order `keys`).
    pub fn click(
        &mut self,
        table: &'static str,
        key: SharedString,
        keys: &[SharedString],
        range: bool,
    ) {
        let from = self
            .anchor
            .get(table)
            .and_then(|a| keys.iter().position(|k| k == a));
        let to = keys.iter().position(|k| *k == key);
        match (range, from, to) {
            (true, Some(a), Some(b)) => {
                let (lo, hi) = (a.min(b), a.max(b));
                self.set_all(table, &keys[lo..=hi], true);
            }
            _ => self.toggle(table, key.clone()),
        }
        self.anchor.insert(table, key);
    }

    /// Flip every visible row.
    pub fn invert(&mut self, table: &'static str, keys: &[SharedString]) {
        let set = self.selected.entry(table).or_default();
        for k in keys {
            if !set.remove(k) {
                set.insert(k.clone());
            }
        }
    }

    /// Tick exactly `keys`, dropping everything else.
    pub fn select_only(&mut self, table: &'static str, keys: &[SharedString]) {
        self.selected
            .insert(table, keys.iter().cloned().collect::<HashSet<_>>());
    }

    pub fn clear(&mut self, table: &'static str) {
        self.anchor.remove(table);
        self.selected.remove(table);
    }
}

/// How a column takes horizontal space.
#[derive(Debug, Clone, Copy)]
pub enum Width {
    /// Grows with the window from `basis`; `grow` is its share of spare room.
    Flex {
        basis: f32,
        grow: f32,
    },
    Fixed(f32),
}

impl Width {
    fn basis(self) -> f32 {
        match self {
            Width::Flex { basis, .. } => basis,
            Width::Fixed(w) => w,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Column {
    pub key: &'static str,
    pub label: &'static str,
    pub width: Width,
    pub sortable: bool,
    pub align_end: bool,
}

impl Column {
    pub const fn flex(key: &'static str, label: &'static str, basis: f32) -> Self {
        Self {
            key,
            label,
            width: Width::Flex { basis, grow: 1. },
            sortable: true,
            align_end: false,
        }
    }

    pub const fn fixed(key: &'static str, label: &'static str, w: f32) -> Self {
        Self {
            key,
            label,
            width: Width::Fixed(w),
            sortable: true,
            align_end: false,
        }
    }

    pub const fn grow(mut self, grow: f32) -> Self {
        if let Width::Flex { basis, .. } = self.width {
            self.width = Width::Flex { basis, grow };
        }
        self
    }

    pub const fn unsorted(mut self) -> Self {
        self.sortable = false;
        self
    }

    pub const fn end(mut self) -> Self {
        self.align_end = true;
        self
    }

    fn cell(&self) -> gpui::Div {
        let d = match self.width {
            Width::Flex { basis, grow } => div()
                .flex_grow(grow)
                .flex_shrink_0()
                .flex_basis(px(basis))
                .min_w_0(),
            Width::Fixed(w) => div().w(px(w)).flex_none(),
        };
        d.when(self.align_end, |d| d.flex().justify_end())
    }
}

/// One table row: a stable key (used for selection) and one cell per column.
pub struct Row {
    pub key: SharedString,
    pub cells: Vec<AnyElement>,
    /// Highlight as the screen's current item (e.g. the selected connection).
    pub active: bool,
    pub on_click: Option<ClickHandler>,
}

impl Row {
    pub fn new(key: impl Into<SharedString>, cells: Vec<AnyElement>) -> Self {
        Self {
            key: key.into(),
            cells,
            active: false,
            on_click: None,
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

/// Everything [`data_table`] draws.
pub struct Table {
    pub id: &'static str,
    pub columns: &'static [Column],
    pub rows: Vec<Row>,
    pub sort: Option<TableSort>,
    /// Show checkboxes and the bulk bar.
    pub selectable: bool,
    /// Entries of the bulk bar's "Bulk Actions" menu; build them with [`bulk_action`].
    pub bulk_actions: Vec<BulkAction>,
    /// Keys of every row when `rows` holds only one page (see [`Table::paged`]).
    pub all_keys: Option<Vec<SharedString>>,
    /// Index of `rows[0]` in `all_keys`.
    pub first: usize,
    pub empty: SharedString,
    pub row_height: f32,
    /// Extra entries for the "Select" menu: label and the row keys it ticks.
    pub quick: Vec<(SharedString, Vec<SharedString>)>,
}

impl Table {
    pub fn new(id: &'static str, columns: &'static [Column]) -> Self {
        Self {
            id,
            columns,
            rows: Vec::new(),
            sort: None,
            selectable: false,
            bulk_actions: Vec::new(),
            all_keys: None,
            first: 0,
            empty: "Nothing to show.".into(),
            row_height: 60.,
            quick: Vec::new(),
        }
    }

    pub fn rows(mut self, rows: Vec<Row>) -> Self {
        self.rows = rows;
        self
    }

    pub fn sort(mut self, sort: Option<TableSort>) -> Self {
        self.sort = sort;
        self
    }

    /// `rows` is the page `first..` of a longer list whose keys (in display order) are
    /// `all_keys`; selection, "Select all" and Shift+click ranges cover the whole list and a
    /// pager is drawn below. Get the page with [`Tables::page_range`].
    pub fn paged(mut self, all_keys: Vec<SharedString>, first: usize) -> Self {
        self.all_keys = Some(all_keys);
        self.first = first;
        self
    }

    pub fn selectable(mut self, bulk_actions: Vec<BulkAction>) -> Self {
        self.selectable = true;
        self.bulk_actions = bulk_actions;
        self
    }

    pub fn empty(mut self, text: impl Into<SharedString>) -> Self {
        self.empty = text.into();
        self
    }

    /// Add a "Select" menu entry, e.g. `("Online", keys_of_online_rows)`.
    pub fn quick_select(mut self, label: impl Into<SharedString>, keys: Vec<SharedString>) -> Self {
        self.quick.push((label.into(), keys));
        self
    }

    pub fn row_height(mut self, h: f32) -> Self {
        self.row_height = h;
        self
    }
}

/// Keys of `rows` (in display order) that are ticked in `table`.
pub fn picked(tables: &Tables, table: &'static str, keys: &[SharedString]) -> Vec<SharedString> {
    keys.iter()
        .filter(|k| tables.is_selected(table, k))
        .cloned()
        .collect()
}

/// 16px checkbox. `mixed` draws the indeterminate dash.
fn checkbox(
    id: SharedString,
    checked: bool,
    mixed: bool,
    on_click: ClickHandler,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .size(px(16.))
        .rounded(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |e, w, cx| {
            cx.stop_propagation();
            on_click(e, w, cx)
        })
        .when(checked, |d| {
            d.bg(accent()).child(ico("check", 11., on_accent()))
        })
        .when(mixed, |d| {
            d.bg(accent())
                .child(div().w(px(8.)).h(px(2.)).rounded_full().bg(on_accent()))
        })
        .when(!checked && !mixed, |d| {
            d.bg(input_bg())
                .border_1()
                .border_color(border_strong())
                .hover(|s| s.border_color(accent()))
        })
}

/// One entry of the bulk bar's "Bulk Actions" menu.
pub struct BulkAction {
    id: SharedString,
    label: SharedString,
    icon: &'static str,
    danger: bool,
    on_click: SharedClick,
}

/// Bulk menu entry. `danger` styles destructive actions (shown last, in red).
pub fn bulk_action(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    icon: &'static str,
    danger: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> BulkAction {
    BulkAction {
        id: id.into(),
        label: label.into(),
        icon,
        danger,
        on_click: Rc::new(on_click),
    }
}

/// "Bulk Actions" button and its menu: "Select all" first, then the table's actions,
/// destructive ones last behind a divider.
fn bulk_menu(
    id: &'static str,
    keys: Rc<Vec<SharedString>>,
    actions: Vec<BulkAction>,
    open: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let trigger = div()
        .id(SharedString::from(format!("{id}-bulk")))
        .flex_none()
        .h(px(28.))
        .pl(px(10.))
        .pr(px(8.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(7.))
        .bg(if open { hover() } else { panel_2() })
        .border_1()
        .border_color(if open { border_strong() } else { border() })
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text())
        .cursor_pointer()
        .hover(|s| s.bg(hover()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _e, _w, cx| {
            this.tables.bulk_menu = if this.tables.bulk_menu == Some(id) {
                None
            } else {
                Some(id)
            };
            this.tables.menu = None;
            cx.notify();
        }))
        .child(ico("list-checks", 13., accent()))
        .child("Bulk Actions")
        .child(ico(
            if open { "chevron-up" } else { "chevron-down" },
            12.,
            muted(),
        ));

    let menu = open.then(|| {
        let entity = cx.entity();
        let item = |iid: SharedString,
                    label: SharedString,
                    icon: &'static str,
                    fg: gpui::Rgba,
                    icon_fg: gpui::Rgba,
                    f: SharedClick| {
            let entity = entity.clone();
            div()
                .id(iid)
                .h(px(32.))
                .px(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(12.5))
                .text_color(fg)
                .cursor_pointer()
                .hover(|s| s.bg(hover()))
                .on_click(move |e, w, cx| {
                    entity.update(cx, |this, cx| {
                        this.tables.bulk_menu = None;
                        cx.notify();
                    });
                    f(e, w, cx)
                })
                .child(ico(icon, 14., icon_fg))
                .child(label)
        };
        let n = keys.len();
        let all = keys.clone();
        let select_all: SharedClick = {
            let entity = entity.clone();
            Rc::new(move |_e, _w, cx| {
                entity.update(cx, |this, cx| {
                    this.tables.select_only(id, &all);
                    cx.notify();
                })
            })
        };
        let mut list = div()
            .w(px(230.))
            .p(px(4.))
            .rounded(px(10.))
            .bg(popover())
            .border_1()
            .border_color(border_strong())
            .shadow_lg()
            .flex()
            .flex_col()
            .font_family(UI_FONT)
            .on_mouse_down_out(cx.listener(move |this, _e, _w, cx| {
                if this.tables.bulk_menu == Some(id) {
                    this.tables.bulk_menu = None;
                    cx.notify();
                }
            }))
            .child(item(
                format!("{id}-bulk-all").into(),
                format!("Select All Visible ({n})").into(),
                "square-check",
                text(),
                accent(),
                select_all,
            ));
        let (safe, risky): (Vec<_>, Vec<_>) = actions.into_iter().partition(|a| !a.danger);
        if !safe.is_empty() {
            list = list.child(div().h(px(1.)).my(px(4.)).mx(px(6.)).bg(border()));
        }
        for a in safe {
            list = list.child(item(a.id, a.label, a.icon, text(), muted(), a.on_click));
        }
        if !risky.is_empty() {
            list = list.child(div().h(px(1.)).my(px(4.)).mx(px(6.)).bg(border()));
        }
        for a in risky {
            list = list.child(item(a.id, a.label, a.icon, danger(), danger(), a.on_click));
        }
        div().absolute().top(px(32.)).right(px(0.)).child(
            deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .offset(point(px(0.), px(0.)))
                    .child(list),
            )
            .with_priority(3),
        )
    });

    div().relative().flex_none().child(trigger).children(menu)
}

/// "1–50 of 742" and previous / next page buttons.
fn pager(
    id: &'static str,
    first: usize,
    shown: usize,
    total: usize,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let page = first / PAGE_SIZE;
    let pages = total.div_ceil(PAGE_SIZE).max(1);
    let nav = |nid: &'static str,
               glyph: &'static str,
               target: Option<usize>,
               cx: &mut Context<NexDeskApp>| {
        div()
            .id(SharedString::from(format!("{id}-{nid}")))
            .size(px(26.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(border())
            .bg(panel_2())
            .when_some(target, |d, p| {
                d.cursor_pointer()
                    .hover(|s| s.bg(hover()))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.tables.set_page(id, p);
                        cx.notify();
                    }))
            })
            .child(ico(
                glyph,
                13.,
                if target.is_some() { text() } else { dim() },
            ))
    };
    div()
        .h(px(44.))
        .px_4()
        .border_t_1()
        .border_color(border())
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(12.))
        .text_color(muted())
        .child(div().flex_1().font_family(MONO_FONT).child(format!(
            "{}–{} of {total}",
            first + 1,
            first + shown
        )))
        .child(nav("prev", "chevron-left", page.checked_sub(1), cx))
        .child(
            div()
                .px(px(6.))
                .font_family(MONO_FONT)
                .text_color(text())
                .child(format!("{} / {pages}", page + 1)),
        )
        .child(nav(
            "next",
            "chevron-right",
            (page + 1 < pages).then_some(page + 1),
            cx,
        ))
}

/// One entry of the "Select" menu.
fn menu_item(
    id: String,
    label: SharedString,
    count: Option<usize>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .h(px(30.))
        .px(px(10.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text())
        .cursor_pointer()
        .hover(|s| s.bg(hover()))
        .on_click(on_click)
        .child(label)
        .when_some(count, |d, n| {
            d.child(
                div()
                    .text_size(px(11.))
                    .font_family(MONO_FONT)
                    .text_color(dim())
                    .child(n.to_string()),
            )
        })
}

/// Checkbox plus chevron that opens the selection menu.
fn select_control(
    id: &'static str,
    keys: Rc<Vec<SharedString>>,
    quick: Vec<(SharedString, Vec<SharedString>)>,
    all: bool,
    some: bool,
    open: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let keys_all = keys.clone();
    let check = checkbox(
        SharedString::from(format!("{id}-all")),
        all,
        some,
        Box::new(cx.listener(move |this, _e, _w, cx| {
            this.tables.set_all(id, &keys_all, !all);
            this.tables.menu = None;
            cx.notify();
        })),
    );
    let chevron = div()
        .id(SharedString::from(format!("{id}-select-menu")))
        .flex_none()
        .size(px(18.))
        .rounded(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(open, |d| d.bg(hover()))
        .hover(|s| s.bg(hover()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _e, _w, cx| {
            this.tables.menu = if this.tables.menu == Some(id) {
                None
            } else {
                Some(id)
            };
            cx.notify();
        }))
        .child(ico("chevron-down", 11., if open { text() } else { dim() }));

    let menu = open.then(|| {
        let n = keys.len();
        let (k1, k2, k3) = (keys.clone(), keys.clone(), keys.clone());
        let mut list = div()
            .w(px(210.))
            .p(px(4.))
            .rounded(px(10.))
            .bg(popover())
            .border_1()
            .border_color(border_strong())
            .shadow_lg()
            .flex()
            .flex_col()
            .font_family(UI_FONT)
            .on_mouse_down_out(cx.listener(move |this, _e, _w, cx| {
                if this.tables.menu == Some(id) {
                    this.tables.menu = None;
                    cx.notify();
                }
            }))
            .child(menu_item(
                format!("{id}-sel-all"),
                "Select all".into(),
                Some(n),
                cx.listener(move |this, _e, _w, cx| {
                    this.tables.select_only(id, &k1);
                    this.tables.menu = None;
                    cx.notify();
                }),
            ))
            .child(menu_item(
                format!("{id}-sel-none"),
                "Select none".into(),
                None,
                cx.listener(move |this, _e, _w, cx| {
                    this.tables.set_all(id, &k2, false);
                    this.tables.menu = None;
                    cx.notify();
                }),
            ))
            .child(menu_item(
                format!("{id}-sel-invert"),
                "Invert selection".into(),
                None,
                cx.listener(move |this, _e, _w, cx| {
                    this.tables.invert(id, &k3);
                    this.tables.menu = None;
                    cx.notify();
                }),
            ));
        if !quick.is_empty() {
            list = list
                .child(div().h(px(1.)).my(px(4.)).mx(px(6.)).bg(border()))
                .child(
                    div()
                        .px(px(10.))
                        .pt(px(2.))
                        .pb(px(4.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(dim())
                        .child("SELECT ONLY"),
                );
            for (i, (label, ks)) in quick.into_iter().enumerate() {
                let count = ks.len();
                list = list.child(menu_item(
                    format!("{id}-sel-q{i}"),
                    label,
                    Some(count),
                    cx.listener(move |this, _e, _w, cx| {
                        this.tables.select_only(id, &ks);
                        this.tables.menu = None;
                        cx.notify();
                    }),
                ));
            }
        }
        div().absolute().top(px(22.)).left(px(-22.)).child(
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .offset(point(px(0.), px(0.)))
                    .child(list),
            )
            .with_priority(3),
        )
    });

    div()
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(2.))
        .child(check)
        .child(chevron)
        .children(menu)
}

/// Draw `t`.
pub fn data_table(t: Table, tables: &Tables, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let Table {
        id,
        columns,
        rows,
        sort,
        selectable,
        bulk_actions,
        empty,
        row_height,
        quick,
        all_keys,
        first,
    } = t;
    let paged = all_keys.is_some();
    let keys: Vec<SharedString> =
        all_keys.unwrap_or_else(|| rows.iter().map(|r| r.key.clone()).collect());
    let page_rows = rows.len();
    let keys_rc: Rc<Vec<SharedString>> = Rc::new(keys.clone());
    let n_picked = picked(tables, id, &keys).len();
    let all = !keys.is_empty() && n_picked == keys.len();
    let some = n_picked > 0 && !all;

    let gaps = 12. * columns.len().saturating_sub(1) as f32;
    let min_w = columns.iter().map(|c| c.width.basis()).sum::<f32>()
        + gaps
        + 32.
        + if selectable { 36. + 12. } else { 0. };

    // Header row.
    let mut head = div()
        .h(px(42.))
        .px_4()
        .flex()
        .items_center()
        .gap_3()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted());
    if selectable {
        head = head.child(select_control(
            id,
            keys_rc.clone(),
            quick,
            all,
            some,
            tables.menu == Some(id),
            cx,
        ));
    }
    for c in columns {
        let active = sort.is_some_and(|s| s.col == c.key);
        let label = c.cell().child(if c.sortable {
            let icon_name = match sort {
                Some(s) if s.col == c.key && s.asc => "chevron-up",
                Some(s) if s.col == c.key => "chevron-down",
                _ => "sort",
            };
            let col = c.key;
            div()
                .id(SharedString::from(format!("{id}-sort-{col}")))
                .flex()
                .items_center()
                .gap_1()
                .cursor_pointer()
                .when(active, |d| d.text_color(text()))
                .hover(|s| s.text_color(text()))
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    this.tables.toggle_sort(id, col, sort);
                    cx.notify();
                }))
                .child(c.label)
                .child(ico(icon_name, 11., if active { accent() } else { dim() }))
                .into_any_element()
        } else {
            div().child(c.label).into_any_element()
        });
        head = head.child(label);
    }

    // Bulk bar, replacing nothing: it slides in above the header while rows are ticked.
    let bulk_bar = (selectable && n_picked > 0).then(|| {
        div()
            .h(px(46.))
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .bg(accent_soft())
            .border_b_1()
            .border_color(border())
            .child(
                div()
                    .flex_none()
                    .px(px(8.))
                    .h(px(22.))
                    .rounded(px(6.))
                    .bg(accent())
                    .flex()
                    .items_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(on_accent())
                    .child(n_picked.to_string()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text())
                    .child(format!("of {} selected", keys.len())),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id}-clear")))
                    .text_size(px(12.))
                    .text_color(accent())
                    .cursor_pointer()
                    .hover(|s| s.text_color(text()))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.tables.clear(id);
                        cx.notify();
                    }))
                    .child("Clear"),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(dim())
                    .child("Click rows to add · Shift+click selects a range"),
            )
            .child(div().flex_1())
            .child(bulk_menu(
                id,
                keys_rc.clone(),
                bulk_actions,
                tables.bulk_menu == Some(id),
                cx,
            ))
    });

    // Body.
    let mut body = div().w_full().flex().flex_col();
    if rows.is_empty() {
        body = body.child(
            div()
                .border_t_1()
                .border_color(border())
                .p_8()
                .flex()
                .justify_center()
                .text_size(px(13.))
                .text_color(muted())
                .child(empty),
        );
    }
    for (n, r) in rows.into_iter().enumerate() {
        let i = first + n;
        let ticked = selectable && tables.is_selected(id, &r.key);
        let clickable = r.on_click.is_some() || selectable;
        // While rows are ticked (or with Shift / Ctrl held) a row click edits the
        // selection; otherwise it runs the row's own action.
        let on_click: Option<ClickHandler> = if selectable {
            let entity = cx.entity();
            let (key, keys) = (r.key.clone(), keys_rc.clone());
            let orig = r.on_click;
            Some(Box::new(
                move |e: &ClickEvent, w: &mut Window, cx: &mut App| {
                    let m = e.modifiers();
                    let handled = entity.update(cx, |this, cx| {
                        let any = keys.iter().any(|k| this.tables.is_selected(id, k));
                        if any || m.shift || m.secondary(cx) {
                            this.tables.click(id, key.clone(), &keys, m.shift);
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    });
                    if !handled {
                        if let Some(f) = &orig {
                            f(e, w, cx);
                        }
                    }
                },
            ))
        } else {
            r.on_click
        };
        let mut row = div()
            .id(SharedString::from(format!("{id}-row-{i}")))
            .w_full()
            .min_h(px(row_height))
            .px_4()
            .border_t_1()
            .border_color(border())
            .flex()
            .items_center()
            .gap_3()
            .when(r.active, |d| d.bg(accent_soft()))
            .when(ticked && !r.active, |d| d.bg(row_hover()))
            .when(!r.active, |d| d.hover(|s| s.bg(row_hover())))
            .when(clickable, |d| d.cursor_pointer())
            .when_some(on_click, |d, f| d.on_click(f));
        if selectable {
            let (key, keys) = (r.key.clone(), keys_rc.clone());
            row = row.child(
                // Same width as the header's checkbox + menu chevron, so columns line up.
                div().w(px(36.)).flex_none().child(checkbox(
                    SharedString::from(format!("{id}-chk-{i}")),
                    ticked,
                    false,
                    Box::new(cx.listener(move |this, e: &ClickEvent, _w, cx| {
                        this.tables
                            .click(id, key.clone(), &keys, e.modifiers().shift);
                        cx.notify();
                    })),
                )),
            );
        }
        for (c, content) in columns.iter().zip(r.cells) {
            row = row.child(c.cell().child(content));
        }
        body = body.child(row);
    }

    // The bulk bar and the pager stay outside the sideways scroll, so their buttons are
    // always visible.
    super::layout::card()
        .w_full()
        .font_family(UI_FONT)
        .children(bulk_bar)
        .child(
            div()
                .id(SharedString::from(format!("{id}-scroll")))
                .w_full()
                .overflow_x_scroll()
                // the mouse wheel scrolls the page; only a sideways gesture (or Shift) moves this
                .restrict_scroll_to_axis()
                .child(
                    div()
                        .w_full()
                        .min_w(px(min_w))
                        .flex()
                        .flex_col()
                        .child(head)
                        .child(body),
                ),
        )
        .when(paged && keys.len() > PAGE_SIZE, |d| {
            d.child(pager(id, first, page_rows, keys.len(), cx))
        })
}

/// Primary line plus a dim caption, the usual first column.
pub fn cell_title(title: impl Into<SharedString>, caption: impl Into<SharedString>) -> AnyElement {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text())
                .truncate()
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(dim())
                .truncate()
                .child(caption.into()),
        )
        .into_any_element()
}

/// Plain cell text; `mono` for addresses, times and ids.
pub fn cell_text(s: impl Into<SharedString>, color: gpui::Rgba, mono: bool) -> AnyElement {
    div()
        .text_size(px(12.))
        .text_color(color)
        .when(mono, |d| d.font_family(MONO_FONT))
        .truncate()
        .child(s.into())
        .into_any_element()
}

fn alpha(mut c: gpui::Rgba, a: f32) -> gpui::Rgba {
    c.a = a;
    c
}

/// Tinted outlined label, e.g. `Host key pinned` or `Windows 11`.
pub fn tint_pill(label: impl Into<SharedString>, color: gpui::Rgba) -> AnyElement {
    div()
        .flex_none()
        .h(px(22.))
        .px(px(9.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .bg(alpha(color, 0.12))
        .border_1()
        .border_color(alpha(color, 0.30))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .whitespace_nowrap()
        .child(label.into())
        .into_any_element()
}

/// Monospace caption above a thin fill bar; `pct` is 0..=1.
pub fn cell_meter(caption: impl Into<SharedString>, pct: f32, color: gpui::Rgba) -> AnyElement {
    let pct = pct.clamp(0.04, 1.);
    div()
        .w_full()
        .max_w(px(112.))
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .text_size(px(11.))
                .font_family(MONO_FONT)
                .text_color(text())
                .child(caption.into()),
        )
        .child(
            div().w_full().h(px(4.)).rounded_full().bg(panel_2()).child(
                div()
                    .h_full()
                    .w(gpui::relative(pct))
                    .rounded_full()
                    .bg(color),
            ),
        )
        .into_any_element()
}

/// Coloured dot and label.
pub fn cell_status(label: impl Into<SharedString>, color: gpui::Rgba) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .child(div().flex_none().size(px(7.)).rounded_full().bg(color))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(label.into()),
        )
        .into_any_element()
}

/// Kind of [`row_action`] button.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Primary,
    Quiet,
    Warn,
}

/// Small icon(+label) button for the actions column. Stops the click reaching the row.
pub fn row_action(
    id: impl Into<SharedString>,
    icon: &'static str,
    label: Option<&'static str>,
    kind: ActionKind,
    faded: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let (bg, fg, hover_bg) = match kind {
        ActionKind::Primary => (accent(), on_accent(), accent_hover()),
        ActionKind::Warn => (warn_soft(), warn(), warn_border()),
        ActionKind::Quiet => (panel_2(), text(), hover()),
    };
    let (bg, fg) = if faded {
        (alpha(bg, 0.35), alpha(fg, 0.6))
    } else {
        (bg, fg)
    };
    div()
        .id(id.into())
        .flex_none()
        .h(px(26.))
        .when(label.is_some(), |d| d.pl(px(8.)).pr(px(10.)))
        .when(label.is_none(), |d| d.w(px(26.)).justify_center())
        .flex()
        .items_center()
        .gap(px(5.))
        .rounded(px(6.))
        .bg(bg)
        .when(kind != ActionKind::Primary, |d| {
            d.border_1().border_color(if kind == ActionKind::Warn {
                warn_border()
            } else {
                border()
            })
        })
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |e, w, cx| {
            cx.stop_propagation();
            on_click(e, w, cx)
        })
        .child(ico(icon, 13., fg))
        .when_some(label, |d, l| d.child(l))
}

/// Actions cell: buttons right-aligned with a small gap.
pub fn cell_actions(buttons: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(6.))
        .children(buttons)
        .into_any_element()
}
