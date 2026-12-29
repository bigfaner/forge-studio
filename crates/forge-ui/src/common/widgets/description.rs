use gpui_kit::InteractiveElement as _;
use gpui_kit::base::text::markdown;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList, DescriptionText};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, Styled as _, TestSupportExt as _, div, px,
};

#[derive(Debug)]
pub struct FrontmatterEntry {
    pub key: String,
    pub value: String,
}

#[must_use]
pub fn split_frontmatter(source: &str) -> Option<(Vec<FrontmatterEntry>, &str)> {
    let body_start = source
        .strip_prefix("---\r\n")
        .or_else(|| source.strip_prefix("---\n"))?;
    let closing = body_start.find("\n---")?;
    let rest = body_start[closing + 1..].strip_prefix("---")?;
    if !rest.is_empty() && !rest.starts_with('\n') && !rest.starts_with("\r\n") {
        return None;
    }
    let body = rest
        .strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix('\n'))
        .unwrap_or(rest);
    let body = body.trim_start_matches(['\r', '\n']);
    let fm = body_start[..closing]
        .strip_suffix('\r')
        .unwrap_or(&body_start[..closing]);
    let entries = frontmatter_entries(fm)?;
    (!entries.is_empty()).then_some((entries, body))
}

#[derive(Clone, Copy, Debug)]
enum FrontmatterBlock {
    Literal,
    Folded,
    List,
}

fn frontmatter_indent(line: &str) -> usize {
    line.bytes().take_while(|byte| *byte == b' ').count()
}

fn take_block_continuation(
    style: Option<FrontmatterBlock>,
    lines: &mut Vec<String>,
    line: &str,
    scalar_indent: &mut usize,
    folded_blank: &mut bool,
) -> bool {
    let indented = line.is_empty() || line.starts_with([' ', '\t']);
    match style {
        Some(FrontmatterBlock::Literal) if indented && !line.is_empty() => {
            if *scalar_indent == 0 {
                *scalar_indent = frontmatter_indent(line);
            }
            lines.push(line[(*scalar_indent).min(line.len())..].to_string());
            true
        }
        Some(FrontmatterBlock::Folded) if indented => {
            if line.is_empty() {
                if !lines.is_empty() && !*folded_blank {
                    lines.push(String::new());
                }
                *folded_blank = true;
                return true;
            }
            *scalar_indent = (*scalar_indent).max(frontmatter_indent(line));
            let content = &line.trim_end()[(*scalar_indent).min(line.trim_end().len())..];
            match lines.last_mut() {
                Some(last) if !last.is_empty() => {
                    last.push(' ');
                    last.push_str(content);
                }
                Some(last) => *last = content.to_string(),
                None => lines.push(content.to_string()),
            }
            *folded_blank = false;
            true
        }
        Some(FrontmatterBlock::List) if line.trim_start().starts_with("- ") => {
            lines.push(line.trim_start()["- ".len()..].trim().to_string());
            true
        }
        _ => false,
    }
}

fn frontmatter_entries(front: &str) -> Option<Vec<FrontmatterEntry>> {
    let mut entries: Vec<FrontmatterEntry> = Vec::new();
    let mut pending: Option<(String, Option<FrontmatterBlock>, Vec<String>)> = None;
    let mut folded_blank = false;
    let mut scalar_indent = 0usize;

    for line in front.lines() {
        let line = line.trim_end_matches('\r');

        if let Some((_, style, lines)) = &mut pending
            && take_block_continuation(*style, lines, line, &mut scalar_indent, &mut folded_blank)
        {
            continue;
        }
        if let Some((key, _, lines)) = pending.take() {
            entries.push(FrontmatterEntry {
                key,
                value: lines.join("\n"),
            });
        }

        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            return None;
        }

        let (key, value) = line.split_once(':')?;
        let key = key.trim();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return None;
        }

        let style = match value.trim() {
            "|-" | "|" => Some(FrontmatterBlock::Literal),
            ">-" | ">" => Some(FrontmatterBlock::Folded),
            "" => Some(FrontmatterBlock::List),
            _ => None,
        };
        pending = Some((
            key.to_string(),
            style,
            style.map_or_else(|| vec![value.trim().to_string()], |_| Vec::new()),
        ));
    }

    if let Some((key, _, lines)) = pending.take() {
        entries.push(FrontmatterEntry {
            key,
            value: lines.join("\n"),
        });
    }
    Some(entries)
}

#[must_use]
pub fn frontmatter_table(cx: &App, entries: &[FrontmatterEntry]) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let items = entries.iter().map(|entry| {
        DescriptionItem::new(DescriptionText::AnyElement(
            div()
                .font_family(mono.clone())
                .text_size(px(12.))
                .child(entry.key.clone())
                .into_any_element(),
        ))
        .value(DescriptionText::AnyElement(
            div()
                .children(
                    entry
                        .value
                        .lines()
                        .map(|line| div().child(line.to_string())),
                )
                .into_any_element(),
        ))
    });
    div()
        .id("frontmatter-table")
        .test_support()
        .child(
            DescriptionList::horizontal()
                .columns(1)
                .label_width(px(150.))
                .children(items),
        )
        .into_any_element()
}

#[must_use]
pub fn markdown_block(cx: &App, source: &str) -> AnyElement {
    let (entries, body) = split_frontmatter(source).map_or((Vec::new(), source), |(e, b)| (e, b));
    v_flex()
        .p_4()
        .gap_3()
        .when(!entries.is_empty(), |col| {
            col.child(frontmatter_table(cx, &entries))
        })
        .child(
            div().id("markdown-body").test_support().child(
                markdown(body.trim_start_matches('\n'))
                    .markdown_extensions(crate::diagrams::markdown::extensions()),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_plain_frontmatter() {
        let (entries, body) =
            split_frontmatter("---\nname: demo\ndescription: 说明\n---\n\n# 正文\n")
                .expect("frontmatter");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].key, "name");
        assert_eq!(entries[0].value, "demo");
        assert_eq!(entries[1].value, "说明");
        assert_eq!(body, "# 正文\n");
    }

    #[test]
    fn splits_list_and_block_scalars() {
        let (entries, _) = split_frontmatter(
            "---\ntools:\n  - read\n  - write\nnotes: |-\n  第一行\n  第二行\nsummary: >-\n  折叠一段\n  折叠二段\n\n  新段落\n---\n正文",
        )
        .expect("frontmatter");
        assert_eq!(entries[0].value, "read\nwrite");
        assert_eq!(entries[1].value, "第一行\n第二行");
        assert_eq!(entries[2].value, "折叠一段 折叠二段\n新段落");
    }

    #[test]
    fn splits_crlf_frontmatter() {
        let (entries, body) =
            split_frontmatter("---\r\nname: demo\r\ndescription: 说明\r\n---\r\n\r\n# 正文\r\n")
                .expect("crlf frontmatter");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].key, "name");
        assert_eq!(entries[1].value, "说明");
        assert_eq!(body, "# 正文\r\n");
    }

    #[test]
    fn no_frontmatter_or_unclosed_yields_none() {
        assert!(split_frontmatter("# 正文\n没有 frontmatter").is_none());
        assert!(split_frontmatter("---\nname: demo\n正文").is_none());
        assert!(split_frontmatter("---\nname: demo\n----\n正文").is_none());
        assert!(split_frontmatter("---\nconfig:\n  theme: dark\n---\n正文").is_none());
    }
}
