use std::collections::HashMap;

use super::url::is_scheme;

pub(super) struct LinkDefinition<'a> {
    label: &'a str,
    url: &'a str,
    used: bool,
}

#[derive(Default)]
pub(super) struct LinkDefinitions<'a> {
    definitions: Vec<LinkDefinition<'a>>,
    first_by_label: HashMap<&'a str, usize>,
}

impl<'a> LinkDefinition<'a> {
    pub(super) fn parse(line: &'a str) -> Option<Self> {
        let (label, rest) = line.strip_prefix('[')?.split_once("]:")?;
        let url = rest.strip_prefix([' ', '\t'])?.trim();
        let (scheme, _) = url.split_once("://")?;
        is_scheme(scheme.as_bytes()).then_some(Self {
            label,
            url,
            used: false,
        })
    }
}

impl<'a> LinkDefinitions<'a> {
    pub(super) fn add(&mut self, definition: LinkDefinition<'a>) {
        let index = self.definitions.len();
        self.first_by_label.entry(definition.label).or_insert(index);
        self.definitions.push(definition);
    }

    pub(super) fn mark_used(&mut self, label: &str) -> bool {
        let Some(&index) = self.first_by_label.get(label) else {
            return false;
        };
        self.definitions[index].used = true;
        true
    }

    pub(super) fn print(&self, out: &mut String) {
        for used in [true, false] {
            let mut separator = "\n";
            for definition in self
                .definitions
                .iter()
                .filter(|definition| definition.used == used)
            {
                out.push_str(separator);
                out.push('[');
                out.push_str(definition.label);
                out.push_str("]: ");
                out.push_str(definition.url);
                out.push('\n');
                separator = "";
            }
        }
    }
}
