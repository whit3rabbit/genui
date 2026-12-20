## Add to your project

Build the archive in the checkout. Add its header directory to your include path and the archive to your linker inputs. C++ callers can include the same header.

```bash
(cd ../genui && cargo build --locked --release -p genui-ffi --lib)
```

## First render

Save this as `hello.c`. It embeds the [quickstart library](https://whit3rabbit.github.io/genui/library.json) so you can run it without a file reader.

```c
#include <stdio.h>
#include "genui.h"

int main(void) {
    const char *spec =
        "{\"root\":\"Text\",\"components\":{\"Text\":{\"signature\":\"Text(text: string)\"}},"
        "\"schema\":{\"$defs\":{\"Text\":{\"properties\":{\"text\":{\"type\":\"string\"}},"
        "\"required\":[\"text\"]}}}}";
    if (genui_abi_version() != GENUI_ABI_VERSION) return 1;
    GenuiLibrary *lib = NULL;
    char *frame = NULL;
    int rc = genui_library_new(spec, &lib);
    if (rc == GENUI_OK) {
        rc = genui_render(lib, "root = Text(\"Hello, genui!\")", true, &frame);
    }
    if (rc == GENUI_OK) {
        puts(frame);
        genui_string_free(frame);
    } else {
        char message[512];
        genui_last_error(message, sizeof message);
        fprintf(stderr, "%s\n", message);
    }
    if (lib) genui_library_free(lib);
    return rc;
}
```

## Compile and run

On macOS, run the following commands from your app. On Linux add `-lgcc_s -lutil -lrt -lpthread -ldl` after the archive.

```bash
cc -std=c11 -I ../genui/crates/genui-ffi/include hello.c \
  ../genui/target/release/libgenui_ffi.a -lm -o hello
./hello
```

## Ownership

Free each returned JSON string with `genui_string_free`. Free libraries with `genui_library_free` and streams with `genui_stream_free`. Read errors on the calling thread before the next genui call. See the [C ABI reference](https://whit3rabbit.github.io/genui/api.html#6-c-abi-reference) and the [streaming recipe](https://whit3rabbit.github.io/genui/integrating.html#c).
