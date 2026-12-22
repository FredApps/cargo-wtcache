//! Spec section 3: TOML basic-string escaping.
//!
//! Expected public API (`cargo_wtcache::toml`):
//!
//! ```ignore
//! pub fn basic_string(s: &str) -> String; // the TOML basic string, surrounding quotes included
//! ```
//!
//! Expected values follow the TOML 1.0 basic-string rules: `"` and `\` must be escaped;
//! control chars U+0000..=U+0008, U+000A..=U+001F and U+007F must be escaped, either with a
//! short escape (`\b \t \n \f \r`) or `\uXXXX`; tab may stay literal; everything else may stay
//! literal or use `\uXXXX` / `\UXXXXXXXX`. Where TOML allows several spellings the test accepts
//! each of them. Every expected spelling below was checked to parse back to the input with
//! Python's `tomllib` (`tomllib.loads("k = " + expected)["k"] == input`), and the raw-control-char
//! spellings were checked to be rejected by it.

use cargo_wtcache::toml::basic_string;

fn assert_one_of(input: &str, allowed: &[&str]) {
    let got = basic_string(input);
    assert!(
        allowed.contains(&got.as_str()),
        "basic_string({input:?}) = {got:?}, expected one of {allowed:?}"
    );
}

#[test]
fn plain_unix_path() {
    assert_eq!(basic_string("/home/user/target"), r#""/home/user/target""#);
}

#[test]
fn empty_string() {
    assert_eq!(basic_string(""), r#""""#);
}

#[test]
fn backslashes_are_escaped() {
    assert_eq!(
        basic_string(r"C:\Users\me\cache"),
        r#""C:\\Users\\me\\cache""#
    );
}

#[test]
fn double_quotes_are_escaped() {
    assert_eq!(
        basic_string(r#"/tmp/a "quoted" dir"#),
        r#""/tmp/a \"quoted\" dir""#
    );
}

#[test]
fn spaces_and_single_quotes_stay_literal() {
    assert_eq!(basic_string("/tmp/it's here"), r#""/tmp/it's here""#);
}

#[test]
fn windows_path_with_everything_mixed() {
    assert_eq!(
        basic_string(r#"C:\Program Files\it's "x""#),
        r#""C:\\Program Files\\it's \"x\"""#
    );
}

#[test]
fn non_ascii_round_trips() {
    assert_one_of(
        "/home/jos\u{e9}",
        &[
            "\"/home/jos\u{e9}\"",
            r#""/home/jos\u00E9""#,
            r#""/home/jos\u00e9""#,
        ],
    );
}

#[test]
fn non_bmp_char_round_trips() {
    assert_one_of(
        "/tmp/\u{1F980}",
        &[
            "\"/tmp/\u{1F980}\"",
            r#""/tmp/\U0001F980""#,
            r#""/tmp/\U0001f980""#,
        ],
    );
}

#[test]
fn newline_is_escaped() {
    assert_one_of("a\nb", &[r#""a\nb""#, r#""a\u000Ab""#, r#""a\u000ab""#]);
}

#[test]
fn carriage_return_is_escaped() {
    assert_one_of("a\rb", &[r#""a\rb""#, r#""a\u000Db""#, r#""a\u000db""#]);
}

#[test]
fn tab_is_literal_or_escaped() {
    assert_one_of("a\tb", &["\"a\tb\"", r#""a\tb""#, r#""a\u0009b""#]);
}

#[test]
fn backspace_is_escaped() {
    assert_one_of("a\u{8}b", &[r#""a\bb""#, r#""a\u0008b""#]);
}

#[test]
fn form_feed_is_escaped() {
    assert_one_of("a\u{c}b", &[r#""a\fb""#, r#""a\u000Cb""#, r#""a\u000cb""#]);
}

#[test]
fn other_control_chars_use_unicode_escapes() {
    // `\e` is TOML 1.1 only, so ESC must be `\u001B`.
    assert_one_of("a\u{0}b", &[r#""a\u0000b""#]);
    assert_one_of("a\u{1}b", &[r#""a\u0001b""#]);
    assert_one_of("a\u{1b}b", &[r#""a\u001Bb""#, r#""a\u001bb""#]);
    assert_one_of("a\u{1f}b", &[r#""a\u001Fb""#, r#""a\u001fb""#]);
}

#[test]
fn delete_char_is_escaped() {
    assert_one_of("a\u{7f}b", &[r#""a\u007Fb""#, r#""a\u007fb""#]);
}

#[test]
fn no_raw_control_char_other_than_tab_survives() {
    for c in (0u8..=0x1f)
        .chain([0x7f])
        .map(char::from)
        .filter(|&c| c != '\t')
    {
        let got = basic_string(&format!("x{c}y"));
        assert!(!got.contains(c), "raw {c:?} in {got:?}");
        assert!(got.starts_with("\"x") && got.ends_with("y\""), "{got:?}");
    }
}
