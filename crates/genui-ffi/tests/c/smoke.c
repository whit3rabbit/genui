/* Compiled and run by tests/c_smoke.rs: the header compiles as C, links against the
 * static library, and a host can drive a reply end to end. argv[1] is a library spec. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "genui.h"

static int failures = 0;

#define CHECK(cond)                                                            \
    do {                                                                       \
        if (!(cond)) {                                                         \
            char msg[512];                                                     \
            genui_last_error(msg, sizeof msg);                                 \
            fprintf(stderr, "FAIL %s:%d: %s (last error: %s)\n", __FILE__,     \
                    __LINE__, #cond, msg);                                     \
            failures++;                                                        \
        }                                                                      \
    } while (0)

static char *read_file(const char *path) {
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    fseek(f, 0, SEEK_END);
    long n = ftell(f);
    fseek(f, 0, SEEK_SET);
    char *buf = malloc((size_t)n + 1);
    if (fread(buf, 1, (size_t)n, f) != (size_t)n) { fclose(f); free(buf); return NULL; }
    buf[n] = 0;
    fclose(f);
    return buf;
}

int main(int argc, char **argv) {
    CHECK(genui_abi_version() == GENUI_ABI_VERSION);
    if (argc < 2) { fprintf(stderr, "usage: smoke <library.json>\n"); return 2; }
    char *spec = read_file(argv[1]);
    CHECK(spec != NULL);

    GenuiLibrary *lib = NULL;
    CHECK(genui_library_new("{", &lib) == GENUI_ERR_JSON);
    CHECK(genui_last_error(NULL, 0) > 0);
    CHECK(genui_library_new(spec, &lib) == GENUI_OK);
    free(spec);

    char *out = NULL;
    CHECK(genui_prompt(lib, "{\"bindings\": true}", &out) == GENUI_OK);
    CHECK(out && strstr(out, "## Built-in Functions") != NULL);
    genui_string_free(out);

    GenuiStream *s = NULL;
    CHECK(genui_stream_new(lib, &s) == GENUI_OK);
    const char *reply = "root = Card(\"Hello\", [Text(\"from C\")])";
    size_t len = strlen(reply);
    for (size_t i = 0; i < len; i += 7) {
        size_t n = len - i < 7 ? len - i : 7;
        CHECK(genui_stream_push(s, (const uint8_t *)reply + i, n) == GENUI_OK);
        CHECK(genui_stream_render(s, &out) == GENUI_OK);
        genui_string_free(out);
    }
    CHECK(genui_stream_finish(s, &out) == GENUI_OK);
    CHECK(out && strstr(out, "\"type\":\"Card\"") != NULL);
    CHECK(out && strstr(out, "\"errors\":[]") != NULL);
    genui_string_free(out);
    /* The runtime: no action on a Card, so a NULL pointer sends the label. */
    CHECK(genui_stream_tool_calls(s, &out) == GENUI_OK);
    genui_string_free(out);
    CHECK(genui_stream_set_field(s, NULL, "note", "\"x\"", "input") == GENUI_OK);
    CHECK(genui_stream_dispatch(s, NULL, NULL, "Hi", &out) == GENUI_OK);
    CHECK(out && strstr(out, "\"humanFriendlyMessage\":\"Hi\"") != NULL);
    genui_string_free(out);
    CHECK(genui_stream_tool_result(s, 1, "null", NULL, &out) == GENUI_OK);
    genui_string_free(out);
    CHECK(genui_stream_invalidate(s, "q") == GENUI_OK);
    genui_stream_free(s);

    CHECK(genui_validate("\"x\"", "{\"minLength\": 3}", &out) == GENUI_OK);
    CHECK(out && strcmp(out, "{\"result\":\"invalid\",\"rule\":\"minLength\"}") == 0);
    genui_string_free(out);

    genui_library_free(lib);
    if (failures == 0) printf("ok\n");
    return failures == 0 ? 0 : 1;
}
