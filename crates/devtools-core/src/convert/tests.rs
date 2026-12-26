use std::fmt::Write as _;

use super::*;

use Format::{Json, Toml, Yaml};

const FORMATS: [Format; 3] = [Yaml, Json, Toml];

const FIXTURE: &str = r#"{
  "title": "Example",
  "enabled": true,
  "ratio": 0.75,
  "ports": [8001, 8002],
  "owner": { "name": "Tom", "tags": ["a", "b"] },
  "database": {
    "server": "192.168.1.1",
    "limits": { "max": 5000, "nested": { "deep": "yes" } }
  },
  "servers": [
    { "name": "alpha", "ip": "10.0.0.1", "roles": ["web"] },
    { "name": "beta", "ip": "10.0.0.2", "roles": ["db", "cache"] }
  ],
  "matrix": [[1, 2], [3, 4]]
}"#;

fn options(from: impl Into<Option<Format>>, to: Format) -> Options {
    Options { from: from.into(), to, style: Style::Two, document: None }
}

struct Converted {
    text: String,
    warnings: Vec<String>,
    notes: Vec<String>,
}

fn converted(input: &str, options: &Options) -> Converted {
    match convert(input, options).outcome {
        Outcome::Converted { text, warnings, notes } => Converted { text, warnings, notes },
        other => panic!("{input:?} gave {other:?}"),
    }
}

fn ok(input: &str, from: impl Into<Option<Format>>, to: Format) -> Converted {
    converted(input, &options(from, to))
}

fn text(input: &str, from: Format, to: Format) -> String {
    ok(input, from, to).text
}

/// The result as JSON on one line.
fn min(input: &str, from: Format) -> String {
    let options = Options { style: Style::Minified, ..options(from, Json) };
    converted(input, &options).text
}

fn errors(input: &str, from: impl Into<Option<Format>>, to: Format) -> Vec<ToolError> {
    match convert(input, &options(from, to)).outcome {
        Outcome::Failed(errors) => errors,
        other => panic!("{input:?} gave {other:?}"),
    }
}

fn error(input: &str, from: impl Into<Option<Format>>, to: Format) -> ToolError {
    let mut errors = errors(input, from, to);
    assert_eq!(errors.len(), 1, "{errors:?}");
    errors.remove(0)
}

fn at(error: &ToolError) -> (usize, usize) {
    let position = error.position.unwrap_or_else(|| panic!("{error:?} has no position"));
    (position.line, position.column)
}

fn mentions(lines: &[String], text: &str) -> bool {
    lines.iter().any(|line| line.contains(text))
}

// -------------------------------------------------------------- Round trips

#[test]
fn round_trips_keep_the_data() {
    let expected: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
    for from in FORMATS {
        let source = if from == Json { FIXTURE.to_owned() } else { text(FIXTURE, Json, from) };
        for to in FORMATS.into_iter().filter(|to| *to != from) {
            let there = text(&source, from, to);
            let back = text(&there, to, from);
            let json = if from == Json { back } else { text(&back, from, Json) };
            let data: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(data, expected, "{from:?} to {to:?}\n{there}");
        }
    }
}

