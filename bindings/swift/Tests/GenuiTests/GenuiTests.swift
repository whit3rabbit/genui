import Foundation
import Testing

@testable import Genui

/// crates/genui-lang/tests/fixtures, found from this file's path in the checkout.
private let fixtures = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .appendingPathComponent("../../../../crates/genui-lang/tests/fixtures")
    .standardizedFileURL

private func text(_ path: String) throws -> String {
    try String(contentsOf: fixtures.appendingPathComponent(path), encoding: .utf8)
}

private func library() throws -> GenuiLibrary {
    try GenuiLibrary(specJSON: text("1.0/library.json"))
}

@Test func abiVersionMatches() {
    #expect(Genui.abiVersion == Genui.expectedABIVersion)
}

/// Level 1 program cases (input.oui + expected.json). Streaming, editing and validation
/// cases are covered by the Rust suite.
@Test func conformanceProgramCases() throws {
    struct Expected: Decodable {
        let root: JSONValue
        let errors: [Code]
        let unresolved: [String]
        let orphans: [String]
        let incomplete: Bool
        let state: [String: JSONValue]?
        struct Code: Decodable { let code: String }
    }
    let lib = try library()
    let fm = FileManager.default
    var ran = 0
    let base = fixtures.appendingPathComponent("1.0")
    for area in try fm.contentsOfDirectory(atPath: base.path).sorted() {
        let areaURL = base.appendingPathComponent(area)
        var isDir: ObjCBool = false
        guard fm.fileExists(atPath: areaURL.path, isDirectory: &isDir), isDir.boolValue else { continue }
        for name in try fm.contentsOfDirectory(atPath: areaURL.path).sorted() {
            let dir = areaURL.appendingPathComponent(name)
            let input = dir.appendingPathComponent("input.oui")
            guard fm.fileExists(atPath: input.path),
                  !fm.fileExists(atPath: dir.appendingPathComponent("patch.oui").path),
                  !fm.fileExists(atPath: dir.appendingPathComponent("validation.json").path)
            else { continue }
            let source = try String(contentsOf: input, encoding: .utf8)
            let expected = try JSONDecoder().decode(
                Expected.self, from: Data(contentsOf: dir.appendingPathComponent("expected.json")))
            let got = try lib.render(source)
            let at = Comment(rawValue: "\(area)/\(name)")
            #expect(got.root == expected.root, at)
            #expect(got.incomplete == expected.incomplete, at)
            #expect(Set(got.unresolved) == Set(expected.unresolved), at)
            #expect(Set(got.orphans) == Set(expected.orphans), at)
            #expect(got.errors.map(\.code).sorted() == expected.errors.map(\.code).sorted(), at)
            if let state = expected.state { #expect(got.state == state, at) }
            ran += 1
        }
    }
    #expect(ran >= 30, "only \(ran) cases ran")
}

@Test func streamSplitInsideACharacterEqualsBatch() throws {
    let lib = try library()
    let source = "root = Stack([t])\nt = Text(\"café ☕\")\n"
    let bytes = Array(source.utf8)
    let stream = try lib.makeStream()
    for start in stride(from: 0, to: bytes.count, by: 3) {
        try stream.push(bytes: Array(bytes[start..<min(start + 3, bytes.count)]))
        _ = try stream.render()
    }
    let streamed = try stream.finish()
    #expect(streamed == (try lib.render(source)))
    #expect(streamed.errors.isEmpty)
}

@Test func userStateSurvivesAndActionsAreData() throws {
    let lib = try library()
    let stream = try lib.makeStream()
    try stream.push("$n = 1\nroot = Stack([b])\nb = Button(\"Go\", Action([@ToAssistant(\"hi\")]))\n")
    try stream.setState("$n", valueJSON: "42")
    let r = try stream.finish()
    #expect(r.state["$n"] == .number(42))
    let root = try #require(r.root.component)
    #expect(root.type == "Stack")
    guard case .array(let children)? = root.props["children"] else {
        Issue.record("no children")
        return
    }
    let button = try #require(children.first?.component)
    #expect(button.props["action"]?.actionSteps == [ActionStep(action: "ToAssistant", args: [.string("hi")])])
    #expect(throws: GenuiError.self) { try stream.setState("n", valueJSON: "1") }
}

@Test func promptIsByteIdenticalToLangCore() throws {
    let specJSON = try text("prompt/expected-spec.json")
    let expected = try text("prompt/expected-prompt.txt")
    // The Rust test passes `{ tools: spec.tools }`. Options are merged over the spec, which
    // already holds `tools`, so no options is the same input. Re-encoding them here would
    // not do: JSONSerialization loses key order, and the prompt prints tool schemas in order.
    let lib = try GenuiLibrary(specJSON: specJSON)
    let prompt = try lib.prompt()
    #expect(prompt == expected)
}

@Test func mergeAndValidate() throws {
    #expect(try Genui.merge(current: "root = Stack([a])\na = Text(\"x\")", patch: "a = Text(\"y\")")
        == "root = Stack([a])\na = Text(\"y\")")
    #expect(try Genui.validate(valueJSON: "\"\"", rulesJSON: "{\"required\": true}") == .invalid(rule: "required"))
    #expect(try Genui.validate(valueJSON: "\"ab\"", rulesJSON: "{\"pattern\": \"^[a-z]+$\"}") == .valid)
    #expect(try Genui.validate(valueJSON: "\"ab\"", rulesJSON: "{\"pattern\": \"(?=a)\"}") == .unchecked(rule: "pattern"))
}

