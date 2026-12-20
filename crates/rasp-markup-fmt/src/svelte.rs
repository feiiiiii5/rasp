use crate::ast::{Attribute, Node, NodeKind, Root};

enum Part {
    Options,
    Module,
    Instance,
    Style,
}

fn part(node: &Node) -> Option<Part> {
    let NodeKind::Element(element) = &node.kind else {
        return None;
    };
    if element.tag_name.eq_ignore_ascii_case("svelte:options") {
        return Some(Part::Options);
    }
    if element.tag_name.eq_ignore_ascii_case("style") {
        return Some(Part::Style);
    }
    if !element.tag_name.eq_ignore_ascii_case("script") {
        return None;
    }
    let module = element.attrs.iter().any(|attr| match attr {
        Attribute::Native(native) => {
            native.name == "module"
                || native.name == "context"
                    && native.value.is_some_and(|(value, _)| value == "module")
        }
        _ => false,
    });
    Some(if module { Part::Module } else { Part::Instance })
}

fn is_blank(node: &Node) -> bool {
    matches!(&node.kind, NodeKind::Text(text) if text.raw.trim().is_empty())
}

pub(crate) fn top_level_parts(root: Root<'_>) -> Vec<Root<'_>> {
    let mut options = Vec::new();
    let mut module = Vec::new();
    let mut instance = Vec::new();
    let mut markup = Vec::new();
    let mut styles = Vec::new();
    let mut pending = Vec::new();
    let mut after_part = false;
    for node in root.children {
        if let Some(found) = part(&node) {
            let bucket = match found {
                Part::Options => &mut options,
                Part::Module => &mut module,
                Part::Instance => &mut instance,
                Part::Style => &mut styles,
            };
            bucket.append(&mut pending);
            bucket.push(node);
            after_part = true;
        } else if is_blank(&node) {
            if after_part {
                after_part = false;
            } else if pending.is_empty() {
                markup.push(node);
            } else {
                pending.push(node);
            }
        } else {
            after_part = false;
            markup.append(&mut pending);
            if matches!(node.kind, NodeKind::Comment(..)) {
                pending.push(node);
            } else {
                markup.push(node);
            }
        }
    }
    markup.append(&mut pending);
    [options, module, instance, markup, styles]
        .into_iter()
        .filter(|children| children.iter().any(|node| !is_blank(node)))
        .map(|children| Root { children })
        .collect()
}

pub(crate) fn has_adjacent_text(part: &Root<'_>) -> bool {
    part.children.windows(2).any(|pair| {
        matches!(
            pair,
            [
                Node {
                    kind: NodeKind::Text(..),
                    ..
                },
                Node {
                    kind: NodeKind::Text(..),
                    ..
                }
            ]
        )
    })
}
