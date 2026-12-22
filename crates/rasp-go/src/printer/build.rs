use crate::constraint::{self, Expr};

use super::{ESCAPE, Printer};

const fn is_break(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\x0C')
}

fn push_escaped_line(block: &mut Vec<u8>, line: &str) {
    block.push(ESCAPE);
    block.extend_from_slice(line.as_bytes());
    block.push(ESCAPE);
    block.push(b'\n');
}

fn append_lines(out: &mut Vec<u8>, lines: &[u8]) {
    let ends_blank = match out.as_slice() {
        [] => true,
        [.., a, b] => is_break(*a) && is_break(*b),
        [_] => false,
    };
    let starts_blank = lines.first().is_some_and(|byte| is_break(*byte));
    let skip = usize::from(ends_blank && starts_blank);
    out.extend_from_slice(&lines[skip..]);
}

impl Printer<'_, '_> {
    fn line_at(&self, start: usize) -> &[u8] {
        let rest = &self.output[start..];
        let length = memchr::memchr2(b'\n', b'\x0C', rest).map_or(rest.len(), |index| index + 1);
        &rest[..length]
    }

    fn comment_text_at(&self, start: usize) -> &str {
        let rest = self.output[start..].strip_prefix(&[ESCAPE]).unwrap_or(&[]);
        let length = memchr::memchr3(ESCAPE, b'\n', b'\x0C', rest).unwrap_or(rest.len());
        std::str::from_utf8(&rest[..length]).unwrap_or_default()
    }

    fn latest_build_position(&self) -> usize {
        let output = &self.output;
        let mut insert = 0;
        let mut pos = 0;
        loop {
            let mut blank = true;
            while matches!(output.get(pos), Some(b' ' | b'\t')) {
                pos += 1;
            }
            if pos + 3 < output.len() && output[pos..].starts_with(&[ESCAPE, b'/', b'/']) {
                blank = false;
                while output.get(pos).is_some_and(|byte| !is_break(*byte)) {
                    pos += 1;
                }
            }
            if !output.get(pos).is_some_and(|byte| is_break(*byte)) {
                return insert;
            }
            pos += 1;
            if blank {
                insert = pos;
            }
        }
    }

    fn build_expression(&self) -> Option<Expr> {
        match self.go_build.as_slice() {
            [] => {
                let mut lines = self.plus_build.iter();
                let mut all = constraint::parse(self.comment_text_at(*lines.next()?)).ok()?;
                for pos in lines {
                    let next = constraint::parse(self.comment_text_at(*pos)).ok()?;
                    all = Expr::And(Box::new(all), Box::new(next));
                }
                Some(all)
            }
            [single] => constraint::parse(self.comment_text_at(*single)).ok(),
            _ => None,
        }
    }

    fn build_block(&self) -> Vec<u8> {
        let mut block = Vec::new();
        if let Some(expression) = self.build_expression() {
            push_escaped_line(&mut block, &format!("//go:build {expression}"));
            if !self.plus_build.is_empty() {
                let lines = constraint::plus_build_lines(&expression)
                    .unwrap_or_else(|error| vec![format!("// +build error: {error}")]);
                for line in &lines {
                    push_escaped_line(&mut block, line);
                }
            }
        } else {
            for pos in self.go_build.iter().chain(&self.plus_build) {
                block.extend_from_slice(self.line_at(*pos));
            }
        }
        block.push(b'\n');
        block
    }

    pub(super) fn fix_build_lines(&mut self) {
        if self.go_build.is_empty() && self.plus_build.is_empty() {
            return;
        }
        let mut insert = self.latest_build_position();
        if let Some(first) = self.go_build.first().filter(|first| **first < insert) {
            insert = *first;
        } else if let Some(first) = self.plus_build.first().filter(|first| **first < insert) {
            insert = *first;
        }
        let block = self.build_block();
        let mut deleted: Vec<usize> = self
            .go_build
            .iter()
            .chain(&self.plus_build)
            .copied()
            .collect();
        deleted.sort_unstable();
        let mut after = Vec::with_capacity(self.output.len());
        let mut start = insert;
        for end in deleted {
            if end < start {
                continue;
            }
            append_lines(&mut after, &self.output[start..end]);
            start = end + self.line_at(end).len();
        }
        append_lines(&mut after, &self.output[start..]);
        if let [.., a, b] = after.as_slice()
            && is_break(*a)
            && is_break(*b)
        {
            let _ = after.pop();
        }
        self.output.truncate(insert);
        self.output.extend_from_slice(&block);
        self.output.extend_from_slice(&after);
    }
}
