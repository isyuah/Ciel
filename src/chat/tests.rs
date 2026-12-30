use super::*;

#[test]
fn markdown_quotes_precede_the_prompt_and_shift_reference_byte_offsets() {
    let mut draft = Draft {
        quotes: vec!["你好\n\nWorld".into(), "下一段".into()],
        ..Default::default()
    };
    assert!(!draft.empty());
    crate::references::Reference::file(std::path::Path::new("abc.rs"))
        .insert(&mut draft.text, 0..0);
    let input = draft.input(&Value::Null);
    let text = input[0]["text"].as_str().unwrap();
    assert_eq!(text, "> 你好\n> \n> World\n\n> 下一段\n\n@abc.rs");
    assert_eq!(
        input[0]["text_elements"][0]["byteRange"]["start"],
        text.find('@').unwrap()
    );
}
