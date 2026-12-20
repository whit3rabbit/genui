//! JSX pages (docs/JSX.md). A pair of programs, one in each language, must give one page.

use genui_lang::{Library, Rendered, StdHost, Stream};
use serde_json::{json, Value as Json};

const SPEC: &str = include_str!("../../../docs/libraries/intelligent-ui.json");

fn library(format: &str) -> Library {
    let mut spec: Json = serde_json::from_str(SPEC).unwrap();
    spec["format"] = json!(format);
    Library::from_value(&spec).unwrap()
}

fn page(format: &str, text: &str) -> (Stream, Rendered) {
    let mut s = Stream::new();
    s.push(text);
    let r = s.finish(&library(format), &StdHost::default());
    (s, r)
}

#[track_caller]
fn jsx(text: &str) -> Rendered {
    let r = page("jsx", text).1;
    assert!(r.errors.is_empty(), "{:#?}\n{text}", r.errors);
    assert!(r.diagnostics.is_empty(), "{:#?}\n{text}", r.diagnostics);
    assert!(r.unresolved.is_empty(), "{:?}\n{text}", r.unresolved);
    r
}

#[track_caller]
fn pair(x: &str, openui: &str) {
    let a = jsx(x);
    let b = page("openui", openui).1;
    assert!(b.errors.is_empty(), "{:#?}", b.errors);
    assert_eq!(a.root, b.root, "\n{:#}\n{:#}", a.root, b.root);
}

/// What `{expression}` shows.
#[track_caller]
fn value(setup: &str, e: &str) -> Json {
    let r = jsx(&format!("{{@body {setup}}}<caption>{{{e}}}</caption>"));
    r.root["props"]["children"][0]["props"]["text"].clone()
}

#[track_caller]
fn refused(text: &str, about: &str) -> Rendered {
    let r = page("jsx", text).1;
    let d = r
        .diagnostics
        .iter()
        .find(|d| d.code == "unsupported-syntax" && d.message.contains(about));
    assert!(d.is_some(), "no {about:?} in {:#?}\n{text}", r.diagnostics);
    r
}

/// The sample that was published with the first description of ChatGPT's format.
const SEATS: &str = r#"{@body const [seats, setSeats] = DIL.useState(8)}
{@body const price = seats * 29}

<box border padding={3} gap={2}>
  <text>Seats: {seats}</text>
  <slider min={1} max={50} value={seats} onChange={setSeats} />
  <title size="xl">${price}/mo</title>
</box>
"#;

#[test]
fn the_published_sample() {
    pair(
        SEATS,
        r#"$seats = 8
price = $seats * 29
root = Col([Box([Text("Seats: " + $seats), Slider($seats, 1, 50), Title("$" + price + "/mo", "xl")], null, 2, 3, null, null, true)])"#,
    );
    let (mut s, r) = page("jsx", SEATS);
    assert_eq!(
        r.root["props"]["children"][0]["props"]["children"][1]["props"]["value"],
        json!({"$binding": "$seats"})
    );
    s.set_state("$seats", genui_lang::Value::Num(10.0));
    let r = s.finish(&library("jsx"), &StdHost::default());
    assert_eq!(
        r.root["props"]["children"][0]["props"]["children"][2]["props"]["text"],
        "$290/mo"
    );
}

#[test]
fn prose_is_markdown() {
    pair(
        "# Plan\n\nPick **one**, such as `{a}` or `<b>`.\n\n<divider/>\n\nIf 2 < 3, read <https://a.b>.\n\n```js\nif (a < b) { c() }\n```\n",
        r##"root = Col([Markdown("# Plan\n\nPick **one**, such as `{a}` or `<b>`."), Divider(), Markdown("If 2 < 3, read <https://a.b>.\n\n```js\nif (a < b) { c() }\n```")])"##,
    );
    // The fence models like to put around everything.
    pair(
        "```jsx\n<text>Hi</text>\n```",
        r#"root = Col([Text("Hi")])"#,
    );
}