@Test func diagnosticsAndRepair() throws {
    let lib = try library()
    let bad = "root = Stack([a])\na = Text((1 + 2)^3 \"x\")\nb = (1 + 2)^3"
    let found = try lib.render(bad).diagnostics
    #expect(found.contains { $0.code == "trailing-tokens" && $0.statementId == "b" && $0.severity == "error" })
    #expect(try lib.repairPrompt(bad)?.contains("`b`") == true)
    #expect(try lib.repairPrompt("root = Stack([])") == nil)
    #expect(try lib.render("root = Stack([])").diagnostics.isEmpty)
}

@Test func environmentGivesAClockAndAZone() throws {
    let lib = try GenuiLibrary(specJSON: #"{"root": "T", "schema": {"$defs": {"T": {"properties": {"v": {}}}}, "functions": {"Today": {"params": {"properties": {}}, "returns": {"type": "string"}}, "FormatDate": {"params": {"properties": {"date": {}, "style": {"type": "string"}}, "required": ["date"]}, "returns": {"type": "string"}}}}}"#)
    let stream = try lib.makeStream()
    try stream.push(#"root = T([@Today(), @FormatDate("2026-07-01T16:00:00Z", "time")])"#)
    #expect(try stream.finish().errors.first?.code == "runtime-error")
    let now = Date(timeIntervalSince1970: 1_791_581_400)
    // 21:30 UTC is already the next day in Kolkata.
    try stream.setEnv(now: now, timeZone: TimeZone(identifier: "Asia/Kolkata")!)
    #expect(try stream.finish().root["props"]?["v"] == .array([.string("2026-10-10"), .string("9:30 PM")]))
    // Summer time, so the transitions are read too.
    try stream.setEnv(now: now, timeZone: TimeZone(identifier: "America/New_York")!)
    #expect(try stream.finish().root["props"]?["v"] == .array([.string("2026-10-09"), .string("12:00 PM")]))
    #expect(throws: GenuiError.self) { try stream.setEnv(json: "[]") }
}

@Test func errorsCarryCodeAndMessage() throws {
    #expect { try GenuiLibrary(specJSON: "{") } throws: { ($0 as? GenuiError)?.code == .json }
    #expect {
        try GenuiLibrary(specJSON: "{\"root\": \"Nope\", \"components\": {}}")
    } throws: { e in
        guard let e = e as? GenuiError else { return false }
        return e.code == .library && !e.message.isEmpty
    }
    let lib = try library()
    #expect { try lib.render("root = Stack([])\0") } throws: { ($0 as? GenuiError)?.code == .invalidArgument }
    let stream = try lib.makeStream()
    #expect { try stream.push(String(repeating: "x", count: 600 * 1024)) } throws: {
        ($0 as? GenuiError)?.code == .limit
    }
    try stream.push(bytes: [0xC3])
    #expect { try stream.finish() } throws: { ($0 as? GenuiError)?.code == .invalidArgument }
}

