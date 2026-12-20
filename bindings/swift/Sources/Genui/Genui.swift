// Swift binding over genui's C ABI. Every call is synchronous and reads the C library's
// thread-local error on the thread that made the call, so no `await` sits between them.

import CGenui
import Foundation

/// A non-zero return from the C library.
public struct GenuiError: Error, Sendable, Hashable, CustomStringConvertible {
    public enum Code: Int32, Sendable {
        /// A null pointer, text that is not UTF-8 or holds a NUL, or a value outside its set.
        case invalidArgument = 1
        /// A JSON argument did not parse.
        case json = 2
        /// The library spec was rejected.
        case library = 3
        /// Input would pass the source size limit (512 KiB); nothing was added.
        case limit = 4
        /// A bug in genui, caught at the boundary. Nothing happened.
        case panic = 5
        /// A code this binding does not know (a newer C library).
        case unknown = -1
    }

    public let code: Code
    public let message: String
    public var description: String { "genui error \(code): \(message)" }
}

/// Throws the C library's last error when `rc` is not `GENUI_OK`.
private func check(_ rc: Int32) throws {
    guard rc != GENUI_OK else { return }
    let len = genui_last_error(nil, 0)
    var buf = [CChar](repeating: 0, count: len + 1)
    _ = genui_last_error(&buf, buf.count)
    let message = String(decoding: buf.prefix(len).map { UInt8(bitPattern: $0) }, as: UTF8.self)
    throw GenuiError(code: GenuiError.Code(rawValue: rc) ?? .unknown, message: message)
}

/// Runs `body` with `s` as a C string. A NUL inside `s` would cut it short in C, so it is
/// refused instead.
private func withCString<T>(_ s: String, _ name: String, _ body: (UnsafePointer<CChar>) throws -> T) throws -> T {
    if s.utf8.contains(0) {
        throw GenuiError(code: .invalidArgument, message: "\(name) must not contain a NUL character")
    }
    return try s.withCString(body)
}

/// Calls `body` with an out pointer for a C string, then copies and frees the result.
private func takeString(_ body: (UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>) -> Int32) throws -> String {
    var out: UnsafeMutablePointer<CChar>?
    try check(body(&out))
    guard let ptr = out else {
        throw GenuiError(code: .panic, message: "genui returned no string")
    }
    defer { genui_string_free(ptr) }
    return String(cString: ptr)
}

/// As `withCString`, passing nil for a nil string.
private func withOptionalCString<T>(_ s: String?, _ name: String, _ body: (UnsafePointer<CChar>?) throws -> T) throws -> T {
    guard let s else { return try body(nil) }
    return try withCString(s, name) { try body($0) }
}

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

private func decodeRender(_ json: String) throws -> RenderResult {
    try JSONDecoder().decode(RenderResult.self, from: Data(json.utf8))
}

/// Calls that need no library.
public enum Genui {
    /// The binding was written for this ABI; `abiVersion` is what the linked library reports.
    public static let expectedABIVersion: UInt32 = UInt32(GENUI_ABI_VERSION)
    public static var abiVersion: UInt32 { genui_abi_version() }

    /// Edit mode: applies a patch program to the current one and returns the merged text.
    public static func merge(current: String, patch: String) throws -> String {
        try withCString(current, "current") { c in
            try withCString(patch, "patch") { p in
                try takeString { genui_merge(c, p, $0) }
            }
        }
    }

    /// Checks a field value against validation rules, both as JSON text
    /// (`"\"\""`, `"{\"required\": true}"`).
    public static func validate(valueJSON: String, rulesJSON: String) throws -> ValidationResult {
        let json = try withCString(valueJSON, "valueJSON") { v in
            try withCString(rulesJSON, "rulesJSON") { r in
                try takeString { genui_validate(v, r, $0) }
            }
        }
        struct Raw: Decodable { let result: String; let rule: String? }
        let raw = try JSONDecoder().decode(Raw.self, from: Data(json.utf8))
        switch raw.result {
        case "valid": return .valid
        case "invalid": return .invalid(rule: raw.rule ?? "")
        // Anything unknown is treated as not checked, never as valid.
        default: return .unchecked(rule: raw.rule ?? "")
        }
    }
}