#[test]
fn writes_tables_as_people_do() {
    assert_eq!(
        text(FIXTURE, Json, Toml),
        r#"title = "Example"
enabled = true
ratio = 0.75
ports = [ 8001, 8002 ]
matrix = [ [ 1, 2 ], [ 3, 4 ] ]

[owner]
name = "Tom"
tags = [ "a", "b" ]

[database]
server = "192.168.1.1"

[database.limits]
max = 5000

[database.limits.nested]
deep = "yes"

[[servers]]
name = "alpha"
ip = "10.0.0.1"
roles = [ "web" ]

[[servers]]
name = "beta"
ip = "10.0.0.2"
roles = [ "db", "cache" ]
"#
    );
    assert_eq!(text(r#"{"a":{"b":{"c":1}},"e":{}}"#, Json, Toml), "[a.b]\nc = 1\n\n[e]\n");
}

#[test]
fn writes_yaml_as_people_do() {
    assert_eq!(
        text(FIXTURE, Json, Yaml),
        r#"title: Example
enabled: true
ratio: 0.75
ports:
  - 8001
  - 8002
owner:
  name: Tom
  tags:
    - a
    - b
database:
  server: 192.168.1.1
  limits:
    max: 5000
    nested:
      deep: "yes"
servers:
  - name: alpha
    ip: 10.0.0.1
    roles:
      - web
  - name: beta
    ip: 10.0.0.2
    roles:
      - db
      - cache
matrix:
  - - 1
    - 2
  - - 3
    - 4
"#
    );
    let four = Options { style: Style::Four, ..options(Json, Yaml) };
    assert_eq!(
        converted(r#"{"a":{"b":[1,{"c":2,"d":3}]},"e":[],"f":{}}"#, &four).text,
        "a:\n    b:\n        - 1\n        - c: 2\n          d: 3\ne: []\nf: {}\n"
    );
    assert_eq!(text("[]", Json, Yaml), "[]\n");
    assert_eq!(text("null", Json, Yaml), "null\n");
}

#[test]
fn reads_inline_tables_and_arrays_of_tables() {
    let input =
        "point = { x = 1, y = 2 }\n[[fruit]]\nname = \"apple\"\n[[fruit]]\nname = \"pear\"\n";
    assert_eq!(
        min(input, Toml),
        r#"{"point":{"x":1,"y":2},"fruit":[{"name":"apple"},{"name":"pear"}]}"#
    );
}

#[test]
fn numbers_keep_their_digits() {
    assert_eq!(text("f = 1.0\ni = 1\n", Toml, Yaml), "f: 1.0\ni: 1\n");
    assert_eq!(text("f: 1.0\ni: 1\n", Yaml, Toml), "f = 1.0\ni = 1\n");
    assert_eq!(
        min("a: 1.50\nb: -0\nc: .5\nd: 0xff\ne: 0o17\n", Yaml),
        r#"{"a":1.50,"b":0,"c":0.5,"d":255,"e":15}"#
    );
    assert_eq!(
        min("a = 1_000\nb = 0xff\nc = 0b11\nd = 1e5\n", Toml),
        r#"{"a":1000,"b":255,"c":3,"d":1e5}"#
    );
    // YAML 1.1 readers take 1e5 as text.
    assert_eq!(text("[1e5, 1.5E-7, 2e+3]", Json, Yaml), "- 1.0e+5\n- 1.5e-7\n- 2.0e+3\n");
    assert_eq!(text(r#"{"a":1e5}"#, Json, Toml), "a = 1e5\n");
}

// --------------------------------------------------------------------- YAML

#[test]
fn the_norway_problem_stays_text() {
    let result = ok("country: no\nflag: on\nreal: false\n", Yaml, Json);
    assert_eq!(
        min("country: no\nflag: on\nreal: false\n", Yaml),
        r#"{"country":"no","flag":"on","real":false}"#
    );
    assert!(mentions(&result.notes, "no (line 1), on (line 2)"), "{:?}", result.notes);
    assert_eq!(
        text(r#"{"country": "no", "mode": "0755", "port": "22:22"}"#, Json, Yaml),
        "country: \"no\"\nmode: \"0755\"\nport: \"22:22\"\n"
    );
}

#[test]
fn notes_octal_and_base_60_numbers() {
    let input = "mode: 0755\nport: 22:22\n";
    assert_eq!(min(input, Yaml), r#"{"mode":755,"port":"22:22"}"#);
    let notes = ok(input, Yaml, Json).notes;
    assert!(mentions(&notes, "0755 (line 1)"), "{notes:?}");
    assert!(mentions(&notes, "22:22 (line 2)"), "{notes:?}");
    // Quoted text and times that are not numbers are nobody's problem.
    assert!(ok("a: \"no\"\nb: 1:99\nc: '0755'\n", Yaml, Json).notes.is_empty());
}

#[test]
fn respects_a_yaml_1_1_directive() {
    let input = "%YAML 1.1\n---\n[no, y, 0755, 22:22, 0b11, 1_000, -0x1F, 1:30.5, 08, plain]\n";
    assert_eq!(min(input, Yaml), r#"[false,true,493,1342,3,1000,-31,90.5,8,"plain"]"#);
    assert!(mentions(&ok(input, Yaml, Json).notes, "%YAML 1.1"));
    // Only for the document that says so.
    assert_eq!(min("%YAML 1.1\n---\nno\n...\n---\nno\n", Yaml), r#"[false,"no"]"#);
}

const MULTI: &str = "a: 1\n---\nb: 2\n---\n- x\n";

#[test]
fn a_stream_becomes_an_array_or_one_document() {
    let whole = convert(MULTI, &options(Yaml, Json));
    assert_eq!(whole.documents, 3);
    assert_eq!(min(MULTI, Yaml), r#"[{"a":1},{"b":2},["x"]]"#);
    assert!(mentions(&ok(MULTI, Yaml, Json).notes, "3 YAML documents"));

    let second = Options { document: Some(1), ..options(Yaml, Toml) };
    assert_eq!(converted(MULTI, &second).text, "b = 2\n");
    assert!(error(MULTI, Yaml, Toml).message.contains("3 documents"));
    let missing = Options { document: Some(9), style: Style::Minified, ..options(Yaml, Json) };
    assert_eq!(converted(MULTI, &missing).text, r#"[{"a":1},{"b":2},["x"]]"#);
}

#[test]
fn resolves_aliases_and_merge_keys() {
    let input = "base: &b {x: 1}\ncopy: *b\nm:\n  <<: *b\n  y: 2\n";
    assert_eq!(min(input, Yaml), r#"{"base":{"x":1},"copy":{"x":1},"m":{"x":1,"y":2}}"#);
    let notes = ok(input, Yaml, Json).notes;
    assert!(mentions(&notes, "2 aliases are written out"), "{notes:?}");
    assert!(mentions(&notes, "1 merge key"), "{notes:?}");

    // Written keys win wherever they are, and earlier maps win in a list.
    let input = "a: &a {x: 1, y: 1}\nb: &b {y: 2, z: 2}\nm: {x: 0, <<: [*a, *b], z: 9}\n";
    assert!(min(input, Yaml).ends_with(r#""m":{"x":0,"y":1,"z":9}}"#), "{}", min(input, Yaml));
    // Quoted, it is a key like any other.
    assert_eq!(min("\"<<\": {a: 1}\n", Yaml), r#"{"<<":{"a":1}}"#);
    assert_eq!(at(&error("a: 1\n<<: 2\n", Yaml, Json)), (2, 5));
}

#[test]
fn an_alias_bomb_is_refused() {
    let mut input = String::from("a0: &a0 [x,x,x,x,x,x,x,x,x]\n");
    for i in 1..12 {
        let alias = format!("*a{}", i - 1);
        writeln!(input, "a{i}: &a{i} [{}]", [alias.as_str(); 9].join(",")).unwrap();
    }
    assert!(error(&input, Yaml, Json).message.contains("aliases"));
    assert!(error("a: &a [*a]\n", Yaml, Json).message.contains("never ends"));
    // Many references to something small are normal.
    let mut input = String::from("base: &b {x: 1}\nall:\n");
    input.push_str(&"  - *b\n".repeat(5000));
    assert_eq!(min(&input, Yaml).matches(r#"{"x":1}"#).count(), 5001);
}

#[test]
fn a_custom_tag_is_an_error_with_a_position() {
    let errors = errors("key: !Ref Foo\nbin: !!binary aGk=\n", Yaml, Json);
    assert_eq!(errors.iter().map(at).collect::<Vec<_>>(), [(1, 6), (2, 6)]);
    assert!(errors[0].message.contains("!Ref"), "{errors:?}");
    assert!(errors[1].message.contains("!!binary"), "{errors:?}");
    assert_eq!(at(&error("a: !Sub [x]\n", Yaml, Json)), (1, 4));
}

#[test]
fn core_tags_choose_the_type() {
    let input =
        "[!!str 1, !!int \"2\", !!float 3, !!bool \"true\", !!null \"\", ! 5, !!seq [], !!map {}]";
    assert_eq!(min(input, Yaml), r#"["1",2,3.0,true,null,"5",[],{}]"#);
    assert!(error("!!int abc", Yaml, Json).message.contains("!!int"));
}

#[test]
fn a_duplicate_key_is_an_error() {
    let duplicate = error("a: 1\nb: 2\na: 3\n", Yaml, Json);
    assert_eq!(at(&duplicate), (3, 1));
    assert!(duplicate.message.contains("\"a\""));
    // 1 and "1" are the same key anywhere but in YAML.
    assert_eq!(at(&error("1: a\n\"1\": b\n", Yaml, Json)), (2, 1));
    // The file is as wrong when it stays YAML.
    assert_eq!(at(&error("a: 1\na: 3\n", Yaml, Yaml)), (2, 1));
}

#[test]
fn keys_become_text() {
    assert_eq!(
        min("1: a\ntrue: b\nnull: c\n1.50: d\n", Yaml),
        r#"{"1":"a","true":"b","":"c","1.50":"d"}"#
    );
    assert_eq!(at(&error("? [a, b]\n: 1\n", Yaml, Json)), (1, 3));
}

#[test]
fn notes_dropped_comments() {
    let dropped = "Comments are not carried over";
    assert!(mentions(&ok("# top\na: 1\n", Yaml, Json).notes, dropped));
    assert!(mentions(&ok("a: 1 # why\n", Yaml, Json).notes, dropped));
    assert!(mentions(&ok("# top\na = 1\n", Toml, Json).notes, dropped));
    assert!(!mentions(&ok("a: \"#fff\"\n", Yaml, Json).notes, dropped));
}

#[test]
fn multi_line_text_is_a_block_when_that_is_safe() {
    let yaml = |json: &str| text(json, Json, Yaml);
    assert_eq!(yaml(r#"{"a":"x\ny\n"}"#), "a: |\n  x\n  y\n");
    assert_eq!(yaml(r#"{"a":"x\n\n  y"}"#), "a: |-\n  x\n\n    y\n");
    assert_eq!(yaml(r#"["x\ny"]"#), "- |-\n  x\n  y\n");
    assert_eq!(yaml(r#""x\ny""#), "|-\n  x\n  y\n");
    for quoted in [r#""\nx\ny""#, r#"" x\ny""#, r#""x\ny\n\n""#, r#""x \r\ny""#, r#""x\n\ty""#] {
        assert_eq!(yaml(quoted), format!("{quoted}\n"));
    }
}

// --------------------------------------------------------------------- TOML

#[test]
fn a_large_integer_stays_exact_with_a_warning() {
    let result = ok("id = 12345678901234567890\nsmall = 9007199254740992\n", Toml, Json);
    assert_eq!(result.text, "{\n  \"id\": 12345678901234567890,\n  \"small\": 9007199254740992\n}");
    assert_eq!(result.warnings.len(), 1);
    assert!(
        result.warnings[0].contains("1 integer: .id = 12345678901234567890"),
        "{:?}",
        result.warnings
    );
    // 2^60 is exact as a double, although JavaScript prints it differently.
    assert!(ok("n = 1152921504606846976\n", Toml, Json).warnings.is_empty());

    let result = ok(r#"{"n": 123456789012345678901234567890}"#, Json, Toml);
    assert_eq!(result.text, "n = 123456789012345678901234567890\n");
    assert!(mentions(&result.warnings, "64 bits"));
    assert_eq!(text(r#"{"id": 12345678901234567890}"#, Json, Yaml), "id: 12345678901234567890\n");
}

#[test]
fn dates_become_text() {
    let input = "d = 1979-05-27\nt = 1979-05-27T00:32:00-07:00\n";
    assert_eq!(min(input, Toml), r#"{"d":"1979-05-27","t":"1979-05-27T00:32:00-07:00"}"#);
    assert!(mentions(&ok(input, Toml, Json).notes, "2 dates are written as text"));
    // Quoted, or a YAML 1.1 reader would make it a date again.
    assert_eq!(text("d = 1979-05-27\n", Toml, Yaml), "d: \"1979-05-27\"\n");
}

#[test]
fn null_is_refused_with_its_path() {
    let input = "{\n  \"server\": {\n    \"host\": null,\n    \"ports\": [1, null]\n  }\n}";
    let errors = errors(input, Json, Toml);
    assert_eq!(errors.iter().map(at).collect::<Vec<_>>(), [(3, 5), (4, 18)]);
    assert!(errors[0].message.starts_with(".server.host is null"));
    assert!(errors[1].message.starts_with(".server.ports[1] is null"));

    let missing = error("a:\n  b:\n", Yaml, Toml);
    assert_eq!(at(&missing), (2, 3));
    assert!(missing.message.starts_with(".a.b is null"));
}

#[test]
fn only_a_table_can_be_a_toml_file() {
    assert!(error("[1, 2]", Json, Toml).message.contains("a list"));
    assert!(error("hello", Yaml, Toml).message.contains("text"));
    assert_eq!(text("{}", Json, Toml), "");
}

#[test]
fn toml_keys_and_mixed_arrays() {
    assert_eq!(text(r#"{"m": [1, "a", {"x": 1}]}"#, Json, Toml), "m = [ 1, \"a\", { x = 1 } ]\n");
    assert_eq!(
        text(r#"{"a.b": 1, "": 2, "é\"": {"c d": 3}}"#, Json, Toml),
        "\"a.b\" = 1\n\"\" = 2\n\n[\"é\\\"\"]\n\"c d\" = 3\n"
    );
}

// --------------------------------------------------------------------- JSON

#[test]
fn json_has_every_indentation() {
    let input = "a: [1, {b: 2}]\n";
    for (style, expected) in [
        (
            Style::Four,
            "{\n    \"a\": [\n        1,\n        {\n            \"b\": 2\n        }\n    ]\n}",
        ),
        (Style::Tab, "{\n\t\"a\": [\n\t\t1,\n\t\t{\n\t\t\t\"b\": 2\n\t\t}\n\t]\n}"),
        (Style::Minified, r#"{"a":[1,{"b":2}]}"#),
    ] {
        assert_eq!(converted(input, &Options { style, ..options(Yaml, Json) }).text, expected);
    }
}

#[test]
fn json_may_have_comments() {
    let result = ok("{\n  // port\n  \"a\": 1,\n}", None, Yaml);
    assert_eq!(result.text, "a: 1\n");
    assert!(mentions(&result.notes, "JSON with comments"));
}

#[test]
fn json_warns_about_duplicate_keys_and_values_it_cannot_hold() {
    let result = ok("{\"a\": 1,\n \"a\": 2}", Json, Yaml);
    assert_eq!(result.text, "a: 2\n");
    assert!(mentions(&result.warnings, "\"a\" (line 2)"), "{:?}", result.warnings);

    let result = ok("a = nan\nb = -inf\n", Toml, Json);
    assert_eq!(result.text, "{\n  \"a\": null,\n  \"b\": null\n}");
    assert!(mentions(&result.warnings, "2 values are written as null: .a"));
    assert_eq!(text("[.nan, .inf, -.inf]", Yaml, Json), "[\n  null,\n  null,\n  null\n]");
    assert_eq!(text("a = nan\nb = -inf\n", Toml, Yaml), "a: .nan\nb: -.inf\n");
    assert_eq!(text("a: .NaN\nb: +.inf\n", Yaml, Toml), "a = nan\nb = inf\n");
}

// ------------------------------------------------------------------- Errors

#[test]
fn errors_have_positions() {
    assert_eq!(at(&error("{\n  \"a\": 1,\n  \"b\": \n}", Json, Yaml)), (4, 1));
    let toml = error("a = 1\nb = \n", Toml, Json);
    assert_eq!(at(&toml), (2, 5));
    assert!(toml.hint.is_some());
    let tab = error("a:\n\tb: 1\n", Yaml, Json);
    assert_eq!(at(&tab).0, 2);
    assert!(tab.hint.unwrap().contains("spaces"), "{tab:?}");
    // \r\n is one line ending, and é is one character.
    assert_eq!(at(&error("a: 1\r\né: 2\r\né: 3\r\n", Yaml, Json)), (3, 1));
    assert_eq!(at(&error("é: !x 1\n", Yaml, Json)), (1, 4));
}

#[test]
fn yaml_errors_are_in_plain_words() {
    for (input, message, position) in [
        ("  a: 1\n b: 2\n", "This does not belong to the value above it", (2, 2)),
        ("- a\nb: 1\n", "Expected another list item, after a dash", (2, 1)),
        ("{\"a\": 1 \"b\": 2}", "Expected a comma or a closing }", (1, 12)),
        ("a: @b\n", "Text that starts with @ needs quotes", (1, 4)),
        ("a: [1\n", "Unclosed bracket '['", (1, 4)),
    ] {
        let error = error(input, Yaml, Json);
        assert_eq!((error.message.as_str(), at(&error)), (message, position), "{input:?}");
    }
}

#[test]
fn an_unknown_alias_is_an_error_for_every_target() {
    for to in FORMATS {
        let error = error("a: 1\nb: *missing\n", Yaml, to);
        assert_eq!(at(&error), (2, 4));
        assert!(error.message.contains("*missing"));
    }
    assert!(error("*!", None, Yaml).message.contains("*!"));
}

#[test]
fn deep_nesting_is_an_error_and_not_a_crash() {
    for (from, input) in [
        (Json, "[".repeat(100_000) + &"]".repeat(100_000)),
        (Yaml, "[".repeat(100_000) + &"]".repeat(100_000)),
        (Yaml, "- ".repeat(5_000) + "1"),
        (Toml, format!("a = {}{}", "[".repeat(100_000), "]".repeat(100_000))),
        (Toml, format!("[{}a]\nb = 1\n", "a.".repeat(100_000))),
    ] {
        for to in FORMATS.into_iter().filter(|to| *to != from) {
            assert!(!errors(&input, from, to).is_empty());
            assert!(!errors(&input, None, to).is_empty());
        }
    }
    // Aliases count as deep as what they stand for.
    let mut input = String::from("a0: &a0 [1]\n");
    for i in 1..300 {
        writeln!(input, "a{i}: &a{i} [*a{}]", i - 1).unwrap();
    }
    assert!(error(&input, Yaml, Json).message.contains("levels deep"));
}

#[test]
fn lists_only_the_first_of_many_problems() {
    let input = format!("[{}null]", "null,".repeat(99));
    let input = format!("{{\"a\": {input}}}");
    let errors = errors(&input, Json, Toml);
    assert_eq!(errors.len(), 21);
    assert_eq!(errors[20].message, "There are 80 more problems");
    // Finding a position takes a walk through the text. Doing that for each of
    // these would take minutes.
    let input = "a: 1\n".repeat(200_000);
    assert_eq!(self::errors(&input, Yaml, Json).len(), 21);
}

// --------------------------------------------------------------- Detection

#[test]
fn detects_the_format() {
    for (input, expected) in [
        ("a = 1", Toml),
        ("a: 1", Yaml),
        ("{}", Json),
        ("[server]\nport = 8080\n", Toml),
        ("- a\n- b\n", Yaml),
        ("[1, 2]", Json),
        ("big = 12345678901234567890\n", Toml),
        ("{a: 1}", Yaml),
        ("hello", Yaml),
        ("// c\n[1]", Json),
        ("\u{feff}{\"a\": 1}", Json),
    ] {
        let result = convert(input, &options(None, Json));
        assert_eq!(result.detected, Some(expected), "{input:?}");
        assert!(!matches!(result.outcome, Outcome::Failed(_)), "{input:?} {result:?}");
    }
}

#[test]
fn broken_input_gets_the_errors_of_what_it_looks_like() {
    for (input, expected) in [
        ("a = 1\nb = \n", Toml),
        ("[a.b]\nc = \n", Toml),
        ("# c\n\n[a.b]\nx\n", Toml),
        ("{\"a\": 1 \"b\": 2}", Json),
        ("  {\"a\"", Json),
        ("a: [1\n", Yaml),
    ] {
        let result = convert(input, &options(None, Json));
        assert_eq!(result.detected, Some(expected), "{input:?}");
        assert!(matches!(result.outcome, Outcome::Failed(_)), "{input:?} {result:?}");
    }
}

#[test]
fn the_same_format_is_not_converted() {
    for (input, format) in [("a: !x 1", Yaml), ("{\"a\": 1}", Json), ("a = 1", Toml)] {
        assert_eq!(convert(input, &options(None, format)).outcome, Outcome::SameFormat);
    }
    assert_eq!(at(&error("[x]", Json, Json)), (1, 2));
}

#[test]
fn empty_input_is_not_an_error() {
    for input in ["", "  \n", "\u{feff}\r\n"] {
        for from in [None, Some(Yaml), Some(Json), Some(Toml)] {
            let result = convert(input, &options(from, Json));
            assert_eq!(result.outcome, Outcome::Empty);
            assert_eq!(result.detected, None);
        }
    }
}

// ---------------------------------------------------------------- Generated

/// A small generator of repeatable random numbers.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }

    fn pick<'a>(&mut self, list: &[&'a str]) -> &'a str {
        list[self.below(list.len())]
    }

    fn string(&mut self) -> String {
        const PARTS: &[&str] = &[
            "a", "b", "no", "1", "0", ".", ":", ": ", " ", " #", "#", "-", "- ", "?", "\n", "\r",
            "\t", "'", "\"", "\\", "é", "😀", "\u{85}", "\u{2028}", "\u{feff}", "\u{7f}", "\0",
            "|", ">", "&", "*", "!", "%", "@", "`", "{", "}", "[", "]", ",", "=", "<<", "~", "e",
            "+", "_", "/",
        ];
        (0..self.below(6)).map(|_| self.pick(PARTS)).collect()
    }

    fn value(&mut self, depth: usize) -> serde_json::Value {
        use serde_json::Value;
        match self.below(if depth == 0 { 4 } else { 6 }) {
            0 => Value::Bool(self.below(2) == 0),
            1 => (self.below(2000) as i64 - 1000).into(),
            2 | 3 => self.string().into(),
            4 => (0..self.below(4)).map(|_| self.value(depth - 1)).collect(),
            _ => self.map(depth - 1),
        }
    }

    fn map(&mut self, depth: usize) -> serde_json::Value {
        let members = (0..self.below(4)).map(|_| (self.string(), self.value(depth)));
        serde_json::Value::Object(members.collect())
    }
}

/// Text that has gone wrong in YAML somewhere, for as long as there is YAML.
const AWKWARD: &[&str] = &[
    "",
    " ",
    "~",
    "null",
    "Null",
    "true",
    "TRUE",
    "yes",
    "No",
    "on",
    "OFF",
    "y",
    "N",
    "0",
    "-0",
    "+1",
    "0755",
    "0o17",
    "0x1F",
    "0b1",
    "1_000",
    "1.5",
    ".5",
    "5.",
    "1e5",
    "1e",
    ".",
    "..",
    "...",
    "---",
    "--- a",
    "...b",
    ".inf",
    "-.INF",
    ".nan",
    "22:22",
    "1:30:00.5",
    "2001-01-01",
    "2001-1-1 1:2:3",
    "2001-12-14t21:59:43.10-05:00",
    "-",
    "- a",
    "-a",
    "?",
    "? a",
    "?a",
    ":",
    ":a",
    "a:",
    "a: b",
    "a:b",
    "#a",
    "a #b",
    "a#b",
    "a ",
    " a",
    "&a",
    "*a",
    "!a",
    "!!str a",
    "|",
    ">",
    "%a",
    "@a",
    "`a",
    "'a'",
    "\"a\"",
    "it's",
    "say \"hi\"",
    "it's \"x\"",
    "[a]",
    "{a}",
    "a, b",
    ",a",
    "=",
    "<<",
    "\\n",
    "\\",
    "a\nb",
    "a\nb\n",
    "a\n\nb",
    "\na",
    "a\n",
    "a\n\n",
    "\n",
    "\n\n",
    " a\nb",
    "a\n b",
    "a \nb",
    "a\nb ",
    "\ta",
    "a\tb",
    "a\n\tb",
    "a\r\nb",
    "\r",
    "\u{85}",
    "\u{2028}",
    "\u{feff}a",
    "\0",
    "\u{7f}",
    "\u{a0}",
    "#a\nb",
    "a\n#b",
    "a: b\nc: d",
    "---\na",
    "a\n---\nb",
    "a\n...\nb",
    "\u{fffe}",
    "\u{e000}",
    "😀",
];

/// To another format and back, by way of JSON.
fn round_trip(value: &serde_json::Value, by: Format) {
    let input = value.to_string();
    let there = text(&input, Json, by);
    if there.is_empty() {
        // A TOML file without content is an empty table.
        assert_eq!((by, input.as_str()), (Toml, "{}"));
        return;
    }
    let back = min(&there, by);
    let same: serde_json::Value = serde_json::from_str(&back).unwrap();
    assert_eq!(&same, value, "by way of {by:?}:\n{there}");
}

#[test]
fn awkward_text_survives_as_a_value_and_as_a_key() {
    for text in AWKWARD {
        for by in [Yaml, Toml] {
            round_trip(&serde_json::json!({ "a": text, "b": [text, { "c": text }] }), by);
            round_trip(&serde_json::json!({ *text: 1, "t": { *text: { "x": [text] } } }), by);
        }
        round_trip(&serde_json::json!(text), Yaml);
        round_trip(&serde_json::json!([[text, text], text]), Yaml);
    }
    let long = "k: ".repeat(1000);
    round_trip(&serde_json::json!({ long.as_str(): { long.as_str(): [1], "b": 2 }, "c": 3 }), Yaml);
}

/// What YAML 1.1 readers would take for something else has quotes.
#[test]
fn text_reads_the_same_in_yaml_1_1() {
    for text in AWKWARD {
        let yaml = self::text(&serde_json::json!([text]).to_string(), Json, Yaml);
        let back = min(&format!("%YAML 1.1\n---\n{yaml}"), Yaml);
        assert_eq!(back, serde_json::json!([text]).to_string(), "{yaml}");
    }
}

#[test]
fn generated_documents_survive() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..3000 {
        let map = random.map(4);
        round_trip(&map, Yaml);
        round_trip(&map, Toml);
        round_trip(&random.value(4), Yaml);
    }
}

/// Nothing here may panic, and an error always says something.
#[test]
fn any_text_gives_an_answer() {
    let mut random = Random(42);
    for _ in 0..20_000 {
        let input: String = (0..4).map(|_| random.string()).collect();
        for from in [None, Some(Yaml), Some(Json), Some(Toml)] {
            for to in FORMATS {
                if let Outcome::Failed(errors) = convert(&input, &options(from, to)).outcome {
                    assert!(!errors.is_empty(), "{input:?}");
                }
            }
        }
    }
}

// ------------------------------------------------------- Found in the review

#[test]
fn says_so_when_a_leading_zero_is_lost() {
    for number in ["08901", "0123456789", "000189", "-09"] {
        let result = ok(&format!("zip: {number}"), Yaml, Json);
        assert!(mentions(&result.notes, number), "{number}: {:?}", result.notes);
        assert!(!mentions(&result.notes, "octal"), "{number}: {:?}", result.notes);
    }
    assert!(mentions(&ok("mode: 0755", Yaml, Json).notes, "octal"));
    assert!(ok("a: 0\nb: 10\nc: -0\nd: 0.5\ne: \"08\"", Yaml, Json).notes.is_empty());
}

#[test]
fn dates_keep_the_digits_they_were_written_with() {
    for (date, expected) in [
        ("1979-05-27T07:32:00.500Z", "1979-05-27T07:32:00.500Z"),
        ("1979-05-27 07:32:00.000-07:00", "1979-05-27T07:32:00.000-07:00"),
        ("1979-05-27t07:32:00z", "1979-05-27T07:32:00Z"),
        ("07:32:00.000", "07:32:00.000"),
        ("00:32:00.999999999999", "00:32:00.999999999999"),
        ("1979-05-27", "1979-05-27"),
    ] {
        let json = min(&format!("\"é\" = [ {date} ] # now"), Toml);
        assert_eq!(json, format!("{{\"é\":[\"{expected}\"]}}"));
    }
}

#[test]
fn json_that_is_only_valid_as_yaml_gets_a_warning() {
    for (input, column) in [(r#"{"a":1 "b":2}"#, 8), (r#"{"a": tru}"#, 10), ("[1 2, 3]", 4)] {
        let to = if input.starts_with('[') { Json } else { Toml };
        let result = ok(input, None, to);
        let place = format!("line 1, column {column}");
        assert!(mentions(&result.warnings, "not valid JSON"), "{input}: {:?}", result.warnings);
        assert!(mentions(&result.warnings, &place), "{input}: {:?}", result.warnings);
        assert!(ok(input, Yaml, to).warnings.is_empty());
    }
    assert!(ok("a: [1 2]", None, Json).warnings.is_empty());
}

#[test]
fn long_base_60_text_is_quoted() {
    let digits = "1".repeat(45);
    let yaml = text(&format!("{{\"q\":\"{digits}:10\"}}"), Json, Yaml);
    assert_eq!(yaml, format!("q: \"{digits}:10\"\n"));
}

#[test]
fn notices_comments_after_values_in_toml() {
    for input in ["a = 1 # note", "a = [ # note\n 1 ]", "[t] # note", "a = '\\' # note"] {
        assert!(mentions(&ok(input, Toml, Json).notes, "Comments"), "{input}");
    }
    for input in [
        "a = '# no'",
        "a = \"\\\" # no\"",
        "a = \"\"\"\n# no \"quotes\" # no\n\"\"\"",
        "a = \"\"\"x\"\"\"\"\"\nb = '#'",
        "a = '''\n# no \\'''",
        "\"#a\" = \"\"",
    ] {
        assert!(ok(input, Toml, Json).notes.is_empty(), "{input}");
    }
}

#[test]
fn nothing_but_comments_is_empty() {
    for to in [Json, Toml] {
        assert_eq!(convert("# only\n\n# this\n", &options(None, to)).outcome, Outcome::Empty);
    }
}

#[test]
fn a_lone_exclamation_mark_on_a_collection_changes_nothing() {
    assert_eq!(min("a: ! [x]\nb: ! {c: 1}\nd: ! 1", Yaml), r#"{"a":["x"],"b":{"c":1},"d":"1"}"#);
}
