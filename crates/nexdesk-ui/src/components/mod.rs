//! Shared UI building blocks. Components depend on `theme` and GPUI only, except the few
//! wrappers in `button` that call into `NexDeskApp`.

mod button;
mod feedback;
mod form;
mod icon;
mod keys;
mod layout;
mod modal;
mod popup;
mod pref;
pub mod table;

pub use button::{action_button, icon_button, toolbar_button, toolbar_button_dyn, Button, Variant};
pub use feedback::{badge, empty_card, status_dot, status_pill, Tone};
pub use form::{
    form_checkbox, form_error, form_field, form_footer, form_icon_checkbox, form_icon_field,
    form_icon_select, form_modal, form_modal_titled, form_panel, form_row, form_select,
    form_select_option,
};
pub use icon::{ico, icon_tile};
pub use keys::{keycap, keys};
pub use layout::{
    card, dot_tooltip, info_hint, nav_tooltip, page_header, segmented, segmented_labels, stat_card,
    title_with_info,
};
pub use modal::{modal_card, modal_overlay};
pub use popup::popup_header;
pub use pref::{pref_group, pref_row};
