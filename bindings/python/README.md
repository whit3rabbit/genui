# genui for Python

`ctypes` over genui's C ABI, standard library only, CPython 3.9 or later. See the [Python guide](https://whit3rabbit.github.io/genui/python.html).

```bash
./build-lib.sh                               # builds the shared library into genui/
python3 -m unittest discover -s tests -v
```

```python
from genui import Genui

g = Genui()                                  # or Genui(path), or GENUI_LIB=path
with g.library(open("library.json").read()) as lib:
    print(lib.render('root = Stack([Text("hi")])')["root"])
```