/// A component library from OpenUI's library spec. Immutable: share it across threads.
public final class GenuiLibrary: @unchecked Sendable {
    private let handle: OpaquePointer

    public init(specJSON: String) throws {
        var out: OpaquePointer?
        try withCString(specJSON, "specJSON") { s in try check(genui_library_new(s, &out)) }
        guard let out else { throw GenuiError(code: .panic, message: "genui returned no library") }
        handle = out
    }

    deinit { genui_library_free(handle) }

    /// The system prompt, byte-identical to OpenUI lang-core's without `fence` or
    /// `builtinActions`. `optionsJSON` keys: tools, toolCalls, bindings, builtinFunctions, builtinActions, editMode, inlineMode, preamble,
    /// examples, toolExamples, additionalRules, fence.
    public func prompt(optionsJSON: String? = nil) throws -> String {
        guard let optionsJSON else {
            return try takeString { genui_prompt(handle, nil, $0) }
        }
        return try withCString(optionsJSON, "optionsJSON") { o in
            try takeString { genui_prompt(handle, o, $0) }
        }
    }

    /// The next user message for a model whose finished reply `text` has problems, or nil when
    /// there is nothing to repair. Apply the answer with `Genui.merge`; when the message asks
    /// for the whole program, the answer replaces `text`.
    public func repairPrompt(_ text: String) throws -> String? {
        let p = try withCString(text, "text") { t in
            try takeString { genui_repair_prompt(handle, t, $0) }
        }
        return p.isEmpty ? nil : p
    }

    /// Renders a whole reply. `isFinal` false: still streaming, so an unfinished last
    /// statement is not an error.
    public func render(_ text: String, isFinal: Bool = true) throws -> RenderResult {
        try decodeRender(renderJSON(text, isFinal: isFinal))
    }

    /// As `render`, as the JSON text the C library returns.
    public func renderJSON(_ text: String, isFinal: Bool = true) throws -> String {
        try withCString(text, "text") { t in
            try takeString { genui_render(handle, t, isFinal, $0) }
        }
    }

    /// A stream for one reply. It keeps the library alive on its own.
    public func makeStream() throws -> GenuiStream {
        var out: OpaquePointer?
        try check(genui_stream_new(handle, &out))
        guard let out else { throw GenuiError(code: .panic, message: "genui returned no stream") }
        return GenuiStream(handle: out)
    }
}

/// One streamed reply. Use it from one thread or task at a time.
public final class GenuiStream {
    private let handle: OpaquePointer

    fileprivate init(handle: OpaquePointer) { self.handle = handle }

    deinit { genui_stream_free(handle) }

    /// Appends text.
    public func push(_ text: String) throws {
        try push(bytes: Array(text.utf8))
    }

    /// Appends raw UTF-8 bytes. A multi-byte character may be split across pushes.
    public func push(bytes: [UInt8]) throws {
        guard !bytes.isEmpty else { return }
        try bytes.withUnsafeBufferPointer { b in
            try check(genui_stream_push(handle, b.baseAddress, b.count))
        }
    }

    /// Renders what has been pushed so far.
    public func render() throws -> RenderResult {
        try decodeRender(takeString { genui_stream_render(handle, $0) })
    }

    /// Ends the reply and renders it final. A push after this starts a new reply.
    public func finish() throws -> RenderResult {
        try decodeRender(takeString { genui_stream_finish(handle, $0) })
    }

    /// User input: `name` with its `$` ("$sel"), `valueJSON` any JSON. Later defaults never
    /// overwrite it.
    public func setState(_ name: String, valueJSON: String) throws {
        try withCString(name, "name") { n in
            try withCString(valueJSON, "valueJSON") { v in
                try check(genui_stream_set_state(handle, n, v))
            }
        }
    }

