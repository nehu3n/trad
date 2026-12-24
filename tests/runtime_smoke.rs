#![cfg(all(feature = "download", feature = "async"))]
use trad::{
    Translator,
    languages::{ENGLISH, SPANISH},
};

#[tokio::test]
#[ignore = "requires the runtime and NLLB model; run explicitly"]
async fn real_translation() {
    let translator = Translator::setup(None).await.expect("setup");
    let text = translator.translate("Hello world", ENGLISH, SPANISH).await.expect("translate");
    println!("Translation: {text}");
    let lower = text.to_lowercase();
    assert!(lower.contains("hola") && lower.contains("mundo"), "{text:?}");
    let second =
        translator.translate_sync("Hello world", ENGLISH, SPANISH).expect("sync translate");
    assert_eq!(text, second);
    let local = Translator::new(translator.model_path()).expect("cached local initialization");
    assert_eq!(local.translate_sync("Hello world", ENGLISH, SPANISH).unwrap(), text);
    let (a, b) = tokio::join!(
        translator.translate("Hello world", ENGLISH, SPANISH),
        translator.translate("Hello world", ENGLISH, SPANISH),
    );
    assert_eq!(a.unwrap(), text);
    assert_eq!(b.unwrap(), text);
}
