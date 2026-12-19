## Add to your project

Use Go 1.22+ with cgo enabled and a C compiler. Build the static library and point your app's `go.mod` at the local module.

```bash
(cd ../genui/bindings/go && ./build.sh)
go mod edit -require=github.com/whit3rabbit/genui/bindings/go@v0.0.0
go mod edit -replace=github.com/whit3rabbit/genui/bindings/go=../genui/bindings/go
```

## First render

```go
package main

import (
    "fmt"
    "os"

    "github.com/whit3rabbit/genui/bindings/go"
)

func main() {
    spec, err := os.ReadFile("library.json")
    if err != nil { panic(err) }
    lib, err := genui.NewLibrary(string(spec))
    if err != nil { panic(err) }
    defer lib.Close()

    frame, err := lib.Render(`root = Text("Hello, genui!")`, true)
    if err != nil { panic(err) }
    fmt.Println(frame.Root)
}
```
