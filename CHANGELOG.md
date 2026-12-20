# Changelog

Versions of `genui-lang` and `genui-ffi`, which are released together. In 0.x, a minor release may change the API or the JSON wire format. `genui_abi_version` reports the ABI version.

## [0.4.0] - 2026-12-20

ABI version 2, unchanged.

### Breaking

- `PromptSpec` (Rust) is `#[non_exhaustive]` and has a new field, so it can no longer be built as a struct literal. Use `system_prompt` or `PromptSpec::from_json`.

### Added

- The `fence` prompt option, such as `"fence": "ui"`, for chat replies with a program in a code fence. The prompt then asks for the block instead of telling the model that `root` is the first line of the reply. Without it, the prompt is unchanged.
- A [documentation site](https://whit3rabbit.github.io/genui/) with interactive WebAssembly examples.

### Fixed

- The render result's JSON Schema and the TypeScript and Python types now allow the error sources `query` and `mutation`, which a failed tool call has always reported.
- Outdated docs: error codes, test counts, WebAssembly sizes and exports, and methods missing from the binding tables.

## [0.3.0] - 2026-12-19

### Breaking

- The ABI version goes from 1 to 2: the render JSON has a new required `diagnostics` array. Update the library and its binding together.

### Added

- `diagnostics` lists input the parser dropped, cut or skipped. `errors` is unchanged.
- `genui_repair_prompt` writes the request that asks a model to fix a page.
- The 59 functions of OpenUI's Intelligent UI library. The host supplies the clock, time zone and random seed through `genui_stream_set_env`.
- JSX input, opt-in and unofficial. It never runs JavaScript, and what has no exact equivalent is refused and reported.
- A CopilotKit adapter in the TypeScript package.
- `bindings/python/examples/eval_local.py`, which scores a local model in each format.

## [0.2.0] - 2026-12-07

ABI version 1, unchanged.

### Added

- A runtime for actions, queries and mutations. Tool calls and host effects come back as data.
- `genui_stream_dispatch`, `genui_stream_tool_calls`, `genui_stream_tool_result`, `genui_stream_invalidate` and `genui_stream_set_field`.
- Python, Go and Kotlin bindings.
- Query cycles are reported as errors on final renders.

## [0.1.0] - 2026-12-06

First release: the OpenUI Lang parser, validator, evaluator, streaming and system prompt in Rust, a C ABI, and Swift and TypeScript (WebAssembly) bindings.

[0.4.0]: https://github.com/whit3rabbit/genui/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/whit3rabbit/genui/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/whit3rabbit/genui/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/whit3rabbit/genui/releases/tag/v0.1.0