@Test func streamOutlivesItsLibrary() throws {
    var lib: GenuiLibrary? = try library()
    let stream = try lib!.makeStream()
    lib = nil
    try stream.push("root = Stack([])")
    #expect(try stream.finish().errors.isEmpty)
}

@Test func runtimeQueriesMutationsAndForms() throws {
    let lib = try library()
    let s = try lib.makeStream()
    try s.push("""
    $title = "Bug"
    t = Query("list", {}, {n: 0})
    m = Mutation("create", {title: $title})
    root = Stack([Metric("N", t.n), Form("f", [Input("note", "Note")]), Button("Go", Action([@Run(m), @Set($title, m.data.title), @ToAssistant("Done")]))])
    """)
    #expect(try s.toolCalls().calls.isEmpty)
    _ = try s.finish()
    let due = try s.toolCalls()
    #expect(due.calls.count == 1)
    #expect(due.queries["t"]?.loading == true)
    _ = try s.toolResult(id: due.calls[0].id, resultJSON: #"{"n": 4}"#)
    let root = try s.finish().root
    guard case .array(let children)? = root["props"]?["children"] else {
        Issue.record("no children")
        return
    }
    #expect(children.first?["props"]?["value"] == .number(4))

    try s.setField(form: "f", name: "note", valueJSON: #""hi""#, componentType: "input")
    let pointer = "/props/children/2/props/action"
    let started = try s.dispatch(pointer: pointer, form: "f")
    #expect(started.events.isEmpty)
    #expect(started.calls.first?.kind == "mutation")
    #expect(started.calls.first?.args["title"] == .string("Bug"))
    let done = try s.toolResult(id: started.calls[0].id, resultJSON: #"{"title": "Fixed"}"#)
    #expect(done.events.first?.humanFriendlyMessage == "Done")
    #expect(done.events.first?.formName == "f")
    #expect(done.events.first?.formState["f"]?["note"]?["value"] == .string("hi"))
    #expect(try s.finish().state["$title"] == .string("Fixed"))

    let label = try s.dispatch(pointer: nil, label: "Hello")
    #expect(label.events.first?.humanFriendlyMessage == "Hello")

    let failed = try s.dispatch(pointer: pointer)
    let stopped = try s.toolError(id: failed.calls[0].id, message: "tool-not-found: no tool")
    #expect(stopped.events.isEmpty)
    #expect(stopped.errors.first?.code == "tool-not-found")

    try s.invalidate("t")
    #expect(try s.toolCalls().queries["t"]?.refetching == true)
    #expect(throws: GenuiError.self) { try s.dispatch(pointer: "/props/children/0") }
}

// Level 2 (interactions.json), ported from `interactions` in crates/genui-lang/tests/
// conformance.rs. The Rust harness finds a clicked or typed component through the parsed
// statement (its type and first argument). The bindings have no parser API, so this reads
// the statement line from input.oui instead (`id = Button("Label"`), which every level 2
// fixture satisfies. The first argument's prop name comes from the library's
// `components[type].signature` (`Button(label: ...`): `JSONValue.object` is a Dictionary,
// so the schema's key order, which the Rust `Library` uses, is lost on decoding.

private struct Located {
    let pointer: String
    let form: String?
    let props: [String: JSONValue]
}

private func json(_ v: some Encodable) throws -> String {
    String(decoding: try JSONEncoder().encode(v), as: UTF8.self)
}

private func plain(_ v: some Encodable) throws -> JSONValue {
    try JSONDecoder().decode(JSONValue.self, from: JSONEncoder().encode(v))
}

private func firstParam(_ type: String) throws -> String? {
    let spec = try JSONDecoder().decode(JSONValue.self, from: Data(text("1.0/library.json").utf8))
    guard case .string(let sig)? = spec["components"]?[type]?["signature"],
          let open = sig.firstIndex(of: "(") else { return nil }
    let rest = sig[sig.index(after: open)...]
    let end = rest.firstIndex { $0 == ":" || $0 == "?" || $0 == "," || $0 == ")" } ?? rest.endIndex
    return String(rest[..<end]).trimmingCharacters(in: .whitespaces)
}

private func locate(_ id: String, input: String, root: JSONValue) throws -> Located? {
    let escaped = NSRegularExpression.escapedPattern(for: id)
    let re = try NSRegularExpression(
        pattern: #"^\#(escaped)\s*=\s*([A-Za-z_]\w*)\(\s*("(?:[^"\\]|\\.)*")"#,
        options: [.anchorsMatchLines])
    let ns = input as NSString
    guard let m = re.firstMatch(in: input, range: NSRange(location: 0, length: ns.length)) else {
        return nil
    }
    let type = ns.substring(with: m.range(at: 1))
    let first = try JSONDecoder().decode(String.self, from: Data(ns.substring(with: m.range(at: 2)).utf8))
    guard let key = try firstParam(type) else { return nil }
    // Dictionary order is not the render's prop order, so with two equal matches this could
    // pick a different one than Rust. No level 2 fixture has two.
    func walk(_ v: JSONValue, _ ptr: String, _ form: String?) -> Located? {
        switch v {
        case .array(let a):
            for (i, x) in a.enumerated() {
                if let r = walk(x, "\(ptr)/\(i)", form) { return r }
            }
            return nil
        case .object:
            guard let (t, props) = v.component else { return nil }
            if t == type, props[key] == .string(first) {
                return Located(pointer: ptr, form: form, props: props)
            }
            var inner = form
            if t == "Form" {
                if case .string(let n)? = props["name"] { inner = n } else { inner = nil }
            }
            for (k, x) in props.sorted(by: { $0.key < $1.key }) {
                if let r = walk(x, "\(ptr)/props/\(k)", inner) { return r }
            }
            return nil
        default:
            return nil
        }
    }
    return walk(root, "", nil)
}

/// Replays one case; returns the differences (empty when it conforms).
private func replay(_ input: String, _ c: JSONValue) throws -> [String] {
    guard case .array(let list) = c["interactions"] ?? .array([]) else { return ["no interactions"] }
    let expected = c["expected"] ?? .object([:])
    var tools: [String: JSONValue] = [:]
    var calls: [JSONValue] = []
    var events: [JSONValue] = []
    var diffs: [String] = []
    let s = try library().makeStream()

    // Answers due calls depth first, as the Rust harness does.
    func pump(_ due: [ToolCall]) throws {
        var pending = Array(due.reversed())
        while let call = pending.popLast() {
            let d: Dispatch
            if let result = tools[call.tool] {
                let entry = JSONValue.object(["tool": .string(call.tool), "args": call.args])
                // Consecutive identical calls count once.
                if calls.last != entry { calls.append(entry) }
                d = try s.toolResult(id: call.id, resultJSON: json(result))
            } else {
                d = try s.toolError(id: call.id, message: "tool-not-found: no tool `\(call.tool)`")
            }
            events += try d.events.map(plain)
            pending += d.calls.reversed()
        }
    }

    // `tool` interactions before the first user interaction apply before mount.
    let first = list.firstIndex { $0["tool"] == nil } ?? list.count
    for i in list[..<first] {
        if case .string(let t)? = i["tool"] { tools[t] = i["result"] ?? .null }
    }
    try s.push(input)
    _ = try s.finish()
    try pump(s.toolCalls().calls)

    for i in list[first...] {
        let root = try s.finish().root
        if case .string(let t)? = i["tool"] {
            tools[t] = i["result"] ?? .null
        } else if case .string(let id)? = i["click"] {
            guard let at = try locate(id, input: input, root: root) else {
                diffs.append("click: `\(id)` is not rendered")
                continue
            }
            var label = ""
            if case .string(let l)? = at.props["label"] { label = l }
            let pointer = at.props["action"] == nil ? nil : "\(at.pointer)/props/action"
            do {
                let d = try s.dispatch(pointer: pointer, form: at.form, label: label)
                events += try d.events.map(plain)
                try pump(d.calls)
            } catch {
                diffs.append("click `\(id)`: \(error)")
            }
        } else if case .array(let pair)? = i["type"], pair.count == 2, case .string(let id) = pair[0] {
            guard let at = try locate(id, input: input, root: root) else {
                diffs.append("type: `\(id)` is not rendered")
                continue
            }
            if let binding = at.props["value"]?.binding {
                try s.setState(binding, valueJSON: json(pair[1]))
            } else {
                var name = ""
                if case .string(let n)? = at.props["name"] { name = n }
                try s.setField(form: at.form, name: name, valueJSON: json(pair[1]), componentType: "input")
            }
            try pump(s.toolCalls().calls)
        }
    }

    // Events in order, each on the keys it lists; `"formName": null` is absent or null.
    var want: [JSONValue] = []
    if case .array(let w)? = expected["events"] { want = w }
    let same = want.count == events.count && zip(want, events).allSatisfy { w, a in
        guard case .object(let wo) = w else { return false }
        return wo.allSatisfy { k, v in (a[k] ?? .null) == v }
    }
    if !same { diffs.append("events: expected \(want), got \(events)") }
    if case .object(let st)? = expected["state"] {
        let state = try s.finish().state
        for (k, v) in st where (state[k] ?? .null) != v {
            diffs.append("state \(k): expected \(v), got \(state[k] ?? .null)")
        }
    }
    if let tc = expected["toolCalls"], tc != .array(calls) {
        diffs.append("toolCalls: expected \(tc), got \(calls)")
    }
    return diffs
}

private func interactionCases() throws -> [(where: String, input: String, case: JSONValue)] {
    let fm = FileManager.default
    let base = fixtures.appendingPathComponent("1.0")
    var out: [(String, String, JSONValue)] = []
    for area in try fm.contentsOfDirectory(atPath: base.path).sorted() {
        let areaURL = base.appendingPathComponent(area)
        var isDir: ObjCBool = false
        guard fm.fileExists(atPath: areaURL.path, isDirectory: &isDir), isDir.boolValue else { continue }
        for name in try fm.contentsOfDirectory(atPath: areaURL.path).sorted() {
            let dir = areaURL.appendingPathComponent(name)
            let file = dir.appendingPathComponent("interactions.json")
            guard fm.fileExists(atPath: file.path) else { continue }
            out.append((
                "\(area)/\(name)",
                try String(contentsOf: dir.appendingPathComponent("input.oui"), encoding: .utf8),
                try JSONDecoder().decode(JSONValue.self, from: Data(contentsOf: file))
            ))
        }
    }
    return out
}

@Test func conformanceInteractionCases() throws {
    let cases = try interactionCases()
    for (at, input, c) in cases {
        let diffs = try replay(input, c)
        #expect(diffs.isEmpty, Comment(rawValue: "\(at): \(diffs.joined(separator: "\n"))"))
    }
    #expect(cases.count == 12)
}

/// Sets the value at `path` (object keys and array indexes) inside `v`.
private func setting(_ v: JSONValue, _ path: ArraySlice<String>, _ new: JSONValue) -> JSONValue {
    guard let k = path.first else { return new }
    switch v {
    case .object(var o):
        o[k] = setting(o[k] ?? .null, path.dropFirst(), new)
        return .object(o)
    case .array(var a):
        let i = Int(k)!
        a[i] = setting(a[i], path.dropFirst(), new)
        return .array(a)
    default:
        return v
    }
}

@Test func interactionReplayReportsAChangedExpectation() throws {
    let cases = Dictionary(uniqueKeysWithValues: try interactionCases().map { ($0.where, $0) })
    let q = try #require(cases["actions/006-query-rerun-on-state"])
    for (path, wrong) in [
        ("expected/state/$status", JSONValue.string("open")),
        ("expected/toolCalls/1/args/status", .string("open")),
        ("expected/events", .array([.object(["type": .string("open_url")])])),
    ] {
        let c = setting(q.case, path.split(separator: "/").map(String.init)[...], wrong)
        #expect(try !replay(q.input, c).isEmpty, Comment(rawValue: "\(path) change not detected"))
    }
    let f = try #require(cases["state/003-form-scope"])
    let c = setting(f.case, ["expected", "events", "0", "formName"], .null)
    #expect(try !replay(f.input, c).isEmpty, "formName change not detected")
}
