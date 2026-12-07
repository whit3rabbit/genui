# The JSON shapes genui returns, as TypedDicts. They are plain dicts at run time: the
# binding parses the C ABI's JSON with `json.loads` and does not convert or check it, so
# key order (props, state) is kept as genui wrote it. docs/API.md and docs/schema/ are the
# reference; these mirror bindings/typescript/src/types.ts.

from __future__ import annotations

from typing import Dict, List, Literal, Optional, TypedDict, Union

Json = Union[None, bool, int, float, str, List["Json"], Dict[str, "Json"]]


class _LangErrorRequired(TypedDict):
    source: Literal["parser", "runtime"]
    code: str
    message: str


class LangError(_LangErrorRequired, total=False):
    """An entry of `errors` (OpenUI Lang 1.0, section 8.3). Match on `code`; `message` and
    `hint` are text for the model."""

    statementId: str
    component: str
    path: str
    hint: str
    # "warning" for an error the page still renders through.
    severity: Literal["warning"]


class RenderResult(TypedDict):
    # The summary tree to draw, or None when nothing renders yet.
    root: Json
    errors: List[LangError]
    unresolved: List[str]
    orphans: List[str]
    incomplete: bool
    # State values after this render, {"$name": value}.
    state: Dict[str, Json]


class ValidationResult(TypedDict, total=False):
    """{"result": "valid"}, {"result": "invalid", "rule": ...} or
    {"result": "unchecked", "rule": "pattern"}. Never treat "unchecked" as valid."""

    result: Literal["valid", "invalid", "unchecked"]
    rule: str


class _ToolCallRequired(TypedDict):
    id: int
    kind: Literal["query", "mutation"]
    statement: str
    tool: str
    args: Json


class ToolCall(_ToolCallRequired, total=False):
    """A tool call the host makes, then answers with `Stream.tool_result` or `tool_error`."""

    # A query's refresh interval in seconds: call `Stream.invalidate` on that timer.
    refresh: float


class _HostEventRequired(TypedDict):
    # "continue_conversation", "open_url", or a custom action's name.
    type: str
    humanFriendlyMessage: str
    params: Dict[str, Json]
    formState: Dict[str, Json]


class HostEvent(_HostEventRequired, total=False):
    """A host event (spec section 6.3)."""

    formName: str


class Dispatch(TypedDict):
    """What a click or a tool answer produced."""

    events: List[HostEvent]
    calls: List[ToolCall]
    errors: List[LangError]


class QueryStatus(TypedDict):
    loading: bool
    refetching: bool
    error: Optional[str]


class ToolCalls(TypedDict):
    calls: List[ToolCall]
    queries: Dict[str, QueryStatus]
