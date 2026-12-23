use sqruff_lib_core::dialects::init::DialectKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Word,
    Quoted,
    Symbol,
    Raw,
    Comment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Token<'a> {
    pub(super) kind: Kind,
    pub(super) text: &'a str,
    pub(super) start: usize,
    pub(super) member: bool,
    pub(super) complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Syntax {
    dialect: DialectKind,
    escapes: bool,
    placeholders: bool,
}

impl Syntax {
    pub(super) fn readings(dialect: DialectKind, placeholders: bool) -> Vec<Self> {
        let main = Self::new(dialect, placeholders);
        let other = Self {
            escapes: !main.escapes,
            ..main
        };
        if main.is_ambiguous() {
            vec![main, other]
        } else {
            vec![main]
        }
    }

    pub(super) const fn new(dialect: DialectKind, placeholders: bool) -> Self {
        Self {
            dialect,
            escapes: matches!(
                dialect,
                DialectKind::Ansi
                    | DialectKind::Redshift
                    | DialectKind::Athena
                    | DialectKind::Mysql
                    | DialectKind::Mariadb
                    | DialectKind::Bigquery
                    | DialectKind::Hive
                    | DialectKind::Sparksql
                    | DialectKind::Databricks
                    | DialectKind::Impala
                    | DialectKind::Clickhouse
                    | DialectKind::Snowflake
                    | DialectKind::Doris
                    | DialectKind::Starrocks
            ),
            placeholders,
        }
    }

    pub(super) const fn is_ambiguous(self) -> bool {
        matches!(
            self.dialect,
            DialectKind::Ansi | DialectKind::Redshift | DialectKind::Athena
        )
    }

    const fn postgres(self) -> bool {
        joins_operators(self.dialect)
    }

    const fn mysql(self) -> bool {
        matches!(
            self.dialect,
            DialectKind::Mysql | DialectKind::Mariadb | DialectKind::Doris | DialectKind::Starrocks
        )
    }

    const fn hive(self) -> bool {
        matches!(
            self.dialect,
            DialectKind::Hive
                | DialectKind::Impala
                | DialectKind::Sparksql
                | DialectKind::Databricks
        )
    }

    pub(super) const fn clickhouse(self) -> bool {
        matches!(self.dialect, DialectKind::Clickhouse)
    }

    const fn ansi(self) -> bool {
        matches!(self.dialect, DialectKind::Ansi)
    }

    const fn starts_account(self, byte: u8) -> bool {
        byte == b'@' && (self.mysql() || self.ansi())
    }

    pub(super) const fn calls_need_brackets(self) -> bool {
        matches!(self.dialect, DialectKind::Mysql | DialectKind::Mariadb)
    }

    pub(super) const fn dialect(self) -> DialectKind {
        self.dialect
    }

    pub(super) fn escapes_after(self, prefix: &str) -> bool {
        let raw = matches!(
            self.dialect,
            DialectKind::Sparksql | DialectKind::Databricks
        ) && prefix.starts_with('r');
        !raw && (self.escapes || prefix == "e")
    }

    const fn nests_comments(self) -> bool {
        matches!(
            self.dialect,
            DialectKind::Postgres
                | DialectKind::Greenplum
                | DialectKind::Redshift
                | DialectKind::Materialize
                | DialectKind::Duckdb
                | DialectKind::Tsql
                | DialectKind::Db2
                | DialectKind::Clickhouse
                | DialectKind::Sparksql
                | DialectKind::Databricks
        )
    }

    const fn word_sign(self, byte: u8) -> bool {
        match byte {
            b'$' => true,
            b'#' => matches!(
                self.dialect,
                DialectKind::Tsql | DialectKind::Oracle | DialectKind::Db2
            ),
            b'@' => matches!(
                self.dialect,
                DialectKind::Tsql | DialectKind::Snowflake | DialectKind::Databricks
            ),
            _ => false,
        }
    }
}

pub(super) const fn joins_operators(dialect: DialectKind) -> bool {
    matches!(
        dialect,
        DialectKind::Postgres
            | DialectKind::Greenplum
            | DialectKind::Redshift
            | DialectKind::Materialize
            | DialectKind::Duckdb
            | DialectKind::Vertica
    )
}

