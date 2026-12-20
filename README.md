# <img src="site/assets/mark.svg" width="36" height="36" align="absmiddle" alt=""> genui

**[Documentation](https://whit3rabbit.github.io/genui/)** · **[Live examples](https://whit3rabbit.github.io/genui/components.html)** · **[Preview all 50 components](https://whit3rabbit.github.io/genui/wasm.html#component-library)** · [API reference](https://whit3rabbit.github.io/genui/api.html) · [Changelog](https://github.com/whit3rabbit/genui/blob/main/CHANGELOG.md)

genui is a Rust library that turns a model's reply into interactive cards, charts and forms in your chat app. A user can change the number of seats on a pricing card and see the new total without another model call.

<p align="center">
  <a href="https://whit3rabbit.github.io/genui/components.html#weather-card"><picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/weather-dark.png">
    <img src="docs/screenshots/weather-light.png" width="256" alt="Try the San Francisco forecast with a Fahrenheit and Celsius switch">
  </picture></a>
  <a href="https://whit3rabbit.github.io/genui/components.html#bar-chart"><picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/chart-dark.png">
    <img src="docs/screenshots/chart-light.png" width="256" alt="Compare daily running and walking distances on a bar chart">
  </picture></a>
  <a href="https://whit3rabbit.github.io/genui/components.html#pricing-slider"><picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/slider-dark.png">
    <img src="docs/screenshots/slider-light.png" width="256" alt="Move the seat slider to recalculate a monthly plan">
  </picture></a>
</p>

The model writes [OpenUI Lang](https://github.com/thesysdev/openui/blob/main/spec/language.md). As the reply streams in, genui checks it against your component library and returns a JSON tree. Your app draws the views and decides which actions can open links or call tools.

## Install

### Rust

```sh
cargo add genui-lang
```

### TypeScript and WebAssembly

From your app directory, build the local package with Rust and Node 22.18 or later.

```sh
git clone https://github.com/whit3rabbit/genui.git ../genui
rustup target add wasm32-unknown-unknown
(cd ../genui/bindings/typescript && npm run build:wasm)
npm install ../genui/bindings/typescript
```

[Render your first component](https://whit3rabbit.github.io/genui/quickstart.html) or [add genui to an existing app](https://whit3rabbit.github.io/genui/integrating.html).

[Rust](https://whit3rabbit.github.io/genui/rust.html) · [TypeScript](https://whit3rabbit.github.io/genui/typescript.html) · [Swift](https://whit3rabbit.github.io/genui/swift.html) · [Python](https://whit3rabbit.github.io/genui/python.html) · [Go](https://whit3rabbit.github.io/genui/go.html) · [Kotlin](https://whit3rabbit.github.io/genui/kotlin.html) · [C and C++](https://whit3rabbit.github.io/genui/c.html)

## License

[MIT](LICENSE). genui independently implements [Thesys’s OpenUI Lang](https://github.com/thesysdev/openui). See the [OpenUI](crates/genui-lang/tests/fixtures/NOTICE.md) and [Intelligent UI](https://whit3rabbit.github.io/genui/libraries/NOTICE.md) notices.
