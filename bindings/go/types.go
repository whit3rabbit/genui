package genui

// The JSON shapes genui returns (same as bindings/typescript/src/types.ts and docs/schema/).
// JSON values decode as encoding/json does: objects are map[string]any (key order lost),
// numbers float64 (integers past 2^53 lose precision). Use the *JSON methods when order or
// precision matters.

// LangError is an entry of errors (OpenUI Lang 1.1, section 8.3). Match on Code; Message and
// Hint are text for the model. Optional fields are "" when absent.
type LangError struct {
	Source      string `json:"source"`
	Code        string `json:"code"`
	StatementID string `json:"statementId,omitempty"`
	Component   string `json:"component,omitempty"`
	Path        string `json:"path,omitempty"`
	Message     string `json:"message"`
	Hint        string `json:"hint,omitempty"`
	// Severity is "warning" for an error the page still renders through.
	Severity string `json:"severity,omitempty"`
}

// Diagnostic is an entry of diagnostics: source text the parser dropped or cut without an
// error. Optional fields are "" when absent.
type Diagnostic struct {
	// Code is "statement-dropped", "trailing-tokens", "skipped-character",
	// "lost-arguments", "unsupported-syntax", "unknown-prop" or "limit-exceeded".
	Code string `json:"code"`
	// Severity is "error" when the page may show a wrong value, "warning" when it is as
	// written.
	Severity    string `json:"severity"`
	StatementID string `json:"statementId,omitempty"`
	// Text is the source text concerned, at most 120 characters.
	Text    string `json:"text"`
	Message string `json:"message"`
	Hint    string `json:"hint,omitempty"`
}

// RenderResult is one render of a reply.
type RenderResult struct {
	// Root is the summary tree to draw, nil when nothing renders yet. A component is
	// {"type", "props"}, an action prop {"actions": [{"action", "args"}]}, a bound prop
	// {"$binding": "$name"}.
	Root   any         `json:"root"`
	Errors []LangError `json:"errors"`
	// Unresolved names are referenced but never defined.
	Unresolved []string `json:"unresolved"`
	// Orphans are statements the entry never reaches.
	Orphans []string `json:"orphans"`
	// Incomplete: the text ended inside an unclosed string or bracket.
	Incomplete bool `json:"incomplete"`
	// State holds the values after this render, keyed "$name".
	State map[string]any `json:"state"`
	// Diagnostics list text the parser dropped or cut: (1 + 2)^3 renders 3. Check for
	// severity "error" before trusting the page, or ask for a repair (Library.RepairPrompt).
	Diagnostics []Diagnostic `json:"diagnostics"`
}

// ValidationKind is the outcome of Validate.
type ValidationKind int

const (
	// Unchecked is the zero value on purpose: a pattern whose meaning could differ from
	// JavaScript's. Never treat it as valid.
	Unchecked ValidationKind = iota
	Valid
	Invalid
)

func (k ValidationKind) String() string {
	switch k {
	case Valid:
		return "valid"
	case Invalid:
		return "invalid"
	}
	return "unchecked"
}

// ValidationResult is the result of Validate. Rule names the failing or unchecked rule.
type ValidationResult struct {
	Kind ValidationKind
	Rule string
}

// IsValid is true only for Valid, never for Unchecked.
func (r ValidationResult) IsValid() bool { return r.Kind == Valid }

// ToolCall is a call the host makes, then answers with Stream.ToolResult or ToolError.
type ToolCall struct {
	ID uint64 `json:"id"`
	// Kind is "query" or "mutation".
	Kind string `json:"kind"`
	// Statement is the Query or Mutation statement.
	Statement string         `json:"statement"`
	Tool      string         `json:"tool"`
	Args      map[string]any `json:"args"`
	// Refresh is a query's interval in seconds: call Stream.Invalidate on that timer.
	Refresh *float64 `json:"refresh,omitempty"`
}

// HostEvent is an event for the host (spec section 6.3).
type HostEvent struct {
	// Type is continue_conversation, open_url, or a custom action's name.
	Type                 string         `json:"type"`
	HumanFriendlyMessage string         `json:"humanFriendlyMessage"`
	Params               map[string]any `json:"params"`
	// FormName is the nearest form around the component, "" when there is none.
	FormName  string         `json:"formName,omitempty"`
	FormState map[string]any `json:"formState"`
}

// Dispatch is what a click or a tool answer produced.
type Dispatch struct {
	Events []HostEvent `json:"events"`
	// Calls now due: a mutation the action waits on, queries whose arguments changed.
	Calls  []ToolCall  `json:"calls"`
	Errors []LangError `json:"errors"`
}

// QueryStatus is a query's fetch state.
type QueryStatus struct {
	Loading    bool    `json:"loading"`
	Refetching bool    `json:"refetching"`
	Error      *string `json:"error"`
}

// ToolCalls is the result of Stream.ToolCalls.
type ToolCalls struct {
	Calls   []ToolCall             `json:"calls"`
	Queries map[string]QueryStatus `json:"queries"`
}