const SYMBOLS: &[&str] = &[
    "->>", "<=>", "#>>", "!~*", "||/", "<<=", ">>=", "<->", "...", "::", ":=", "->", "=>", "<=",
    ">=", "<>", "!=", "||", "&&", "<<", ">>", "==", "**", "+=", "-=", "*=", "/=", "%=", "^=", "|=",
    "&=", "!<", "!>", "..", "~*", "!~", "#>", "#-", "@>", "<@", "?|", "?&", "@@", "@?", "|/", "|>",
    "//", "^@", "~~",
];

const NEVER_BEFORE_A_VARIABLE: &[&str] = &["<@", "^@"];

const PREFIXES: &[&str] = &[
    "e", "n", "b", "x", "r", "br", "rb", "u&", "q", "nq", "_utf8",
];

const END_OF_ROWS: &str = "\\.";

pub(super) const NESTED_TYPES: &[&str] = &[
    "array",
    "map",
    "row",
    "struct",
    "table",
    "uniontype",
    "nullable",
];

const BEFORE_A_TABLE: &[&str] = &[
    "exists", "from", "into", "join", "schema", "table", "update", "view",
];

const LINE_COMMANDS: &[&str] = &[
    "accept", "break", "btitle", "clear", "col", "column", "connect", "conn", "def", "define",
    "exec", "execute", "exit", "host", "pause", "print", "prompt", "quit", "rem", "remark", "set",
    "show", "spool", "start", "ttitle", "undefine", "var", "variable", "whenever",
];

fn copies_rows(command: &str) -> bool {
    let command = command.trim_end_matches(';').to_ascii_lowercase();
    command.starts_with("\\copy ") && command.split_whitespace().any(|word| word == "stdin")
}

fn is_sqlplus_command(word: &str, rest: &str) -> bool {
    let next = rest.split_whitespace().next().unwrap_or("");
    let is = |name: &str| word.eq_ignore_ascii_case(name);
    let before = |names: &[&str]| names.iter().any(|name| next.eq_ignore_ascii_case(name));
    let statement = (is("set") && before(&["transaction", "role", "constraint", "constraints"]))
        || (is("execute") && before(&["immediate"]))
        || (is("exit") && before(&["when"]));
    LINE_COMMANDS.iter().any(|name| is(name))
        && !statement
        && rest.bytes().next().is_none_or(|byte| byte <= b' ')
}

pub(super) struct Lexer<'a> {
    text: &'a str,
    syntax: Syntax,
    at: usize,
    place: Place,
    depth: usize,
    angles: usize,
    head: Head,
    previous: Previous,
    never_closed: Vec<&'static str>,
    plain_until: usize,
}

