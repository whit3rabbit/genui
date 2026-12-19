package genui

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"reflect"
	"runtime"
	"slices"
	"strings"
	"sync"
	"testing"
)

// go test runs in the package directory, so the fixtures are two levels up.
var fixtures = filepath.Join("..", "..", "crates", "genui-lang", "tests", "fixtures")

func text(t *testing.T, path string) string {
	t.Helper()
	b, err := os.ReadFile(filepath.Join(fixtures, path))
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

func library(t *testing.T) *Library {
	t.Helper()
	lib, err := NewLibrary(text(t, "1.0/library.json"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(lib.Close)
	return lib
}

// must panics on err, which fails the running test with a stack. Go cannot pass a
// multi-value call alongside t, hence no *testing.T here.
func must[T any](v T, err error) T {
	if err != nil {
		panic(err)
	}
	return v
}

func code(err error) Code {
	var e *GenuiError
	if errors.As(err, &e) {
		return e.Code
	}
	return 0
}

// at follows object keys and array indexes through decoded JSON.
func at(v any, path ...any) any {
	for _, p := range path {
		switch k := p.(type) {
		case string:
			m, _ := v.(map[string]any)
			v = m[k]
		case int:
			a, _ := v.([]any)
			if k >= len(a) {
				return nil
			}
			v = a[k]
		}
	}
	return v
}

func TestABIVersion(t *testing.T) {
	if ABIVersion() != ExpectedABIVersion {
		t.Fatalf("linked ABI %d, header %d", ABIVersion(), ExpectedABIVersion)
	}
}

// Level 1 program cases (input.oui + expected.json), as the Swift and TypeScript suites run
// them. Streaming, editing and validation cases are covered by the Rust suite.
func TestConformanceProgramCases(t *testing.T) {
	lib := library(t)
	base := filepath.Join(fixtures, "1.0")
	areas := must(os.ReadDir(base))
	ran := 0
	for _, area := range areas {
		if !area.IsDir() {
			continue
		}
		cases := must(os.ReadDir(filepath.Join(base, area.Name())))
		for _, c := range cases {
			dir := filepath.Join(base, area.Name(), c.Name())
			exists := func(f string) bool { _, err := os.Stat(filepath.Join(dir, f)); return err == nil }
			if !exists("input.oui") || exists("patch.oui") || exists("validation.json") {
				continue
			}
			src := string(must(os.ReadFile(filepath.Join(dir, "input.oui"))))
			var want struct {
				Root       any                     `json:"root"`
				Errors     []struct{ Code string } `json:"errors"`
				Unresolved []string                `json:"unresolved"`
				Orphans    []string                `json:"orphans"`
				Incomplete bool                    `json:"incomplete"`
				State      map[string]any          `json:"state"`
			}
			if err := json.Unmarshal(must(os.ReadFile(filepath.Join(dir, "expected.json"))), &want); err != nil {
				t.Fatal(err)
			}
			got := must(lib.Render(src, true))
			name := area.Name() + "/" + c.Name()
			if !reflect.DeepEqual(got.Root, want.Root) {
				t.Errorf("%s: root\n got %v\nwant %v", name, got.Root, want.Root)
			}
			if got.Incomplete != want.Incomplete {
				t.Errorf("%s: incomplete %v", name, got.Incomplete)
			}
			sorted := func(s []string) []string { s = slices.Clone(s); slices.Sort(s); return s }
			if !slices.Equal(sorted(got.Unresolved), sorted(want.Unresolved)) {
				t.Errorf("%s: unresolved %v, want %v", name, got.Unresolved, want.Unresolved)
			}
			if !slices.Equal(sorted(got.Orphans), sorted(want.Orphans)) {
				t.Errorf("%s: orphans %v, want %v", name, got.Orphans, want.Orphans)
			}
			var gc, wc []string
			for _, e := range got.Errors {
				gc = append(gc, e.Code)
			}
			for _, e := range want.Errors {
				wc = append(wc, e.Code)
			}
			if !slices.Equal(sorted(gc), sorted(wc)) {
				t.Errorf("%s: error codes %v, want %v", name, gc, wc)
			}
			if want.State != nil && !reflect.DeepEqual(got.State, want.State) {
				t.Errorf("%s: state %v, want %v", name, got.State, want.State)
			}
			ran++
		}
	}
	t.Logf("%d cases ran", ran)
	if ran < 30 {
		t.Fatalf("only %d cases ran", ran)
	}
}

func TestStreamSplitInsideACharacterEqualsBatch(t *testing.T) {
	lib := library(t)
	src := "root = Stack([t])\nt = Text(\"café ☕\")\n"
	b := []byte(src)
	s := must(lib.NewStream())
	defer s.Close()
	for i := 0; i < len(b); i += 3 {
		if err := s.PushBytes(b[i:min(i+3, len(b))]); err != nil {
			t.Fatal(err)
		}
		must(s.Render())
	}
	streamed := must(s.FinishJSON())
	batch := must(lib.RenderJSON(src, true))
	if streamed != batch {
		t.Fatalf("stream %s\nbatch %s", streamed, batch)
	}
	if r := must(lib.Render(src, true)); len(r.Errors) != 0 {
		t.Fatalf("errors: %v", r.Errors)
	}
}

func TestUserStateSurvivesAndActionsAreData(t *testing.T) {
	s := must(library(t).NewStream())
	defer s.Close()
	if err := s.Push("$n = 1\nroot = Stack([b])\nb = Button(\"Go\", Action([@ToAssistant(\"hi\")]))\n"); err != nil {
		t.Fatal(err)
	}
	if err := s.SetState("$n", "42"); err != nil {
		t.Fatal(err)
	}
	r := must(s.Finish())
	if r.State["$n"] != 42.0 {
		t.Fatalf("state %v", r.State)
	}
	if at(r.Root, "type") != "Stack" {
		t.Fatalf("root %v", r.Root)
	}
	step := at(r.Root, "props", "children", 0, "props", "action", "actions", 0)
	want := map[string]any{"action": "ToAssistant", "args": []any{"hi"}}
	if !reflect.DeepEqual(step, want) {
		t.Fatalf("step %v", step)
	}
	if err := s.SetState("n", "1"); code(err) != CodeInvalidArgument {
		t.Fatalf("bad name: %v", err)
	}
}

func TestPromptIsByteIdenticalToLangCore(t *testing.T) {
	// The Rust test passes {tools: spec.tools}; options merge over the spec, which already
	// holds tools, so no options is the same input.
	lib := must(NewLibrary(text(t, "prompt/expected-spec.json")))
	defer lib.Close()
	if got, want := must(lib.Prompt("")), text(t, "prompt/expected-prompt.txt"); got != want {
		t.Fatalf("prompt differs (got %d bytes, want %d)", len(got), len(want))
	}
}

func TestDiagnosticsAndRepair(t *testing.T) {
	lib := must(NewLibrary(`{"root": "T", "schema": {"$defs": {"T": {"properties": {"v": {}}}}}}`))
	defer lib.Close()
	bad := "root = T(r)\nr = (1 + 2)^3"
	d := must(lib.Render(bad, true)).Diagnostics
	if len(d) != 1 || d[0].Code != "trailing-tokens" || d[0].Severity != "error" || d[0].StatementID != "r" || d[0].Text != "^3" {
		t.Fatalf("diagnostics %+v", d)
	}
	if p := must(lib.RepairPrompt(bad)); !strings.Contains(p, "`r`") {
		t.Fatalf("repair prompt %q", p)
	}
	if p := must(lib.RepairPrompt("root = T(1)")); p != "" {
		t.Fatalf("nothing to repair, got %q", p)
	}
}

func TestEnvGivesAClockAndAZone(t *testing.T) {
	lib := must(NewLibrary(`{"root": "T", "schema": {"$defs": {"T": {"properties": {"v": {}}}}, "functions": {"Today": {"params": {"properties": {}}, "returns": {"type": "string"}}}}}`))
	defer lib.Close()
	s := must(lib.NewStream())
	defer s.Close()
	if err := s.Push("root = T(@Today())"); err != nil {
		t.Fatal(err)
	}
	if e := must(s.Finish()).Errors; len(e) != 1 || e[0].Code != "runtime-error" {
		t.Fatalf("errors %+v", e)
	}
	// 21:30 UTC is already the next day at +05:30.
	if err := s.SetEnv(`{"nowMs": 1791581400000, "offsets": [[0, 330]]}`); err != nil {
		t.Fatal(err)
	}
	if got := must(s.FinishJSON()); !strings.Contains(got, `"v":"2026-10-10"`) {
		t.Fatalf("got %s", got)
	}
	if err := s.SetEnv("[]"); code(err) != CodeInvalidArgument {
		t.Fatalf("got %v", err)
	}
}

func TestMergeAndValidate(t *testing.T) {
	merged := must(Merge("root = Stack([a])\na = Text(\"x\")", "a = Text(\"y\")"))
	if merged != "root = Stack([a])\na = Text(\"y\")" {
		t.Fatalf("merge %q", merged)
	}
	cases := []struct {
		value, rules string
		want         ValidationResult
	}{
		{`""`, `{"required": true}`, ValidationResult{Invalid, "required"}},
		{`"ab"`, `{"pattern": "^[a-z]+$"}`, ValidationResult{Valid, ""}},
		{`"ab"`, `{"pattern": "(?=a)"}`, ValidationResult{Unchecked, "pattern"}},
	}
	for _, c := range cases {
		got := must(Validate(c.value, c.rules))
		if got != c.want {
			t.Errorf("validate(%s, %s) = %v, want %v", c.value, c.rules, got, c.want)
		}
	}
	if (ValidationResult{Kind: Unchecked}).IsValid() || (ValidationResult{}).IsValid() {
		t.Fatal("unchecked must never be valid")
	}
}

func TestErrorsCarryCodeAndMessage(t *testing.T) {
	if _, err := NewLibrary("{"); code(err) != CodeJSON {
		t.Fatalf("bad JSON: %v", err)
	}
	_, err := NewLibrary(`{"root": "Nope", "components": {}}`)
	var ge *GenuiError
	if !errors.As(err, &ge) || ge.Code != CodeLibrary || ge.Message == "" {
		t.Fatalf("bad spec: %v", err)
	}
	if _, err := NewLibrary("{\x00}"); code(err) != CodeInvalidArgument {
		t.Fatalf("NUL spec: %v", err)
	}
	lib := library(t)
	if _, err := lib.Render("root = Stack([])\x00", true); code(err) != CodeInvalidArgument {
		t.Fatalf("NUL text: %v", err)
	}
	if _, err := Merge("a", "b\x00"); code(err) != CodeInvalidArgument {
		t.Fatalf("NUL patch: %v", err)
	}
	if _, err := lib.Prompt("{"); code(err) != CodeJSON {
		t.Fatalf("bad options: %v", err)
	}
	s := must(lib.NewStream())
	if err := s.Push(strings.Repeat("x", 600*1024)); code(err) != CodeLimit {
		t.Fatalf("oversized push: %v", err)
	}
	if err := s.PushBytes([]byte{0xC3}); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Finish(); code(err) != CodeInvalidArgument {
		t.Fatalf("split UTF-8 at end: %v", err)
	}
	if err := s.SetField("f\x00", "n", "1", ""); code(err) != CodeInvalidArgument {
		t.Fatalf("NUL form: %v", err)
	}
	s.Close()
	s.Close()
	if err := s.Push("x"); code(err) != CodeInvalidArgument {
		t.Fatalf("closed stream: %v", err)
	}
	lib.Close()
	if _, err := lib.Render("", true); code(err) != CodeInvalidArgument {
		t.Fatalf("closed library: %v", err)
	}
	if _, err := lib.NewStream(); code(err) != CodeInvalidArgument {
		t.Fatalf("closed library: %v", err)
	}
}

func TestStreamOutlivesItsLibrary(t *testing.T) {
	lib := must(NewLibrary(text(t, "1.0/library.json")))
	s := must(lib.NewStream())
	defer s.Close()
	lib.Close()
	if err := s.Push("root = Stack([])"); err != nil {
		t.Fatal(err)
	}
	if r := must(s.Finish()); len(r.Errors) != 0 {
		t.Fatalf("errors: %v", r.Errors)
	}
}

// One Library shared by many goroutines, each with its own stream; run with -race. Errors
// are provoked on every goroutine so a last error read on the wrong thread would show up as
// a wrong message.
func TestLibrarySharedAcrossGoroutines(t *testing.T) {
	lib := library(t)
	src := "root = Stack([t])\nt = Text(\"hello\")\n"
	want := must(lib.RenderJSON(src, true))
	var wg sync.WaitGroup
	errs := make(chan error, 64)
	for g := 0; g < 16; g++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for i := 0; i < 50; i++ {
				got, err := lib.RenderJSON(src, true)
				if err != nil || got != want {
					errs <- errors.New("render differs")
					return
				}
				s, err := lib.NewStream()
				if err != nil {
					errs <- err
					return
				}
				_ = s.Push(src)
				_, err = s.Finish()
				if err == nil {
					err = s.SetState("bad", "1")
				}
				s.Close()
				var ge *GenuiError
				if !errors.As(err, &ge) || ge.Code != CodeInvalidArgument || !strings.Contains(ge.Message, "state name") {
					errs <- errors.New("set_state error: " + err.Error())
					return
				}
				if _, err := Validate("{", "{}"); code(err) != CodeJSON {
					errs <- errors.New("validate error lost")
					return
				}
			}
		}()
	}
	wg.Wait()
	close(errs)
	for err := range errs {
		t.Error(err)
	}
}

func TestRuntimeQueriesMutationsAndForms(t *testing.T) {
	s := must(library(t).NewStream())
	defer s.Close()
	err := s.Push(`$title = "Bug"
t = Query("list", {}, {n: 0})
m = Mutation("create", {title: $title})
root = Stack([Metric("N", t.n), Form("f", [Input("note", "Note")]), Button("Go", Action([@Run(m), @Set($title, m.data.title), @ToAssistant("Done")]))])
`)
	if err != nil {
		t.Fatal(err)
	}
	if c := must(s.ToolCalls()); len(c.Calls) != 0 {
		t.Fatalf("calls before finish: %v", c.Calls)
	}
	must(s.Finish())
	due := must(s.ToolCalls())
	if len(due.Calls) != 1 || !due.Queries["t"].Loading {
		t.Fatalf("due %+v", due)
	}
	must(s.ToolResult(due.Calls[0].ID, `{"n": 4}`))
	root := must(s.Finish()).Root
	if v := at(root, "props", "children", 0, "props", "value"); v != 4.0 {
		t.Fatalf("metric %v", v)
	}

	if err := s.SetField("f", "note", `"hi"`, "input"); err != nil {
		t.Fatal(err)
	}
	const pointer = "/props/children/2/props/action"
	started := must(s.Dispatch(pointer, "f"))
	if len(started.Events) != 0 || len(started.Calls) != 1 || started.Calls[0].Kind != "mutation" ||
		started.Calls[0].Args["title"] != "Bug" {
		t.Fatalf("started %+v", started)
	}
	done := must(s.ToolResult(started.Calls[0].ID, `{"title": "Fixed"}`))
	if len(done.Events) != 1 {
		t.Fatalf("done %+v", done)
	}
	ev := done.Events[0]
	if ev.HumanFriendlyMessage != "Done" || ev.FormName != "f" || at(ev.FormState, "f", "note", "value") != "hi" {
		t.Fatalf("event %+v", ev)
	}
	if r := must(s.Finish()); r.State["$title"] != "Fixed" {
		t.Fatalf("state %v", r.State)
	}

	label := must(s.DispatchLabel("Hello", ""))
	if len(label.Events) != 1 || label.Events[0].HumanFriendlyMessage != "Hello" {
		t.Fatalf("label %+v", label)
	}

	failed := must(s.Dispatch(pointer, ""))
	stopped := must(s.ToolError(failed.Calls[0].ID, "tool-not-found: no tool"))
	if len(stopped.Events) != 0 || len(stopped.Errors) == 0 || stopped.Errors[0].Code != "tool-not-found" {
		t.Fatalf("stopped %+v", stopped)
	}

	if err := s.Invalidate("t"); err != nil {
		t.Fatal(err)
	}
	if q := must(s.ToolCalls()).Queries["t"]; !q.Refetching {
		t.Fatalf("query %+v", q)
	}
	if _, err := s.Dispatch("/props/children/0", ""); code(err) != CodeInvalidArgument {
		t.Fatalf("pointer to no action: %v", err)
	}
}

// Handles never closed are freed by their finalizers without crashing.
func TestFinalizersFreeUnclosedHandles(t *testing.T) {
	spec := text(t, "1.0/library.json")
	for i := 0; i < 100; i++ {
		lib := must(NewLibrary(spec))
		s := must(lib.NewStream())
		_ = s.Push("root = Stack([])")
	}
	runtime.GC()
	runtime.GC()
}
