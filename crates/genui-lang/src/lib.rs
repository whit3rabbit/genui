//! OpenUI Lang 1.1 for Rust: parse a model's reply, check it against a component library,
//! evaluate it, and hand the host a summary tree to draw.
//!
//! The crate does no I/O, starts no threads, and never makes a tool call: actions come back
//! as steps in the render, and `Stream::dispatch` runs a click's steps against the stream's
//! own state, returning host effects as events (`runtime.rs`). Every input is bounded (`MAX_SOURCE_BYTES`,
//! `MAX_STATEMENTS`, `parser::MAX_DEPTH`, `eval::MAX_STEPS`, `eval::MAX_ARRAY`).
//!
//! ```
//! use genui_lang::{Library, Stream, NoHost};
//! let lib = Library::from_json(r#"{"root":"Card","schema":{"$defs":{"Card":{"properties":{"title":{"type":"string"}},"required":["title"]}}}}"#).unwrap();
//! let mut s = Stream::new();
//! s.push("root = Card(\"Hel");
//! let partial = s.render(&lib, &NoHost);
//! assert_eq!(partial.root["props"]["title"], "Hel");
//! let done = s.finish(&lib, &NoHost);
//! assert!(done.errors.is_empty());
//! ```

// Model output is untrusted; the C boundary lives in genui-ffi.
#![forbid(unsafe_code)]

mod analyze;
mod collate;
pub mod diagnostics;
pub mod document;
pub mod error;
pub mod eval;
pub mod jsx;
pub mod lexer;
pub mod library;
mod merge;
pub mod number;
pub mod parser;
mod prepare;
pub mod prompt;
mod repair;
pub mod rules;
mod runtime;
mod serialize;
pub mod stdfn;
pub mod value;

pub use diagnostics::Diagnostic;
pub use document::{Document, Kind, Rendered, Statement, MAX_SOURCE_BYTES, MAX_STATEMENTS};
pub use error::OpenUIError;
pub use eval::{Host, NoHost, ToolResults};
pub use jsx::Format;
pub use library::{Library, LibraryError};
pub use merge::merge;
pub use prepare::prepare;
pub use prompt::{system_prompt, PromptSpec};
pub use repair::repair_prompt;
pub use rules::{validate, Validation};
pub use runtime::{Dispatch, ToolCall};
pub use serialize::serialize;
pub use stdfn::{Env, StdHost};
pub use value::{Element, Step, Value};

/// The state store: `$name` to value, scoped to one rendered program (section 5.1).
pub type StateStore = indexmap::IndexMap<String, Value>;

/// Parse and render in one call, with state defaults.
pub fn render(text: &str, lib: &Library, final_: bool, host: &dyn Host) -> (Rendered, StateStore) {
    let doc = Document::parse(text, lib, final_);
    let (state, default_errors) = doc.initial_state_report(lib, host);
    let mut r = doc.render(lib, &state, host);
    r.errors.extend(default_errors);
    (r, state)
}

/// A streamed reply (section 4). Each render re-parses the whole buffer, so the result at the
/// end equals a batch parse by construction. State the user produced survives re-parses.
#[derive(Debug, Default)]
pub struct Stream {
    buf: String,
    state: StateStore,
    /// Names the host wrote through `set_state`: user input that defaults never overwrite.
    user: std::collections::BTreeSet<String>,
    ended: bool,
    /// Tool results, mutation status, suspended plans and form fields (`runtime.rs`).
    rt: runtime::Runtime,
}

impl Stream {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append a chunk. Chunks after `finish` start a new stream (section 4, rule 7), clearing
    /// state, tool results, suspended actions and form fields.
    pub fn push(&mut self, chunk: &str) {
        if self.ended {
            self.buf.clear();
            self.state.clear();
            self.user.clear();
            self.rt = runtime::Runtime::default();
            self.ended = false;
        }
        self.buf.push_str(chunk);
    }

    pub fn text(&self) -> &str {
        &self.buf
    }

    /// `finish` was called and no chunk has arrived since: the next `push` starts a new
    /// reply, clearing the text and all state, user input included.
    pub fn is_finished(&self) -> bool {
        self.ended
    }

    /// Render the text so far.
    pub fn render(&mut self, lib: &Library, host: &dyn Host) -> Rendered {
        self.render_with(lib, host, false)
    }

    /// The host ended the stream: finalize the pending tail and render.
    pub fn finish(&mut self, lib: &Library, host: &dyn Host) -> Rendered {
        let r = self.render_with(lib, host, true);
        self.ended = true;
        r
    }

    /// The current state store. Hosts write user input here (`set_state`).
    pub fn state(&self) -> &StateStore {
        &self.state
    }

    pub fn set_state(&mut self, name: &str, v: Value) {
        self.user.insert(name.to_string());
        self.state.insert(name.to_string(), v);
    }

    fn render_with(&mut self, lib: &Library, host: &dyn Host, final_: bool) -> Rendered {
        let doc = Document::parse(&self.buf, lib, final_);
        // Defaults from a truncated statement are replaced when the full one arrives, so
        // only values the user set are carried over. Until then they all come from defaults.
        let (mut state, default_errors) = doc.initial_state_report(lib, host);
        for k in &self.user {
            if let Some(v) = self.state.get(k) {
                state.insert(k.clone(), v.clone());
            }
        }
        let mut r = doc.render_live(lib, &state, &self.rt.results, host);
        r.errors.extend(default_errors);
        self.state = state;
        r
    }
}