struct Place {
    line: bool,
    statement: bool,
    spaced: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Head {
    None,
    Copy,
    CopyFrom,
    CopyInput,
    CopiedRows,
    Insert,
    InsertFormat,
    InsertedRows,
    Setting,
    Create,
    Script,
    ScriptBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Previous {
    Start,
    Operand,
    Type,
    Table,
    Dot,
    Other,
}

impl Previous {
    const fn is_free(self) -> bool {
        !matches!(self, Self::Operand | Self::Type | Self::Table)
    }
}

const fn is_operator(byte: u8) -> bool {
    matches!(
        byte,
        b'~' | b'!'
            | b'@'
            | b'#'
            | b'%'
            | b'^'
            | b'&'
            | b'|'
            | b'?'
            | b'+'
            | b'-'
            | b'*'
            | b'/'
            | b'<'
            | b'>'
            | b'='
    )
}

const fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

impl<'a> Lexer<'a> {
    pub(super) const fn new(text: &'a str, syntax: Syntax) -> Self {
        Self {
            text,
            syntax,
            at: 0,
            place: Place {
                line: true,
                statement: true,
                spaced: false,
            },
            depth: 0,
            angles: 0,
            head: Head::None,
            previous: Previous::Start,
            never_closed: Vec::new(),
            plain_until: 0,
        }
    }

    fn byte(&self, at: usize) -> u8 {
        self.text.as_bytes().get(at).copied().unwrap_or(0)
    }

    fn rest(&self, at: usize) -> &'a str {
        self.text.get(at..).unwrap_or("")
    }

    fn starts(&self, at: usize, with: &str) -> bool {
        self.text
            .as_bytes()
            .get(at..at + with.len())
            .is_some_and(|found| found.eq_ignore_ascii_case(with.as_bytes()))
    }

    fn line_end(&self, at: usize) -> usize {
        memchr::memchr2(b'\n', b'\r', self.rest(at).as_bytes())
            .map_or(self.text.len(), |found| at + found)
    }

    fn word_end(&self, mut at: usize) -> usize {
        loop {
            let byte = self.byte(at);
            if !(is_word(byte) || self.syntax.word_sign(byte)) {
                return at;
            }
            at += 1;
        }
    }

    fn after(&self, at: usize, found: &str) -> usize {
        memchr::memmem::find(self.rest(at).as_bytes(), found.as_bytes())
            .map_or(usize::MAX, |place| at + place + found.len())
    }

    fn closed_after(&mut self, at: usize, close: &'static str) -> Option<usize> {
        if self.never_closed.contains(&close) {
            return None;
        }
        let end = self.after(at, close);
        if end == usize::MAX {
            self.never_closed.push(close);
            return None;
        }
        Some(end)
    }

    fn quoted_end(&self, open: usize, escapes: bool) -> usize {
        let quote = self.byte(open);
        let bytes = self.text.as_bytes();
        let mut at = open + 1;
        loop {
            let rest = bytes.get(at..).unwrap_or_default();
            let found = if escapes {
                memchr::memchr2(quote, b'\\', rest)
            } else {
                memchr::memchr(quote, rest)
            };
            let Some(found) = found else {
                return usize::MAX;
            };
            at += found;
            if self.byte(at) == quote && self.byte(at + 1) != quote {
                return at + 1;
            }
            at += 2;
        }
    }

    fn string_end(&self, open: usize, escapes: bool) -> usize {
        let triple = match self.byte(open) {
            b'\'' => "'''",
            _ => "\"\"\"",
        };
        if self.syntax.dialect == DialectKind::Bigquery && self.starts(open, triple) {
            let mut at = open + 3;
            loop {
                if at >= self.text.len() {
                    return usize::MAX;
                }
                if self.starts(at, triple) {
                    return at + 3;
                }
                at += if self.byte(at) == b'\\' { 2 } else { 1 };
            }
        }
        self.quoted_end(open, escapes)
    }

    fn oracle_quote_end(&self, open: usize) -> usize {
        let Some(mark) = self.rest(open + 1).chars().next() else {
            return usize::MAX;
        };
        let close = match mark {
            '[' => ']',
            '(' => ')',
            '{' => '}',
            '<' => '>',
            other => other,
        };
        self.after(open + 1 + mark.len_utf8(), &format!("{close}'"))
    }

    fn comment_end(&self, open: usize) -> usize {
        if !self.syntax.nests_comments() {
            return self.after(open + 2, "*/");
        }
        let bytes = self.text.as_bytes();
        let mut depth = 1_usize;
        let mut at = open + 2;
        while let Some(found) = memchr::memchr2(b'*', b'/', bytes.get(at..).unwrap_or_default()) {
            at += found;
            if self.starts(at, "*/") {
                depth -= 1;
                at += 2;
                if depth == 0 {
                    return at;
                }
            } else if self.starts(at, "/*") {
                depth += 1;
                at += 2;
            } else {
                at += 1;
            }
        }
        usize::MAX
    }

    fn dollar_end(&self, open: usize) -> Option<usize> {
        let mut tag = open + 1;
        while is_word(self.byte(tag)) {
            tag += 1;
        }
        if self.byte(tag) != b'$' || self.byte(open + 1).is_ascii_digit() {
            return None;
        }
        let end = self.after(tag + 1, self.text.get(open..=tag)?);
        (end != usize::MAX).then_some(end)
    }

    fn is_line_comment(&self) -> bool {
        let at = self.at;
        let next = self.byte(at + 1);
        match self.byte(at) {
            b'-' if next == b'-' => {
                !self.syntax.calls_need_brackets() || matches!(self.byte(at + 2), 0..=b' ')
            }
            b'#' => match self.syntax.dialect {
                DialectKind::Mysql
                | DialectKind::Mariadb
                | DialectKind::Doris
                | DialectKind::Starrocks
                | DialectKind::Bigquery
                | DialectKind::Snowflake => true,
                DialectKind::Clickhouse => matches!(next, b' ' | b'!'),
                DialectKind::Ansi => self.place.line || !is_word(next) && next != b'#',
                _ => false,
            },
            b'/' if next == b'/' => self.syntax.dialect == DialectKind::Snowflake,
            _ => false,
        }
    }

    fn line_is(&self, word: &str) -> bool {
        let line = self.text.get(self.at..self.line_end(self.at)).unwrap_or("");
        line.trim().eq_ignore_ascii_case(word)
    }

    fn whole_line(&self) -> Option<usize> {
        let at = self.at;
        let first = self.byte(at);
        if first == b'\\' && !(self.syntax.mysql() && self.byte(at + 1) == b'N') {
            return Some(self.line_end(at));
        }
        if !self.place.line {
            return None;
        }
        let end = self.line_end(at);
        let dialect = self.syntax.dialect;
        let word = self.text.get(at..self.word_end(at)).unwrap_or("");
        let is = |name: &str| word.eq_ignore_ascii_case(name);
        let rest = self.text.get(at + word.len()..end).unwrap_or("");
        let name_follows = self.byte(at + 1).is_ascii_alphabetic();
        let alone = match dialect {
            DialectKind::Tsql => first == b':' && name_follows,
            DialectKind::Sqlite | DialectKind::Duckdb => {
                self.place.statement && first == b'.' && name_follows
            }
            DialectKind::Snowflake => self.place.statement && first == b'!' && name_follows,
            DialectKind::Oracle => {
                (first == b'/' && self.line_is("/"))
                    || (self.place.statement
                        && self.depth == 0
                        && (first == b'@' || is_sqlplus_command(word, rest)))
            }
            DialectKind::Exasol | DialectKind::Ansi => first == b'/' && self.line_is("/"),
            _ => false,
        };
        if alone {
            return Some(end);
        }
        if matches!(dialect, DialectKind::Tsql | DialectKind::Ansi) && is("go") {
            let code = rest.split_once("--").map_or(rest, |(code, _)| code);
            if code.trim().bytes().all(|byte| byte.is_ascii_digit()) {
                return Some(at + word.len() + code.len());
            }
        }
        let client = is("delimiter") || (self.place.statement && is("source"));
        if (self.syntax.mysql() || self.syntax.ansi()) && client && rest.starts_with(' ') {
            return Some(end);
        }
        None
    }

    fn token(&mut self, kind: Kind, end: usize) -> Token<'a> {
        let start = self.at;
        let complete = end <= self.text.len();
        let mut end = end.min(self.text.len());
        while !self.text.is_char_boundary(end) {
            end += 1;
        }
        let text = self.text.get(start..end).unwrap_or("");
        let member = self.previous == Previous::Dot;
        self.at = end;
        if kind != Kind::Comment {
            self.place.line = false;
            self.place.statement = false;
        }
        Token {
            kind,
            text,
            start,
            member,
            complete,
        }
    }

