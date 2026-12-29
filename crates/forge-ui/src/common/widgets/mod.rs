mod ac_cards;
mod agent_picker;
mod alert;
mod bug_row;
mod capability_dialogs;
mod capability_shell;
mod clipboard;
mod crumbs_bar;
mod description;
mod detail;
pub mod dialog;
mod empty;
mod entry;
mod file;
mod header;
mod history;
mod import_dialog;
mod kpi;
mod note;
mod scope;
mod scroll_area;
mod section;
mod states;
mod tag;
mod task_detail;
mod task_detail_data;
mod text;
mod wire_card;

pub use ac_cards::{AC_PREVIEW_LIMIT, ExpandToggleFace, ac_card_list, expand_toggle};
pub use agent_picker::{
    AgentPickerOption, AgentPickerState, AgentPickerVariant, agent_picker,
    build_agent_picker_state, selected_agent_index, sync_agent_picker_selection,
};
pub use alert::{danger_alert, warning_alert};
pub use bug_row::{
    BugCopyInput, BugPredecessorView, BugRowAction, BugRowView, bug_row, format_bug_card_copy_text,
    format_bug_copy_text, format_bug_row_copy_text,
};
pub use capability_dialogs::{
    DeleteDialogSpec, DeleteGroupFailure, DeleteTargetGroup, DeleteTargetItem, DialogCallback,
    delete_target_row, open_delete_cascade_dialog, open_unsaved_guard_dialog,
};
pub use capability_shell::{
    CAPABILITY_LIST_CONTEXT, CapabilityEntryItem, CapabilityHeaderActionsSpec, CapabilityListKey,
    ListConfirm, ListDown, ListUp, adjacent_entry_name, capability_entry_card,
    capability_header_actions, capability_left_pane, capability_list_container,
    capability_split_shell, scroll_card_into_view,
};
pub use clipboard::{copy_button, copy_button_with_tooltip};
pub use crumbs_bar::crumbs_bar;
pub use description::{FrontmatterEntry, frontmatter_table, markdown_block, split_frontmatter};
pub use detail::{DetailAction, agent_render_block, detail_head, entry_toggle};
pub use dialog::dialog_footer_buttons;
pub use empty::empty_state;
pub use entry::{EntryCard, entry_card};
pub use file::{FileNode, TreeState, file_list, file_tree_items};
pub use header::{
    AgentSelectState, agent_select, page_header, page_header_with_leading, search_input,
    view_toolbar,
};
pub use history::{HistoryEntry, HistoryLine, HistoryPill, HistoryVerdict, history_card};
pub use import_dialog::{
    ImportConfirm, ImportDialogOptions, ImportDialogState, ImportPage, ImportPreviewView,
    ImportSpec, PreviewAdapter, name_warning_text, open_import_dialog, path_prompt_options,
};
pub use kpi::{KpiCell, KpiClick, KpiTone, kpi_strip, kpi_strip_skeleton, kpi_tone_color};
pub use note::{NoteField, inline_note_block};
pub use scope::{
    ProjectSelectState, SCOPE_PROJECT_HINT, ScopeChoice, project_option_labels, project_select,
    scope_choice_row, target_path_rows,
};
pub use scroll_area::vertical_scroll_area;
pub use section::{command_row, head_count, kv_row, kv_row_w, section_block, segmented};
pub use states::{empty_next, failure_bar, failure_reason, loading_skeleton, next_step_button};
pub use tag::{
    EntryStatus, InstallBadge, MiniBadgeState, PillVariant, TagPreset, branch_pill, chip,
    chip_file, commit_pill, image_format, install_badges, is_image_artifact, mini_badge,
    mini_badge_preset, pill, pill_preset, status_badges, status_pill_variant, status_pills,
    status_tag, status_tag_preset, status_word, tier_chip, user_badge,
};
pub use task_detail::{
    META_LABELS, MetaValue, TaskDialogLinks, TaskDialogState, ac_marks, ac_summary_line, gate_line,
    meta_rows, session_source_label, settlement_view, task_dialog, task_status_of,
    task_status_variant, task_transition_edges,
};
pub use task_detail_data::{TaskDetailLoadFailure, load_task_detail};
pub use text::{mono_text_block, mono_text_lines};
pub use wire_card::{WireTaskCardFace, wire_task_card_rows};