#[test]
fn blocks() {
    pair(
        r#"{@body const [done, setDone] = useState([2])}
{@body const tasks = [{id: 1, name: "Cut"}, {id: 2, name: "Glue"}]}
{#each tasks as task, i (task.id)}
  <row>
    <text lineThrough={done.includes(task.id)}>{i + 1}. {task.name}</text>
    {#if done.includes(task.id)}<badge color="success">Done</badge>{:else if i === 0}<badge>Next</badge>{:else}<spacer/>{/if}
  </row>
{:else}
  <text>Nothing to do</text>
{/each}"#,
        r#"root = Col([
  Row([Text("1. Cut", null, null, null, null, false), Badge("Next")]),
  Row([Text("2. Glue", null, null, null, null, true), Badge("Done", "success")])])"#,
    );
    pair(
        "{@body const none = []}\n{#each none as {a, b: [c]}}<text>{a}{c}</text>{:else}<text>Empty</text>{/each}",
        r#"root = Col([Text("Empty")])"#,
    );
    // Elements from expressions, and lists inside lists.
    pair(
        r#"<col>
  {[1, 2].map((n) => <text>No. {n}</text>)}
  {false && <text>never</text>}
  {["a", 5].map(x => x)}
  {true ? <><text>x</text><divider/></> : null}
</col>"#,
        r#"root = Col([Text("No. 1"), Text("No. 2"), Text("a"), Text("5"), Text("x"), Divider()])"#,
    );
}

#[test]
fn content_goes_to_the_right_prop() {
    pair(
        r#"<list marker="number"><list-item>One</list-item><ListItem title="Two">
  <text>more &amp; more</text></ListItem></list>
<checkbox checked={true}>Agree</checkbox>
<code language="js">{`a {
  b`}</code>
<text>Takes <badge>25</badge> min</text>
<quote cite="A">Line one
   line two</quote>"#,
        r#"root = Col([List([ListItem("One"), ListItem("Two", null, null, [Text("more & more")])], "number"),
 Checkbox(true, "Agree"), Code("a {\n  b", "js"), Text(["Takes ", Badge("25"), " min"]), Quote("Line one line two", "A")])"#,
    );
}

#[test]
fn tags_in_props() {
    pair(
        r#"{@body const on = true}
<Flashcard front={<text>Q</text>} back={on ? <><text>A</text><divider/></> : "none"}/>
<Table columns={["a", "b"]} rows={[[1, <badge>x</badge>], [2, "y"]]}/>"#,
        r#"root = Col([Flashcard([Text("Q")], [Text("A"), Divider()]), Table(["a", "b"], [[1, Badge("x")], [2, "y"]])])"#,
    );
}