    /// The clock, time zone and random seed the built-in functions (`@Today`, `@FormatDate`,
    /// `@Random`, ...) need: `{"nowMs": n, "offsets": [[fromMs, minutes], ...], "seed": n}`,
    /// each optional. Replaces the last one; the next render uses it.
    public func setEnv(json: String) throws {
        try withCString(json, "json") { try check(genui_stream_set_env(handle, $0)) }
    }

    /// `setEnv(json:)` from Foundation types. Dates more than a century away use the nearest
    /// offset known. Call it again when the day changes, or `@Today` stays where it was.
    public func setEnv(
        now: Date = Date(), timeZone: TimeZone = .current, seed: UInt64 = .random(in: 0 ... .max)
    ) throws {
        let century: TimeInterval = 100 * 365.25 * 86_400
        var from = now.addingTimeInterval(-century)
        var offsets: [String] = []
        // Two changes a year for two centuries is 400, well inside genui's limit of 1000.
        while offsets.count < 1000 {
            let minutes = Double(timeZone.secondsFromGMT(for: from)) / 60
            offsets.append("[\(Int64(from.timeIntervalSince1970 * 1000)), \(minutes)]")
            guard let next = timeZone.nextDaylightSavingTimeTransition(after: from),
                next > from, next < now.addingTimeInterval(century)
            else { break }
            from = next
        }
        let ms = Int64(now.timeIntervalSince1970 * 1000)
        try setEnv(
            json: "{\"nowMs\": \(ms), \"offsets\": [\(offsets.joined(separator: ", "))], \"seed\": \(seed)}")
    }

    /// After `finish`: the queries due now, each returned once, and every query's fetch
    /// state. Make each call, then answer it with `toolResult` or `toolError`.
    public func toolCalls() throws -> ToolCalls {
        try decode(ToolCalls.self, takeString { genui_stream_tool_calls(handle, $0) })
    }

    /// The result of tool call `id`, as JSON text. A query result replaces its defaults in
    /// later renders; a mutation's resumes the action that ran it.
    public func toolResult(id: UInt64, resultJSON: String) throws -> Dispatch {
        try withCString(resultJSON, "resultJSON") { r in
            try decode(Dispatch.self, takeString { genui_stream_tool_result(handle, id, r, nil, $0) })
        }
    }

    /// Tool call `id` failed. A message starting `tool-not-found:` reports that code. A
    /// failed mutation stops the action that ran it.
    public func toolError(id: UInt64, message: String) throws -> Dispatch {
        try withCString(message, "message") { m in
            try decode(Dispatch.self, takeString { genui_stream_tool_result(handle, id, nil, m, $0) })
        }
    }

    /// A click. `pointer` is the JSON pointer of an action value in the last render's `root`
    /// (`/props/children/0/props/action`), or nil for a component with no action, which sends
    /// `continue_conversation` with `label`. `form` is the nearest form's name.
    public func dispatch(pointer: String?, form: String? = nil, label: String? = nil) throws -> Dispatch {
        try withOptionalCString(pointer, "pointer") { p in
            try withOptionalCString(form, "form") { f in
                try withOptionalCString(label, "label") { l in
                    try decode(Dispatch.self, takeString { genui_stream_dispatch(handle, p, f, l, $0) })
                }
            }
        }
    }

    /// Fetch query `statement` again on the next `toolCalls` (a refresh timer, a retry).
    public func invalidate(_ statement: String) throws {
        try withCString(statement, "statement") { try check(genui_stream_invalidate(handle, $0)) }
    }

    /// A form field the user changed: `form` the nearest form's name, nil for a page-level
    /// field; `valueJSON` any JSON. It reaches the host in each event's `formState`.
    public func setField(form: String?, name: String, valueJSON: String, componentType: String? = nil) throws {
        try withOptionalCString(form, "form") { f in
            try withCString(name, "name") { n in
                try withCString(valueJSON, "valueJSON") { v in
                    try withOptionalCString(componentType, "componentType") { c in
                        try check(genui_stream_set_field(handle, f, n, v, c))
                    }
                }
            }
        }
    }
}
