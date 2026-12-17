use serde::{Deserialize, Serialize};
use std::fmt;

/// Structured diagnostic warning emitted without aborting rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub code: String,
    pub message: String,
}

impl Diagnostic {
    pub fn warning(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            line: None,
            column: None,
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn at_line(mut self, line: usize) -> Self {
        self.line = Some(line);
        self
    }
}

/// Errors produced while parsing, laying out, or rendering a Mermaid diagram.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MermaidError {
    EmptyInput,
    UnsupportedDiagram {
        header: String,
    },
    Parse {
        line: usize,
        column: Option<usize>,
        message: String,
        snippet: Option<String>,
    },
    Layout {
        message: String,
    },
    Render {
        message: String,
    },
}

impl MermaidError {
    pub fn parse(line: usize, message: impl Into<String>) -> Self {
        Self::Parse {
            line,
            column: None,
            message: message.into(),
            snippet: None,
        }
    }

    pub fn parse_with_snippet(
        line: usize,
        message: impl Into<String>,
        snippet: impl Into<String>,
    ) -> Self {
        Self::Parse {
            line,
            column: None,
            message: message.into(),
            snippet: Some(snippet.into()),
        }
    }
}

impl fmt::Display for MermaidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "Mermaid diagram input is empty"),
            Self::UnsupportedDiagram { header } => {
                write!(
                    f,
                    "Unsupported or unrecognized Mermaid diagram header: '{header}'"
                )
            }
            Self::Parse {
                line,
                column,
                message,
                snippet,
            } => {
                if let Some(col) = column {
                    write!(f, "Parse error at line {line}, column {col}: {message}")?;
                } else {
                    write!(f, "Parse error at line {line}: {message}")?;
                }
                if let Some(s) = snippet {
                    write!(f, " (near `{s}`)")?;
                }
                Ok(())
            }
            Self::Layout { message } => write!(f, "Layout error: {message}"),
            Self::Render { message } => write!(f, "Render error: {message}"),
        }
    }
}

impl std::error::Error for MermaidError {}

pub type Result<T> = std::result::Result<T, MermaidError>;
