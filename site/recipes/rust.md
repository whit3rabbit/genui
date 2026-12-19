## Add to your project

Use the Rust crate directly in a CLI, server or Tauri backend. Run this from your existing Cargo package. Use Rust 1.85 or later with the current lockfile.

```bash
cargo add genui-lang
```

## First render

```rust
use genui_lang::{render, Library, NoHost};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let spec = std::fs::read_to_string("library.json")?;
    let library = Library::from_json(&spec)?;
    let (frame, _state) = render(
        r#"root = Text("Hello, genui!")"#, &library, true, &NoHost,
    );
    println!("{}", frame.root);
    Ok(())
}
```

`NoHost` suffices for this component. Use `StdHost` when the library declares Intelligent UI functions. For features still on the main branch, use the path dependency below with a local checkout.