    fn trimmed(&mut self, end: usize) -> Token<'a> {
        let text = self.text.get(self.at..end).unwrap_or("");
        let end = self.at + text.trim_end().len();
        self.token(Kind::Raw, end)
    }

    fn resource_end(&self) -> Option<usize> {
        if !(self.syntax.hive() && self.place.statement && self.starts(self.at, "add")) {
            return None;
        }
        let rest = self.rest(self.at + 3);
        let kind = rest.split_whitespace().next()?;
        let resource = ["jar", "jars", "file", "files", "archive", "archives"]
            .iter()
            .any(|name| kind.eq_ignore_ascii_case(name));
        (resource && rest.starts_with(char::is_whitespace)).then(|| {
            memchr::memchr(b';', rest.as_bytes())
                .map_or(self.text.len(), |found| self.at + 3 + found)
        })
    }

    fn setting(&mut self) -> Option<Token<'a>> {
        let end = memchr::memchr(b';', self.rest(self.at).as_bytes())
            .map_or(self.text.len(), |found| self.at + found);
        let text = self.text.get(self.at..end)?;
        self.head = Head::None;
        let first = text
            .split(|letter: char| !letter.is_alphanumeric())
            .next()?;
        if ["var", "variable"]
            .iter()
            .any(|word| first.eq_ignore_ascii_case(word))
        {
            return None;
        }
        let equals = text.find('=')?;
        if equals == 0 {
            return None;
        }
        self.head = Head::Setting;
        Some(self.trimmed(self.at + equals))
    }

    fn follow_word(&mut self, word: &str, opening: bool) {
        let is = |name: &str| word.eq_ignore_ascii_case(name);
        self.head = match self.head {
            _ if opening && is("copy") => Head::Copy,
            _ if opening && is("set") && self.syntax.hive() => Head::Setting,
            _ if opening && is("create") && self.syntax.dialect == DialectKind::Exasol => {
                Head::Create
            }
            _ if opening && is("insert") && self.syntax.clickhouse() => Head::Insert,
            Head::Insert if is("format") => Head::InsertFormat,
            Head::Insert if is("select") => Head::None,
            Head::InsertFormat if is("values") => Head::None,
            Head::InsertFormat => Head::InsertedRows,
            Head::Copy if is("from") => Head::CopyFrom,
            Head::CopyFrom if is("stdin") => Head::CopyInput,
            Head::CopyFrom if is("local") => Head::CopyFrom,
            Head::CopyFrom => Head::Copy,
            Head::Create if is("script") => Head::Script,
            Head::Script if is("as") => Head::ScriptBody,
            head => head,
        };
    }

    fn skip_space(&mut self) {
        let start = self.at;
        while let Some(letter) = self.rest(self.at).chars().next() {
            if !(letter.is_whitespace() || letter == '\u{feff}') {
                break;
            }
            if matches!(letter, '\n' | '\r') {
                self.place.line = true;
            }
            self.at += letter.len_utf8();
        }
        self.place.spaced = self.at > start;
    }

    fn script_body(&mut self) -> Token<'a> {
        self.head = Head::None;
        let mut line = self.line_end(self.at);
        while line < self.text.len() {
            let start = line + 1;
            line = self.line_end(start);
            if self.text.get(start..line).unwrap_or("").trim() == "/" {
                return self.trimmed(start);
            }
        }
        self.trimmed(line)
    }

    fn copied_rows(&mut self) -> Option<Token<'a>> {
        self.head = Head::None;
        if self.never_closed.contains(&END_OF_ROWS) {
            return None;
        }
        let start = self.line_end(self.at);
        let mut end = start;
        while end < self.text.len() {
            end += 1;
            let stop = memchr::memchr(b'\n', self.rest(end).as_bytes())
                .map_or(self.text.len(), |found| end + found);
            let line = self.text.get(end..stop).unwrap_or("");
            end = stop;
            if line.trim_end() == END_OF_ROWS {
                self.at = start;
                return Some(self.token(Kind::Raw, end));
            }
        }
        self.never_closed.push(END_OF_ROWS);
        None
    }

    fn is_placeholder(&self, at: usize) -> bool {
        let next = self.byte(at + 1);
        self.syntax.placeholders
            && match self.byte(at) {
                b'?' => !is_operator(next),
                b'%' => matches!(next, b's' | b'('),
                b'&' | b'@' => next.is_ascii_alphabetic(),
                _ => false,
            }
    }

    fn operator_end(&mut self) -> usize {
        let at = self.at;
        if self.syntax.postgres() && is_operator(self.byte(at)) {
            if at < self.plain_until {
                return at + 1;
            }
            let mut end = at;
            while is_operator(self.byte(end))
                && !(end > at
                    && (self.starts(end, "--")
                        || self.starts(end, "/*")
                        || self.is_placeholder(end)))
            {
                end += 1;
            }
            let text = self.text.as_bytes().get(at..end).unwrap_or_default();
            if !text.iter().any(|byte| b"~!@#%^&|?".contains(byte)) {
                let run = end;
                while end > at + 1 && matches!(self.byte(end - 1), b'+' | b'-') {
                    end -= 1;
                }
                self.plain_until = run;
            }
            return end;
        }
        SYMBOLS
            .iter()
            .find(|symbol| {
                self.starts(at, symbol)
                    && (self.syntax.dialect == DialectKind::Ansi
                        || !NEVER_BEFORE_A_VARIABLE.contains(symbol))
            })
            .map_or(at + 1, |symbol| at + symbol.len())
    }

    fn number_end(&self) -> usize {
        let mut at = self.at;
        while self.byte(at).is_ascii_digit() || self.byte(at) == b'_' {
            at += 1;
        }
        if self.byte(at) == b'.'
            && self.byte(at + 1) != b'.'
            && !self.byte(at + 1).is_ascii_alphabetic()
        {
            at += 1;
            while self.byte(at).is_ascii_digit() || self.byte(at) == b'_' {
                at += 1;
            }
        }
        if matches!(self.byte(at), b'e' | b'E')
            && matches!(self.byte(at + 1), b'+' | b'-')
            && self.byte(at + 2).is_ascii_digit()
        {
            at += 2;
        }
        self.word_end(at)
    }

    fn placeholder_end(&mut self) -> Option<usize> {
        let at = self.at;
        let next = self.byte(at + 1);
        let free = self.previous.is_free() || self.place.spaced;
        match self.byte(at) {
            b'{' if next == b'{' => self.closed_after(at, "}}"),
            b'{' if next == b'%' => self.closed_after(at, "%}"),
            b'{' if next == b'#' => self.closed_after(at, "#}"),
            b'$' if next == b'{' => self.closed_after(at, "}"),
            b'$' if next == b'(' => self.closed_after(at, ")"),
            b':' if matches!(next, b'\'' | b'"') && self.syntax.postgres() && free => {
                Some(self.quoted_end(at + 1, false)).filter(|end| *end != usize::MAX)
            }
            b':' if free
                && (is_word(next) || next == b'@')
                && self.syntax.dialect != DialectKind::Snowflake =>
            {
                Some(self.word_end(at + 1))
            }
            b'%' if free && next == b'(' => {
                let close = self.closed_after(at, ")")?;
                let has_name = self.word_end(at + 2) + 1 == close;
                let kind = b"sdifbt".contains(&self.byte(close));
                (has_name && kind && self.word_end(close) == close + 1).then_some(close + 1)
            }
            b'%' if free && matches!(next, b's' | b'd') && self.word_end(at + 1) == at + 2 => {
                Some(at + 2)
            }
            b'&' if free && next.is_ascii_alphabetic() && !self.syntax.postgres() => {
                Some(self.word_end(at + 1))
            }
            b'@' if self.syntax.dialect == DialectKind::Snowflake => {
                let rest = self.rest(at);
                let end = rest
                    .find(|letter: char| letter.is_whitespace() || "();,".contains(letter))
                    .unwrap_or(rest.len());
                Some(at + end)
            }
            b'@' if !self.syntax.postgres()
                && (is_word(next) || matches!(next, b'@' | b'`' | b'\'' | b'"')) =>
            {
                Some(match next {
                    b'@' => self.word_end(at + 2),
                    b'`' | b'\'' | b'"' => self.quoted_end(at + 1, false),
                    _ => self.word_end(at + 1),
                })
            }
            _ => None,
        }
    }

    fn word_token(&mut self) -> Token<'a> {
        let at = self.at;
        let mut end = if self.byte(at).is_ascii_digit() {
            self.number_end()
        } else {
            self.word_end(at)
        };
        if self.syntax.starts_account(self.byte(end)) && is_word(self.byte(end + 1)) {
            end = self.word_end(end + 1);
            return self.token(Kind::Quoted, end);
        }
        while self.previous == Previous::Table
            && self.byte(end) == b'-'
            && is_word(self.byte(end + 1))
        {
            end = self.word_end(end + 1);
        }
        let quote = self.byte(end);
        if matches!(quote, b'\'' | b'"')
            || (quote == b'&' && matches!(self.byte(end + 1), b'\'' | b'"'))
        {
            let end = end + usize::from(quote == b'&');
            let prefix = self.text.get(at..end).unwrap_or("").to_ascii_lowercase();
            if PREFIXES.contains(&prefix.as_str()) {
                let oracle = prefix.ends_with('q') && self.syntax.dialect == DialectKind::Oracle;
                if quote != b'"' || self.syntax.dialect == DialectKind::Bigquery {
                    let close = if oracle {
                        self.oracle_quote_end(end)
                    } else {
                        self.string_end(end, self.syntax.escapes_after(&prefix))
                    };
                    return self.token(Kind::Quoted, close);
                }
            }
        }
        if self.starts(at, "file://") {
            let rest = self.rest(at);
            end = at
                + rest
                    .find(|letter: char| letter.is_whitespace() || letter == ';')
                    .unwrap_or(rest.len());
        }
        self.token(Kind::Word, end)
    }

    fn quoted_token(&mut self) -> Token<'a> {
        let at = self.at;
        let quote = self.byte(at);
        let mut end = match quote {
            b'`' => self.quoted_end(at, self.syntax.dialect == DialectKind::Bigquery),
            b'"' if self.syntax.postgres() => self.quoted_end(at, false),
            _ => self.string_end(at, self.syntax.escapes),
        };
        if end != usize::MAX && self.syntax.starts_account(self.byte(end)) {
            end = match self.byte(end + 1) {
                b'`' | b'\'' | b'"' => self.quoted_end(end + 1, false),
                byte if is_word(byte) => self.word_end(end + 1),
                _ => end,
            };
        }
        self.token(Kind::Quoted, end)
    }

    fn bracketed_name(&mut self) -> Option<usize> {
        if self.byte(self.at) != b'['
            || !matches!(self.syntax.dialect, DialectKind::Tsql | DialectKind::Sqlite)
        {
            return None;
        }
        let mut at = self.at + 1;
        loop {
            let end = self.closed_after(at, "]")?;
            if self.byte(end) != b']' {
                return Some(end);
            }
            at = end + 1;
        }
    }

    fn comment(&mut self) -> Option<Token<'a>> {
        let at = self.at;
        if self.is_line_comment() {
            let end = self.line_end(at);
            let hint = self.syntax.dialect == DialectKind::Oracle && self.starts(at, "--+");
            return Some(if hint {
                self.trimmed(end)
            } else {
                self.token(Kind::Comment, end)
            });
        }
        if !self.starts(at, "/*") {
            return None;
        }
        let end = self.comment_end(at);
        let code = match self.byte(at + 2) {
            b'!' => self.syntax.mysql() || self.syntax.ansi(),
            b'M' => self.syntax.mysql() && self.byte(at + 3) == b'!',
            b'+' => true,
            _ => false,
        };
        Some(self.token(if code { Kind::Raw } else { Kind::Comment }, end))
    }
}

