// The JSON shapes genui returns (same as bindings/typescript/src/types.ts).

/// Any JSON value. Numbers are `Double`, as in JSON itself.
public enum JSONValue: Sendable, Hashable, Codable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() { self = .null }
        else if let b = try? c.decode(Bool.self) { self = .bool(b) }
        else if let n = try? c.decode(Double.self) { self = .number(n) }
        else if let s = try? c.decode(String.self) { self = .string(s) }
        else if let a = try? c.decode([JSONValue].self) { self = .array(a) }
        else { self = .object(try c.decode([String: JSONValue].self)) }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let b): try c.encode(b)
        case .number(let n): try c.encode(n)
        case .string(let s): try c.encode(s)
        case .array(let a): try c.encode(a)
        case .object(let o): try c.encode(o)
        }
    }

    public subscript(key: String) -> JSONValue? {
        if case .object(let o) = self { return o[key] }
        return nil
    }

    // The summary format has no type tag, so these go by shape: a plain data object with
    // exactly these keys would match too. Check the library's schema when that matters.

    /// A component node: `{ "type": ..., "props": {...} }`.
    public var component: (type: String, props: [String: JSONValue])? {
        guard case .string(let t)? = self["type"], case .object(let p)? = self["props"] else {
            return nil
        }
        return (t, p)
    }

    /// An action prop: `{ "actions": [{ "action", "args" }] }`. genui never runs these.
    public var actionSteps: [ActionStep]? {
        guard case .array(let steps)? = self["actions"] else { return nil }
        return steps.compactMap { step in
            guard case .string(let name)? = step["action"] else { return nil }
            guard case .array(let args)? = step["args"] else { return ActionStep(action: name, args: []) }
            return ActionStep(action: name, args: args)
        }
    }

    /// A prop bound to state: `{ "$binding": "$name" }`.
    public var binding: String? {
        if case .string(let name)? = self["$binding"] { return name }
        return nil
    }
}

/// One step of an action. Names drop the `@`: ToAssistant, OpenUrl, Set, Reset, Run, or a
/// custom action's name. The host decides what a step does.
public struct ActionStep: Sendable, Hashable {
    public let action: String
    public let args: [JSONValue]
}

/// An entry of `errors` (OpenUI Lang 1.1, section 8.3). Match on `code`; `message` and
/// `hint` are text for the model.
public struct LangError: Sendable, Hashable, Codable {
    public let source: String
    public let code: String
    public let statementId: String?
    public let component: String?
    public let path: String?
    public let message: String
    public let hint: String?
    /// `"warning"` for an error the page still renders through.
    public let severity: String?
}

/// An entry of `diagnostics`: source text the parser dropped or cut without an error.
public struct Diagnostic: Sendable, Hashable, Codable {
    /// `statement-dropped`, `trailing-tokens`, `skipped-character`, `lost-arguments`,
    /// `unsupported-syntax`, `unknown-prop` or `limit-exceeded`.
    public let code: String
    /// `"error"`: the page may show a wrong value. `"warning"`: it is as written.
    public let severity: String
    public let statementId: String?
    /// The source text concerned, at most 120 characters.
    public let text: String
    public let message: String
    public let hint: String?
}

/// One render of a reply.
public struct RenderResult: Sendable, Hashable, Codable {
    /// The summary tree to draw, or `.null` when nothing renders yet.
    public let root: JSONValue
    public let errors: [LangError]
    /// Names referenced but never defined.
    public let unresolved: [String]
    /// Statements the entry never reaches.
    public let orphans: [String]
    /// The text ended inside an unclosed string or bracket. Usually while streaming, but a
    /// final render that ends that way is incomplete too.
    public let incomplete: Bool
    /// State values after this render, `["$name": value]`.
    public let state: [String: JSONValue]
    /// Text the parser dropped or cut: `(1 + 2)^3` renders 3. Check for severity `"error"`
    /// before trusting the page, or ask for a repair (`GenuiLibrary.repairPrompt`).
    public let diagnostics: [Diagnostic]
}

/// The result of `Genui.validate`. Never treat `.unchecked` as valid: the pattern could mean
/// something different from JavaScript's reading of it.
public enum ValidationResult: Sendable, Hashable {
    case valid
    case invalid(rule: String)
    case unchecked(rule: String)
}

// The runtime (genui.h "THE RUNTIME"). genui never makes a tool call or opens a URL: it says
// which calls are due and which events a click produced, and the host acts.

/// A tool call the host makes, then answers with `GenuiStream.toolResult` or `toolError`.
public struct ToolCall: Sendable, Hashable, Codable {
    public let id: UInt64
    /// `"query"` or `"mutation"`.
    public let kind: String
    /// The `Query` or `Mutation` statement.
    public let statement: String
    public let tool: String
    public let args: JSONValue
    /// A query's refresh interval in seconds: call `GenuiStream.invalidate` on that timer.
    public let refresh: Double?
}

/// A host event (spec section 6.3).
public struct HostEvent: Sendable, Hashable, Codable {
    /// `continue_conversation`, `open_url`, or a custom action's name.
    public let type: String
    public let humanFriendlyMessage: String
    public let params: [String: JSONValue]
    /// The nearest form around the component, when there is one.
    public let formName: String?
    public let formState: [String: JSONValue]
}

/// What a click or a tool answer produced.
public struct Dispatch: Sendable, Hashable, Codable {
    public let events: [HostEvent]
    /// Calls now due: a mutation the action waits on, queries whose arguments changed.
    public let calls: [ToolCall]
    public let errors: [LangError]
}

public struct QueryStatus: Sendable, Hashable, Codable {
    public let loading: Bool
    public let refetching: Bool
    public let error: String?
}

public struct ToolCalls: Sendable, Hashable, Codable {
    public let calls: [ToolCall]
    public let queries: [String: QueryStatus]
}