#[test]
fn expressions_match_javascript() {
    let s = r#"const xs = [3, 10, 2]; const people = [{n: "Bo", age: 30}, {n: "al", age: 4}]; const name = "Zoë 😀"; const o = {a: 1, "b c": {d: [7]}}"#;
    for (e, want) in [
        ("1 + 2 * 3 ** 2 - -1", "20"),
        ("\"5\" === 5 ? \"same\" : \"not\"", "not"),
        ("\"5\" == 5 ? \"same\" : \"not\"", "same"),
        ("\"b\" > \"a\" && \"10\" < \"9\" ? 1 : 0", "1"),
        ("null ?? \"none\"", "none"),
        ("0 ?? 5", "0"),
        ("0 || 5", "5"),
        ("xs.length + xs[0] + xs.at(-1)", "8"),
        ("xs.map(x => x * 2).join(\" \")", "6 20 4"),
        ("xs.filter((x, i) => i > 0 && x > 2).length", "1"),
        ("xs.reduce((s, x) => s + x, 0)", "15"),
        ("[...xs].sort((a, b) => a - b).join()", "2,3,10"),
        ("[...xs].sort().join()", "10,2,3"),
        ("people.sort((a, b) => a.n.localeCompare(b.n))[0].n", "al"),
        ("people.find(p => p.age < 18)?.n", "al"),
        ("people.some(({age}) => age > 29) ? \"y\" : \"n\"", "y"),
        ("people.every(p => p.age > 29) ? \"y\" : \"n\"", "n"),
        ("people.findIndex(p => p.n === \"x\")", "-1"),
        ("people.map(p => ({...p, age: p.age + 1})).map(p => p.age).join()", "31,5"),
        ("[...xs.slice(1), 0].includes(0) ? 1 : 2", "1"),
        ("xs.indexOf(10)", "1"),
        ("o[\"b c\"].d[0] + o.a", "8"),
        ("Object.entries(o).length + Object.keys(o)[1]", "2b c"),
        ("Array.from({length: 3}, (_, i) => i * i).join(\"-\")", "0-1-4"),
        ("[...Array(3).keys()].join()", "0,1,2"),
        ("Array(2).fill(\"x\").join(\"\")", "xx"),
        ("Math.round(-2.5) + Math.max(1, 5, 3) + Math.min(4, 2)", "5"),
        ("(1234567.891).toLocaleString()", "1,234,567.891"),
        ("(5).toLocaleString(\"en-US\", {style: \"currency\", currency: \"USD\"})", "$5.00"),
        ("(-1234.5).toLocaleString(undefined, {style: \"currency\", currency: \"EUR\", maximumFractionDigits: 0})", "-€1,235"),
        ("(0.256).toLocaleString(undefined, {style: \"percent\"})", "26%"),
        ("(3).toLocaleString(undefined, {minimumFractionDigits: 2})", "3.00"),
        ("(1.005).toFixed(2) + \" \" + (2.5).toFixed(0) + \" \" + (7).toFixed(2)", "1.00 3 7.00"),
        ("name.length + name[0] + name.slice(0, 3).toUpperCase()", "6ZZOË"),
        ("\" a-b \".trim().split(\"-\").length", "2"),
        ("\"7\".padStart(3, \"0\") + \"ab\".repeat(2)", "007abab"),
        ("\"a.a\".replace(\"a\", \"b\") + \"a.a\".replaceAll(\"a\", \"b\")", "b.ab.b"),
        ("`${xs.length} of ${o.a}\\n`", "3 of 1\n"),
        ("parseInt(\"12px\", 10) + parseFloat(\"1.5e1x\") + Number(\"3\")", "30"),
        ("!xs.length ? \"none\" : \"some\"", "some"),
        ("xs.map(String).join(\"\") + [0, 1].filter(Boolean).length", "31021"),
        ("\"\\u00e9\\x41\\u{1F600}\"", "éA😀"),
        ("5 /* five */ % 3 // rest\n", "2"),
        ("1_000.5", "1000.5"),
    ] {
        assert_eq!(value(s, e), want, "{e}");
    }
}

#[test]
fn functions_are_copied_in() {
    let s = r#"const tax = 0.2
        const gross = (net) => { const t = net * tax; if (net > 100) return "big"; return net + t }
        function fmt(n, unit) { return `${n}${unit}` }
        const tag = t => <badge>{t}</badge>"#;
    assert_eq!(value(s, "fmt(gross(10), \"€\")"), "12€");
    assert_eq!(value(s, "gross(101)"), "big");
    // A caller's name does not reach into the function.
    assert_eq!(value(s, "[1].map(tax => gross(10 * tax)).join()"), "12");
    let r = jsx(&format!(
        "{{@body {s}}}<row>{{[\"a\", \"b\"].map(tag)}}</row>"
    ));
    assert_eq!(
        r.root["props"]["children"][0]["props"]["children"][1]["props"]["text"],
        "b"
    );
    refused(
        "{@body const f = n => f(n - 1)}<text>{f(3)}</text>",
        "calls itself",
    );
}

