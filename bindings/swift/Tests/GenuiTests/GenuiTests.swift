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
/// cases are covered by the Rust suite; cases calling the fixture's @Upper need a host
/// function the C ABI does not offer yet.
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
            if source.contains("@Upper") { continue }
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
