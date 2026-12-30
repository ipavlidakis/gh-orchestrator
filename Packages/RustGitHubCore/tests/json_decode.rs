use gh_rust_github_core::json::{ErrorKind, Value, parse};

#[test]
fn typed_reads_accept_other_valid_number_spellings() {
    let input = br#"{"id":-9223372036854775808,"items":[true,null,"escaped\u0020\uD83D\uDC19",3.25,1e+400,9223372036854775808]}"#;
    let result = parse(input, input.len()).unwrap();
    assert_eq!(result.get("id").and_then(Value::as_i64), Some(i64::MIN));
    let items = result.get("items").and_then(Value::as_array).unwrap();
    assert_eq!(items[0].as_bool(), Some(true));
    assert!(items[1].is_null());
    assert_eq!(items[2].as_str(), Some("escaped 🐙"));
    for number in &items[3..] {
        assert!(matches!(number, Value::Number(_)));
        assert_eq!(number.as_i64(), None);
    }
}

#[test]
fn rejects_invalid_structure_tokens_and_ambiguous_decoded_keys() {
    for input in [
        "true false",
        "[-01]",
        "[-]",
        "[1.]",
        "[1e+]",
        "[+1]",
        "[false,]",
        r#"{"a":1,}"#,
        r#""\uD800""#,
        r#""\uDC00""#,
        r#""\x01""#,
        "\"line\nbreak\"",
    ] {
        assert_eq!(
            parse(input.as_bytes(), input.len()).err().unwrap().kind,
            ErrorKind::Syntax
        );
    }
    let input = br#"{"id":1,"\u0069d":2}"#;
    assert_eq!(
        parse(input, input.len()).err().unwrap().kind,
        ErrorKind::DuplicateKey
    );
}

#[test]
fn enforces_byte_depth_and_utf8_bounds() {
    let input = format!("{}0{}", "[".repeat(64), "]".repeat(64));
    assert!(parse(input.as_bytes(), input.len()).is_ok());
    assert_eq!(
        parse(input.as_bytes(), input.len() - 1).err().unwrap().kind,
        ErrorKind::Size
    );
    let deep = format!("[{input}]");
    assert_eq!(
        parse(deep.as_bytes(), deep.len()).err().unwrap().kind,
        ErrorKind::Depth
    );
    let error = parse(&[b'"', 255, b'"'], 3).err().unwrap();
    assert_eq!(error.kind, ErrorKind::Utf8);
    assert_eq!(error.offset, 1);
}