/// Clicks every button named and returns the state.
fn click(text: &str, labels: &[&str]) -> Json {
    fn find(v: &Json, at: String, label: &str) -> Option<String> {
        if v["props"]["label"] == label {
            return Some(format!("{at}/props/action"));
        }
        match v {
            Json::Object(m) => m
                .iter()
                .find_map(|(k, x)| find(x, format!("{at}/{k}"), label)),
            Json::Array(a) => a
                .iter()
                .enumerate()
                .find_map(|(i, x)| find(x, format!("{at}/{i}"), label)),
            _ => None,
        }
    }
    let lib = library("jsx");
    let (mut s, mut r) = page("jsx", text);
    assert!(r.diagnostics.is_empty(), "{:#?}", r.diagnostics);
    assert!(r.errors.is_empty(), "{:#?}", r.errors);
    let mut events = Vec::new();
    for l in labels {
        let at = find(&r.root, String::new(), l).unwrap_or_else(|| panic!("no {l}: {}", r.root));
        let d = s
            .dispatch(&lib, &StdHost::default(), Some(&at), None, l)
            .unwrap();
        events.extend(
            serde_json::to_value(&d).unwrap()["events"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
        );
        r = s.finish(&lib, &StdHost::default());
    }
    let state: serde_json::Map<String, Json> = s
        .state()
        .iter()
        .map(|(k, v)| (k.clone(), v.to_plain_json()))
        .collect();
    json!({"state": state, "events": events})
}

#[test]
fn handlers() {
    let page = r#"{@body const [n, setN] = useState(1)}
{@body const [last, setLast] = useState(null)}
{@body const [items, setItems] = useState([{id: 1, on: false}, {id: 2, on: false}])}
{@body const double = n * 2}
<button onClick={() => setN(n + 1)}>Add</button>
<button onClick={() => { setN(n + 1); setLast(n); }}>Both</button>
<button onClick={() => { setN(n + 1); setN(n + 1); setLast(double) }}>Stale</button>
<button onClick={() => { setN(x => x + 1); setN(x => x + 1) }}>Twice</button>
<button onClick={() => { setN(5); setLast(n); if (n > 1) return; setN(9) }}>Stop</button>
<button onClick={reset}>Reset</button>
<button onClick={() => n > 1 && setLast("big")}>Guard</button>
<button onClick={e => { e.preventDefault(); GenUI.issueNewTurn(`n is ${n}`) }}>Ask</button>
<button onClick={() => action("openUrl", "https://a.b/" + n)}>Open</button>
{#each items as item}
  <button onClick={() => toggle(item.id)}>T{item.id}</button>
{/each}
{@body const toggle = (id) => setItems(items.map(i => i.id === id ? {...i, on: !i.on} : i))}
{@body function reset() { const zero = 0; setN(zero); setLast(null) }}
"#;
    let n = |labels: &[&str]| {
        let r = click(page, labels);
        (r["state"]["$n"].clone(), r["state"]["$last"].clone())
    };
    assert_eq!(n(&["Add", "Add"]), (json!(3), Json::Null));
    // React's rule: a handler sees the values of its render, also after it set them.
    assert_eq!(n(&["Both"]), (json!(2), json!(1)));
    assert_eq!(n(&["Stale"]), (json!(2), json!(2)));
    assert_eq!(n(&["Twice"]), (json!(3), Json::Null));
    assert_eq!(n(&["Stop"]), (json!(9), json!(1)));
    assert_eq!(n(&["Add", "Stop"]), (json!(5), json!(2)));
    assert_eq!(n(&["Add", "Both", "Reset"]), (json!(0), Json::Null));
    assert_eq!(n(&["Guard"]), (json!(1), Json::Null));
    assert_eq!(n(&["Add", "Guard"]), (json!(2), json!("big")));
    let r = click(page, &["T2", "Add", "Ask", "Open"]);
    assert_eq!(r["state"]["$items"][1]["on"], true);
    assert_eq!(r["state"]["$items"][0]["on"], false);
    let shown = r["events"].to_string();
    assert!(shown.contains("n is 2"), "{shown}");
    assert!(shown.contains("https://a.b/2"), "{shown}");
}

#[test]
fn forms() {
    let page = r#"{@body const [name, setName] = useState("")}
<form onSubmit={() => setName("sent")}>
  <input value={name} onChange={e => setName(e.target.value)} label="Name" />
  <button type="submit">Send</button>
</form>"#;
    assert_eq!(click(page, &["Send"])["state"]["$name"], "sent");
    let r = jsx(page);
    assert_eq!(
        r.root["props"]["children"][0]["props"]["children"][0]["props"]["value"],
        json!({"$binding": "$name"})
    );
    // Without `onChange` a control shows its value and cannot change it.
    let r = jsx("{@body const [n, setN] = useState(4)}<slider value={n} min={0} max={9}/>");
    assert_eq!(r.root["props"]["children"][0]["props"]["value"], 4);
}

#[test]
fn what_has_no_equivalent_is_refused() {
    let state = "{@body const [n, setN] = useState(1)}";
    for (text, about) in [
        ("<text>{new Date().getFullYear()}</text>", "`new`"),
        ("<text>{Date.now()}</text>", "not supported"),
        ("<text>{fetch(\"x\")}</text>", "not one of your functions"),
        ("<text>{\"a\".match(\"b\")}</text>", "`.match()`"),
        ("<text>{Math.random()}</text>", "Math.random"),
        ("<text>{setN(2)}</text>", "event handler"),
        ("<button onClick={setN(2)}>x</button>", "must be a function"),
        ("<button onClick={setN}>x</button>", "say what to store"),
        ("<button onClick={() => n++}>x</button>", "`+`"),
        (
            "<button onClick={() => { n = 2 }}>x</button>",
            "cannot be assigned",
        ),
        ("<button onClick={() => alert(1)}>x</button>", "alert"),
        (
            "<button onClick={() => window.open(\"x\")}>x</button>",
            "window.open",
        ),
        (
            "<button onClick={() => GenUI.explode()}>x</button>",
            "no action `explode`",
        ),
        (
            "<slider value={n} onChange={v => setN(v * 2)} min={1} max={2}/>",
            "onChange",
        ),
        (
            "<slider value={n * 2} onChange={setN} min={1} max={2}/>",
            "onChange",
        ),
        ("<title>a <badge>b</badge></title>", "text only"),
        ("<divider>a</divider>", "takes nothing"),
        ("<text {...n}>a</text>", "props"),
        ("{@body useEffect(() => {}, [])}", "useEffect"),
        ("{@body setN(2)}", "only `const`"),
        ("{@html n}", "{@html}"),
        ("{#await n}x{/await}", "{#await}"),
        ("{#each [1] as x}{@body const y = x}{/each}", "top level"),
        ("<box>a", ""),
        ("<text>{n</text>", ""),
    ] {
        if about.is_empty() {
            continue;
        }
        let r = refused(&format!("{state}<caption>ok</caption>{text}"), about);
        // Only the element concerned is lost.
        assert_eq!(
            r.root["props"]["children"],
            json!([{"type": "Caption", "props": {"text": "ok"}}]),
            "{text}"
        );
    }
}

#[test]
fn mistakes_stay_where_they_are() {
    let r = refused(
        "<col><text>a</text><text>{1 +}</text><card><text>b</text></card></col><text>c</text>",
        "`}`",
    );
    assert_eq!(
        r.root["props"]["children"],
        json!([
            {"type": "Col", "props": {"children": [
                {"type": "Text", "props": {"text": "a"}},
                {"type": "Card", "props": {"children": [{"type": "Text", "props": {"text": "b"}}]}},
            ]}},
            {"type": "Text", "props": {"text": "c"}},
        ])
    );
    // A tag left open ends where the one around it does.
    let r = refused("<row><text>a</row><text>b</text>", "not closed");
    assert_eq!(r.root["props"]["children"].as_array().unwrap().len(), 2);
    let r = refused(
        "{#if true}<row><text>a{/if}<text>b</text></div>",
        "not closed",
    );
    assert_eq!(r.root["props"]["children"].as_array().unwrap().len(), 2);
    let r = refused(
        "<text color={a b} size=\"lg\">x</text><text>y</text>",
        "`b`",
    );
    assert_eq!(r.root["props"]["children"].as_array().unwrap().len(), 1);

    // The library's own checks say what they always do.
    let r = page("jsx", "<text>a</text><blink>b</blink>").1;
    assert_eq!(r.errors[0].code, "unknown-component");
    let r = page("jsx", "<text size=\"huge\">a</text>").1;
    assert_eq!(r.errors[0].code, "type-mismatch");
    let r = page("jsx", "<text className=\"x\">a</text>").1;
    assert_eq!(r.diagnostics[0].code, "unknown-prop");
    assert_eq!(r.diagnostics[0].severity, "warning");
    let r = page("jsx", "<badge onClick={() => {}}>a</badge>").1;
    assert_eq!(r.diagnostics[0].severity, "error");
    let r = page("jsx", "<text>{missing}</text>").1;
    assert_eq!(r.unresolved, ["missing"]);
    let r = page("jsx", "<text>{(5).join()}</text>").1;
    assert_eq!(r.errors[0].code, "runtime-error");
    // A name in the reply cannot take the page's place, or a state's.
    let r = jsx("{@body const root = 1; const $a = 2}<text>{root + $a}</text>");
    assert_eq!(r.root["props"]["children"][0]["props"]["text"], "3");
}

#[test]
fn a_repair_asks_for_the_whole_page() {
    let lib = library("jsx");
    let p = genui_lang::repair_prompt("<text>{fetch(1)}</text>", &lib, &StdHost::default());
    let p = p.unwrap();
    assert!(p.contains("fetch") && p.contains("whole reply"), "{p}");
    assert!(!p.contains("OpenUI"), "{p}");
    assert!(genui_lang::repair_prompt(SEATS, &lib, &StdHost::default()).is_none());
}

/// Every prefix renders, quietly: what is not finished is no problem yet. The page so far
/// stays on the screen.
#[test]
fn streaming() {
    let lib = library("jsx");
    let host = StdHost::default();
    let text = format!(
        "# Seats\n{SEATS}\n<button onClick={{() => later(1)}}>Go</button>{{#each [1, 2] as x}}<text>{{x}}</text>{{/each}}\n{{@body const later = x => setSeats(x)}}"
    );
    let mut seen = 0;
    for (i, _) in text.char_indices() {
        let mut s = Stream::new();
        s.push(&text[..i]);
        let r = s.render(&lib, &host);
        assert!(r.errors.is_empty(), "{:?}\n{}", r.errors, &text[..i]);
        assert!(
            r.diagnostics.is_empty(),
            "{:?}\n{}",
            r.diagnostics,
            &text[..i]
        );
        let n = r.root["props"]["children"].as_array().map_or(0, Vec::len);
        assert!(n >= seen, "{} lost a block at {i}", r.root);
        seen = n;
    }
    assert_eq!(seen, 5);
    // Inside an open box, finished elements show already.
    let mut s = Stream::new();
    s.push("<box><text>one</text><text>tw");
    let r = s.render(&lib, &host);
    assert!(r.incomplete);
    assert_eq!(
        r.root["props"]["children"][0]["props"]["children"][1]["props"]["text"],
        "tw"
    );
    let r = s.finish(&lib, &host);
    assert!(r.incomplete);
    // A number still being written is not shown.
    let mut s = Stream::new();
    s.push("<text>{n}</text>{@body const n = 2");
    let r = s.render(&lib, &host);
    assert_eq!(r.unresolved, ["n"]);
    // In pieces or at once, the page is the same.
    let mut s = Stream::new();
    for c in text.chars() {
        s.push(c.encode_utf8(&mut [0; 4]));
        s.render(&lib, &host);
    }
    let a = s.finish(&lib, &host);
    assert_eq!(a.root, page("jsx", &text).1.root);
}

/// Everything the prompt shows works: its samples, put on one page, render without a word.
#[test]
fn the_prompt_teaches_what_works() {
    let mut spec: Json = serde_json::from_str(SPEC).unwrap();
    spec["format"] = json!("jsx");
    let p = genui_lang::system_prompt(&spec, &Json::Null).unwrap();
    for (n, s) in [
        ("syntax", "{@body const price = 29}"),
        ("syntax", "{@body const total = seats => seats * price}"),
        ("syntax", "<Text>Total: ${total(8).toFixed(2)}</Text>"),
        ("state", "{@body const [seats, setSeats] = useState(8)}"),
        ("state", "value={seats} onChange={setSeats}"),
        ("state", "onClick={() => setSeats(seats + 1)}"),
        (
            "state",
            "setItems(items.map(x => x.id === id ? {...x, done: !x.done} : x))",
        ),
        ("tags", "front={<Text>Hi</Text>}"),
        (
            "tags",
            "<RadioGroup value={string} onChange={setter} options=",
        ),
        ("tags", "<Pressable onClick?={handler}"),
        ("actions", "GenUI.issueNewTurn(message)"),
    ] {
        assert!(p.contains(s), "{n}: {s}");
    }
    // No OpenUI Lang in it.
    for bad in [
        "ActionExpression",
        "$binding",
        "@ToAssistant",
        "openui",
        "@Each",
        "root =",
    ] {
        assert!(!p.contains(bad), "{bad} in\n{p}");
    }
    jsx(r#"{@body const price = 29}
{@body const total = seats => seats * price}
{@body const [seats, setSeats] = useState(8)}
{@body const [items, setItems] = useState([{id: 1, done: false}])}
<Slider value={seats} onChange={setSeats} min={1} max={9}/>
<Text>Total: ${total(8).toFixed(2)} {"{"}</Text>
<Button onClick={() => setSeats(seats + 1)}>More</Button>
<Button onClick={() => flip(1)}>Flip</Button>
<Button onClick={() => GenUI.issueNewTurn("Go")}>Go</Button>
<Flashcard front={<Text>Hi</Text>} back={<><Text>a</Text><Text>b</Text></>}/>
{@body const flip = id => setItems(items.map(x => x.id === id ? {...x, done: !x.done} : x))}"#);

    spec["actions"] =
        json!({"Save": {"signature": "Save(name: string)", "description": "Keeps it."}});
    let options =
        json!({"builtinActions": ["OpenUrl"], "bindings": false, "additionalRules": ["Be brief."]});
    let p = genui_lang::system_prompt(&spec, &options).unwrap();
    assert!(p.contains("- `GenUI.Save(name: string)`: Keeps it."));
    assert!(p.ends_with("- Be brief.") && !p.contains("issueNewTurn") && !p.contains("## State"));
    // Tools have no form here, so asking for them is an error.
    let e = genui_lang::system_prompt(&spec, &json!({"tools": ["find"]})).unwrap_err();
    assert!(e.to_string().contains("tools"), "{e}");
    let e = genui_lang::system_prompt(&spec, &json!({"fence": "ui"})).unwrap_err();
    assert!(e.to_string().contains("fence"), "{e}");
    spec["format"] = json!("html");
    assert!(genui_lang::system_prompt(&spec, &Json::Null).is_err());
    assert!(Library::from_value(&spec).is_err());
}
