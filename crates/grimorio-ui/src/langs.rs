//! O idioma da carta, escrito igual em toda tela.

use leptos::prelude::*;

pub(crate) const LANGS: [(&str, &str); 12] = [
    ("en", "inglês"),
    ("pt", "português"),
    ("es", "espanhol"),
    ("fr", "francês"),
    ("de", "alemão"),
    ("it", "italiano"),
    ("ru", "russo"),
    ("ja", "japonês"),
    ("ko", "coreano"),
    ("zhs", "chinês simplificado"),
    ("zht", "chinês tradicional"),
    ("ph", "phyrexiano"),
];

pub(crate) fn lang_name(lang: &str) -> &str {
    let known = LANGS.iter().find(|(code, _)| *code == lang);
    known.map_or(lang, |(_, name)| name)
}

/// "EN", como nas linhas estreitas. Quem ouve a tela ouve o nome inteiro.
pub(crate) fn lang_mark(lang: &str) -> AnyView {
    let name = lang_name(lang).to_owned();
    view! {
        <span class="card-lang">
            <span aria-hidden="true">{short_lang(lang)}</span>
            <span class="unseen">{name}</span>
        </span>
    }
    .into_any()
}

/// O código vem do Scryfall, só com letras sem acento.
pub(crate) fn short_lang(lang: &str) -> String {
    lang.to_ascii_uppercase()
}
