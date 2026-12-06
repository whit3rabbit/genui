# Vendored fixtures

`1.0/` is a copy of `spec/fixtures/1.0/` from https://github.com/thesysdev/openui
at commit `5d0d1f51bda574f78e369354fc937aec54252a36`, used as the conformance oracle.

`prompt/expected-spec.json` and `prompt/expected-prompt.txt` come from
`packages/swift-lang/Tests/SharedFixtureTests/Fixtures/` at the same commit: a library spec
and the system prompt lang-core generates for it. The prompt text in `src/prompt.rs` is
copied from `packages/lang-core/src/parser/prompt.ts` at that commit.

The license for all of it follows.

```text
The MIT License (MIT)

Copyright (c) 2011-2024 Thesys Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```