impl<'a> Iterator for Lexer<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        if self.head == Head::CopiedRows
            && let Some(rows) = self.copied_rows()
        {
            self.place.statement = true;
            self.previous = Previous::Start;
            return Some(rows);
        }
        self.skip_space();
        if self.at >= self.text.len() {
            return None;
        }
        if self.head == Head::InsertedRows && self.byte(self.at) != b';' {
            self.head = Head::None;
            let end = memchr::memmem::find(self.rest(self.at).as_bytes(), b"\n\n")
                .map_or(self.text.len(), |found| self.at + found);
            let token = self.trimmed(end);
            self.place.statement = true;
            self.previous = Previous::Start;
            return Some(token);
        }
        if self.head == Head::ScriptBody {
            let token = self.script_body();
            self.previous = Previous::Other;
            return Some(token);
        }
        if let Some(comment) = self.comment() {
            return Some(comment);
        }
        if let Some(end) = self.whole_line() {
            let token = self.trimmed(end);
            if copies_rows(token.text) || (self.head == Head::CopyInput && token.text == "\\g") {
                self.head = Head::CopiedRows;
            }
            self.place.statement = true;
            self.previous = Previous::Start;
            return Some(token);
        }
        if let Some(end) = self.resource_end() {
            let token = self.trimmed(end);
            self.previous = Previous::Operand;
            return Some(token);
        }
        if self.head == Head::Setting
            && let Some(token) = self.part_of_setting()
        {
            return Some(token);
        }
        Some(self.code())
    }
}

