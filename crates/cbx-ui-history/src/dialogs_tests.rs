use super::*;

#[test]
fn lite_clear_modal_copy_omits_vault_references_in_both_locales() {
    for locale in ["zh-CN", "en-US"] {
        for (lite_key, full_key, forbidden) in [
            (
                clear_scoped_desc_key(ProductPolicy::LITE),
                clear_scoped_desc_key(ProductPolicy::FULL),
                ["保险箱", "vault", "Vault", "账号"],
            ),
            (
                clear_unpinned_desc_key(ProductPolicy::LITE),
                clear_unpinned_desc_key(ProductPolicy::FULL),
                ["保险箱", "vault", "Vault", "账号"],
            ),
        ] {
            let lite = cbx_config::i18n::translate_in_locale(locale, lite_key);
            let full = cbx_config::i18n::translate_in_locale(locale, full_key);
            assert!(
                forbidden.iter().any(|word| full.contains(word)),
                "full copy for {full_key} in {locale} should remain intact: {full}"
            );
            assert!(
                forbidden.iter().all(|word| !lite.contains(word)),
                "lite copy for {lite_key} in {locale} leaked disabled vault wording: {lite}"
            );
        }
    }
}
