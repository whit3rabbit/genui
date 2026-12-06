//! The error object of spec section 8.3.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenUIError {
    pub source: &'static str,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// `warning` for an error the page renders through (the `no-root` fallback).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<&'static str>,
}

impl OpenUIError {
    pub fn parser(code: &str, statement_id: Option<String>, message: impl Into<String>) -> Self {
        OpenUIError {
            source: "parser",
            code: code.to_string(),
            statement_id,
            component: None,
            path: None,
            message: message.into(),
            hint: None,
            severity: None,
        }
    }

    pub fn runtime(code: &str, statement_id: Option<String>, message: impl Into<String>) -> Self {
        OpenUIError {
            source: "runtime",
            ..Self::parser(code, statement_id, message)
        }
    }

    pub fn with_component(mut self, c: &str) -> Self {
        self.component = Some(c.to_string());
        self
    }

    pub fn with_path(mut self, p: impl Into<String>) -> Self {
        self.path = Some(p.into());
        self
    }

    pub fn with_hint(mut self, h: impl Into<String>) -> Self {
        self.hint = Some(h.into());
        self
    }

    pub fn warning(mut self) -> Self {
        self.severity = Some("warning");
        self
    }

    /// Same error for de-duplication: everything but the message text.
    pub fn same(&self, o: &OpenUIError) -> bool {
        self.code == o.code
            && self.statement_id == o.statement_id
            && self.component == o.component
            && self.path == o.path
    }
}
