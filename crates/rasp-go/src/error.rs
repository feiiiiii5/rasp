use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for SyntaxError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    Syntax(SyntaxError),
    TooDeep,
    Unsafe,
    Unstable,
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(error) => error.fmt(f),
            Self::TooDeep => f.write_str("the code is nested too deep to format"),
            Self::Unsafe => f.write_str("formatting would change the meaning of the code"),
            Self::Unstable => f.write_str("formatting does not settle on one output"),
        }
    }
}

impl std::error::Error for FormatError {}
