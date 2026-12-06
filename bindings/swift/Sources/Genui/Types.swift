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

/// An entry of `errors` (OpenUI Lang 1.0, section 8.3). Match on `code`; `message` and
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
}

/// The result of `Genui.validate`. Never treat `.unchecked` as valid: the pattern could mean
/// something different from JavaScript's reading of it.
public enum ValidationResult: Sendable, Hashable {
    case valid
    case invalid(rule: String)
    case unchecked(rule: String)
}
