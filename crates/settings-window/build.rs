fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        // texts are looked up by themselves, not by the component they are in
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_bundled_translations("../../translations");
    slint_build::compile_with_config("ui/settings.slint", config).expect("settings.slint");
}
