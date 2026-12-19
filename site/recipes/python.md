## Add to your project

Use CPython 3.9+ and the standard library. Build the shared library, then add the binding to the import path for this shell.

```bash
(cd ../genui/bindings/python && ./build-lib.sh)
export PYTHONPATH="$PWD/../genui/bindings/python${PYTHONPATH:+:$PYTHONPATH}"
```

## First render

```python
from pathlib import Path
from genui import Genui

spec = Path("library.json").read_text(encoding="utf-8")
with Genui().library(spec) as lib:
    frame = lib.render('root = Text("Hello, genui!")')
    print(frame["root"])
```

For deployment, ship the Python package with a matching native library for the target platform. Set `GENUI_LIB` to its absolute path if you keep it outside the package.
