use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tree::{TreeItem, tree};

pub use gpui_kit::component::tree::TreeState;
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, SharedString, Styled as _, px};

#[derive(Clone, Debug)]
pub struct FileNode {
    pub rel: String,
    pub name: String,
    pub depth: usize,
}

#[must_use]
pub fn file_tree_items(nodes: &[FileNode]) -> Vec<TreeItem> {
    build_level(nodes, 0).0
}

fn build_level(nodes: &[FileNode], depth: usize) -> (Vec<TreeItem>, usize) {
    let mut items = Vec::new();
    let mut i = 0;
    while nodes.get(i).is_some_and(|node| node.depth == depth) {
        let node = &nodes[i];
        i += 1;
        let (children, consumed) = if nodes.get(i).is_some_and(|next| next.depth > depth) {
            build_level(&nodes[i..], depth + 1)
        } else {
            (Vec::new(), 0)
        };
        let mut item = TreeItem::new(node.rel.as_str(), node.name.as_str());
        if !children.is_empty() {
            item = item.children(children).expanded(true);
        }
        items.push(item);
        i += consumed;
    }
    (items, i)
}

#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "树节点缩进深度为个位数，转 f32 无精度风险"
)]
pub fn file_list(cx: &App, state: &Entity<TreeState>) -> impl IntoElement {
    let mono = cx.theme().mono_font_family.clone();
    tree(state, move |_, entry, _, _, _| {
        ListItem::new(SharedString::from(format!("file-tree-{}", entry.item().id)))
            .h(px(26.))
            .flex_shrink_0()
            .pl(px(entry.depth() as f32 * 14. + 6.))
            .pr(px(6.))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .font_family(mono.clone())
            .text_size(px(12.))
            .child(entry.item().label.clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(rel: &str, depth: usize) -> FileNode {
        let name = std::path::Path::new(rel).file_name().map_or_else(
            || rel.to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        FileNode {
            rel: rel.to_string(),
            name,
            depth,
        }
    }

    #[test]
    fn nested_nodes_fold_into_expanded_directories() {
        let nodes = [
            node("SKILL.md", 0),
            node("refs", 0),
            node("refs/notes.md", 1),
        ];
        let items = file_tree_items(&nodes);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id.as_str(), "SKILL.md");
        assert!(!items[0].is_folder());
        assert!(items[1].is_folder());
        assert!(items[1].is_expanded());
        assert_eq!(items[1].children[0].id.as_str(), "refs/notes.md");
        assert!(!items[1].children[0].is_folder());
    }

    #[test]
    fn deep_paths_nest_recursively() {
        let nodes = [
            node("a", 0),
            node("a/b", 1),
            node("a/b/c.md", 2),
            node("top.md", 0),
        ];
        let items = file_tree_items(&nodes);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].children[0].children[0].id.as_str(), "a/b/c.md");
        assert!(items[0].is_expanded());
        assert!(items[0].children[0].is_expanded());
    }
}
