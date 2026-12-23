//! A página não sai do aplicativo: outro endereço tomaria o lugar das telas. A outra metade
//! da trava é o `form-action` da política, em `tauri.conf.json`.

use url::Url;

/// De onde o Tauri serve a página, em toda montagem que fazemos. Com `useHttpsScheme` ou com
/// servidor de desenvolvimento (`devUrl`), a origem é outra, e a trava recusaria a própria
/// página: mude as duas coisas juntas, aqui e no `MainActivity.kt`, sem tirar a trava.
const PAGE: &str = "http://tauri.localhost";

/// O endereço é do próprio aplicativo? O `blob:` tem a origem da página que o criou, e por
/// isso o esquema também conta.
pub fn is_home(url: &Url) -> bool {
    url.scheme() == "http" && url.origin().ascii_serialization() == PAGE
}

#[cfg(test)]
mod tests {
    use url::{ParseError, Url};

    use super::is_home;

    /// Os endereços do `tools/ci/app-shell.mjs`, que prova no Android que a casca pergunta aqui.
    #[test]
    fn only_its_own_pages() -> Result<(), ParseError> {
        for home in [
            "http://tauri.localhost/",
            "http://tauri.localhost/deck/1?a=b#c",
            "http://tauri.localhost:80/",
            "HTTP://TAURI.LOCALHOST/",
        ] {
            assert!(is_home(&Url::parse(home)?), "{home}");
        }
        for outside in [
            "https://example.com/",
            "https://localhost:9443/",
            "https://localhost:9443/por-get?",
            "https://localhost:9443/por-post",
            "https://tauri.localhost.localhost:9443/",
            "http://tauri.localhost.example.com/",
            "http://tauri.localhost@example.com/",
            "http://tauri.localhost:9443/",
            "https://tauri.localhost/",
            "intent://localhost:9443/#Intent;scheme=https;end",
            "blob:http://tauri.localhost/0b0c",
            "data:text/html,fora",
            "file:///sdcard/fora.html",
            "about:blank",
            "javascript:alert(1)",
        ] {
            assert!(!is_home(&Url::parse(outside)?), "{outside}");
        }
        Ok(())
    }
}
