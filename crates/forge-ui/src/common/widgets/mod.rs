mod alert;
mod clipboard;
mod crumbs_bar;
mod description;
mod detail;
mod dialog;
mod empty;
mod entry;
mod file;
mod header;
mod history;
mod kpi;
mod multi_select;
mod note;
mod section;
mod tag;
mod text;

pub use alert::{danger_alert, warning_alert};
pub use clipboard::copy_button;
pub use crumbs_bar::crumbs_bar;
pub use description::{FrontmatterEntry, frontmatter_table, markdown_block, split_frontmatter};
pub use detail::{
    DetailAction, agent_render_block, detail_badges, detail_head, entry_toggle, install_pick_row,
};
pub use dialog::dialog_footer_buttons;
pub use empty::empty_state;
pub use entry::{EntryCard, entry_card};
pub use file::{FileNode, TreeState, file_list, file_tree_items};
pub use header::{
    AgentSelectState, ReportLine, agent_select, page_header, render_report, search_input,
    view_toolbar,
};
pub use history::{HistoryEntry, HistoryLine, HistoryPill, HistoryVerdict, history_card};
pub use kpi::{KpiCell, KpiClick, KpiTone, kpi_strip, kpi_strip_skeleton, kpi_tone_color};
pub use multi_select::{
    MULTI_SELECT_LABEL_BUDGET, MultiSelectItem, multi_select, multi_select_label,
};
pub use note::{
    FloatingPanelCtl, FloatingPanelHandlers, FloatingPanelState, MouseHandler, NoteField,
    floating_note_panel,
};
pub use section::{command_row, head_count, kv_row, section_block, segmented};
pub use tag::{
    EntryStatus, InstallBadge, MiniBadgeState, PillVariant, TagPreset, install_badges, mini_badge,
    mini_badge_preset, pill, pill_preset, status_badges, status_pill_variant, status_pills,
    status_tag, status_tag_preset, status_word,
};
pub use text::{mono_text_block, mono_text_lines};
mod alert;
mod clipboard;
mod crumbs_bar;
mod description;
mod detail;
mod dialog;
mod empty;
mod entry;
mod file;
mod header;
mod history;
mod kpi;
mod multi_select;
mod note;
mod section;
mod tag;
mod text;

pub use alert::{danger_alert, warning_alert};
pub use clipboard::copy_button;
pub use crumbs_bar::crumbs_bar;
pub use description::{FrontmatterEntry, frontmatter_table, markdown_block, split_frontmatter};
pub use detail::{
    DetailAction, agent_render_block, detail_badges, detail_head, entry_toggle, install_pick_row,
};
pub use dialog::dialog_footer_buttons;
pub use empty::empty_state;
pub use entry::{EntryCard, entry_card};
pub use file::{FileNode, TreeState, file_list, file_tree_items};
pub use header::{
    AgentSelectState, ReportLine, agent_select, page_header, render_report, search_input,
    view_toolbar,
};
pub use history::{HistoryEntry, HistoryLine, HistoryPill, HistoryVerdict, history_card};
pub use kpi::{KpiCell, KpiClick, KpiTone, kpi_strip, kpi_strip_skeleton, kpi_tone_color};
pub use multi_select::{
    MULTI_SELECT_LABEL_BUDGET, MultiSelectItem, multi_select, multi_select_label,
};
pub use note::{
    FloatingPanelCtl, FloatingPanelHandlers, FloatingPanelState, MouseHandler, NoteField,
    floating_note_panel,
};
pub use section::{command_row, head_count, kv_row, section_block, segmented};
pub use tag::{
    EntryStatus, InstallBadge, MiniBadgeState, PillVariant, TagPreset, chip_file, install_badges,
    is_image_artifact, mini_badge, mini_badge_preset, pill, pill_preset, status_badges,
    status_pill_variant, status_pills, status_tag, status_tag_preset, status_word,
};
pub use text::{mono_text_block, mono_text_lines};