impl<'a> Lexer<'a> {
    fn part_of_setting(&mut self) -> Option<Token<'a>> {
        let value = self.previous == Previous::Other;
        if value {
            self.head = Head::None;
            let end = memchr::memchr(b';', self.rest(self.at).as_bytes())
                .map_or(self.text.len(), |found| self.at + found);
            if end > self.at {
                let token = self.trimmed(end);
                self.previous = Previous::Operand;
                return Some(token);
            }
        } else if self.byte(self.at) == b'=' {
            self.previous = Previous::Other;
            let end = self.at + 1;
            return Some(self.token(Kind::Symbol, end));
        } else if let Some(token) = self.setting() {
            self.previous = Previous::Operand;
            return Some(token);
        }
        None
    }

    fn code(&mut self) -> Token<'a> {
        let at = self.at;
        let byte = self.byte(at);
        let opening = self.place.statement;
        if byte == b'$'
            && let Some(end) = self.dollar_end(at)
        {
            let token = self.token(Kind::Quoted, end);
            self.previous = Previous::Operand;
            return token;
        }
        if let Some(end) = self.placeholder_end() {
            let token = self.token(Kind::Quoted, end);
            self.previous = Previous::Operand;
            return token;
        }
        if let Some(end) = self.bracketed_name() {
            let token = self.token(Kind::Quoted, end);
            self.previous = Previous::Operand;
            return token;
        }
        let decimal = byte == b'.'
            && self.byte(at + 1).is_ascii_digit()
            && (self.previous.is_free() || self.place.spaced);
        let token = match byte {
            b'\'' | b'"' | b'`' => self.quoted_token(),
            _ if decimal => {
                let end = self.number_end();
                self.token(Kind::Word, end)
            }
            _ if is_word(byte) || self.syntax.word_sign(byte) => self.word_token(),
            b'#' if self.syntax.ansi()
                && (is_word(self.byte(at + 1)) || self.byte(at + 1) == b'#') =>
            {
                let mut end = at;
                while self.byte(end) == b'#' {
                    end += 1;
                }
                let end = self.word_end(end);
                self.token(Kind::Word, end)
            }
            b'<' if self.previous == Previous::Type && !self.syntax.postgres() => {
                self.angles += 1;
                self.token(Kind::Symbol, at + 1)
            }
            b'>' if self.angles > 0 => {
                self.angles -= 1;
                self.token(Kind::Symbol, at + 1)
            }
            _ => {
                let end = self.operator_end();
                self.token(Kind::Symbol, end)
            }
        };
        self.previous = match (token.kind, token.text) {
            (Kind::Symbol, ")" | "]" | "}") => {
                self.depth = self.depth.saturating_sub(1);
                Previous::Operand
            }
            (Kind::Symbol, "(" | "[" | "{") => {
                self.depth += 1;
                Previous::Other
            }
            (Kind::Symbol, ".") if !self.previous.is_free() => Previous::Dot,
            (Kind::Symbol, ";") => {
                self.place.statement = true;
                self.depth = 0;
                self.angles = 0;
                Previous::Start
            }
            (Kind::Symbol, _) => Previous::Other,
            (Kind::Word, text)
                if NESTED_TYPES
                    .iter()
                    .any(|name| text.eq_ignore_ascii_case(name)) =>
            {
                Previous::Type
            }
            (Kind::Word, text)
                if self.syntax.dialect == DialectKind::Bigquery
                    && BEFORE_A_TABLE
                        .iter()
                        .any(|name| text.eq_ignore_ascii_case(name)) =>
            {
                Previous::Table
            }
            _ => Previous::Operand,
        };
        if token.kind == Kind::Word && !token.member {
            self.follow_word(token.text, opening);
            if self.head == Head::Setting {
                self.previous = Previous::Start;
            }
        }
        if token.kind == Kind::Symbol && token.text == ";" {
            self.head = if self.head == Head::CopyInput {
                Head::CopiedRows
            } else {
                Head::None
            };
        }
        token
    }
}
