//! As etiquetas das cartas, da coleção e dos decks.

use serde::{Deserialize, Serialize};

use crate::storage::Reply;
use crate::text::normalize_name;

/// O que fica gravado na linha da carta. Não muda quando a etiqueta muda de nome.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TagKey(pub String);

/// De onde vem a etiqueta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagKind {
    /// Uma das funções de carta do aplicativo antigo. Não muda nem se apaga.
    Fixed,
    User,
    /// Está em alguma linha, e ninguém disse o nome dela: veio assim da importação. Ganha
    /// linha própria ao mudar de nome ou de cor.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub key: TagKey,
    /// Escrito pelo usuário, ou vindo de um arquivo: só se mostra como texto.
    pub label: String,
    /// Sempre `#rrggbb`.
    pub color: String,
    pub kind: TagKind,
    /// Em quantas linhas está, da coleção e dos decks.
    pub lines: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagCreated {
    pub tag: Tag,
    /// `false` quando já havia uma com este nome, a não ser por acento ou caixa: é ela.
    pub is_new: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagChange {
    Label(String),
    Color(String),
}

/// O que pôr e tirar de cada linha. As outras etiquetas dela ficam.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagEdit {
    pub put: Vec<TagKey>,
    pub take: Vec<TagKey>,
}

/// As etiquetas em si. Pôr e tirar das linhas é com `DeckStore::tag_cards` e
/// `CollectionStore::tag_cards`.
pub trait TagStore {
    /// As fixas, na ordem delas, e depois as outras, pelo nome.
    fn list(&self) -> Reply<Vec<Tag>>;
    /// Sem cor, ganha uma da paleta. Com [`MOST_TAGS`] do usuário, é `TooManyTags`.
    fn create(&self, label: String, color: Option<String>) -> Reply<TagCreated>;
    /// O nome de outra é `NameTaken`. A fixa é `Invalid`.
    fn update(&self, tag: TagKey, change: TagChange) -> Reply<Tag>;
    /// Tira de todas as linhas e diz de quantas. A tela avisa antes, com `Tag::lines`.
    fn delete(&self, tag: TagKey) -> Reply<u64>;
}

/// Chave, nome e cor das funções de carta do aplicativo antigo, na ordem dele.
const FIXED: [(&str, &str, &str); 21] = [
    ("ramp", "Ramp", "#2f8f5b"),
    ("draw", "Compra", "#3a7cc0"),
    ("removal", "Remoção", "#d3372b"),
    ("wipe", "Em massa", "#cc7a2b"),
    ("burn", "Dano", "#e0623a"),
    ("counter", "Counter", "#8a7bd8"),
    ("tutor", "Tutor", "#c9a227"),
    ("recursion", "Recuperação", "#5aa0a0"),
    ("protection", "Proteção", "#7fb2e0"),
    ("bounce", "Bounce", "#4f9ad6"),
    ("flicker", "Flicker", "#7fc7d6"),
    ("sacrifice", "Sacrifício", "#8a5a8a"),
    ("theft", "Roubo", "#c08a3a"),
    ("discard", "Descarte", "#9a6a6a"),
    ("mill", "Moer", "#5a7bbf"),
    ("gravehate", "Anti-cemitério", "#9a9a8a"),
    ("lifegain", "Ganho de vida", "#d65a7a"),
    ("counters", "Contadores", "#5aa86a"),
    ("anthem", "Anthem", "#c9a227"),
    ("extraturn", "Turno extra", "#b07fd0"),
    ("wincon", "Win Condition", "#e6c34d"),
];

/// As cores que as etiquetas novas ganham, uma depois da outra.
pub const PALETTE: [&str; 7] = [
    "#d08770", "#a3be8c", "#b48ead", "#88c0d0", "#ebcb8b", "#bf616a", "#5e81ac",
];

/// Cor de quem não tem nenhuma.
pub const GRAY: &str = "#888888";

/// O nome mais comprido que se pode escrever, em letras. O que veio de um arquivo fica como é.
pub const LONGEST_LABEL: usize = 60;

/// Quantas etiquetas do usuário se podem criar à mão. É também o que cabe num arquivo.
pub const MOST_TAGS: usize = 5_000;

/// As fixas, sem dizer em quantas linhas estão.
pub fn fixed_tags() -> impl Iterator<Item = Tag> {
    FIXED.iter().map(|(key, label, color)| Tag {
        key: TagKey((*key).to_owned()),
        label: (*label).to_owned(),
        color: (*color).to_owned(),
        kind: TagKind::Fixed,
        lines: 0,
    })
}

pub fn is_fixed(key: &TagKey) -> bool {
    FIXED.iter().any(|(fixed, ..)| *fixed == key.0)
}

/// A chave de uma etiqueta do usuário, a mesma que o aplicativo antigo daria.
pub fn tag_key(label: &str) -> TagKey {
    TagKey(format!("u:{}", normalize_name(label).replace(' ', "-")))
}

/// O nome de uma etiqueta que só se conhece pela chave.
pub fn key_label(key: &str) -> String {
    let label = key.strip_prefix("u:").unwrap_or(key);
    if label.is_empty() { key } else { label }.to_owned()
}

/// A chave de uma etiqueta cuja chave própria já é de outra: a dela com um número. O espaço, que
/// [`tag_key`] nunca deixa, a separa da etiqueta chamada "Combo 2".
pub fn numbered_key(key: &TagKey, is_taken: impl Fn(&TagKey) -> bool) -> TagKey {
    let mut number = 2_u32;
    loop {
        let numbered = TagKey(format!("{} {number}", key.0));
        if !is_taken(&numbered) {
            return numbered;
        }
        number += 1;
    }
}

/// Sinais que não se veem, e que fariam dois nomes iguais na tela serem etiquetas diferentes,
/// ou virariam o texto do avesso.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
        | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e001f}'
        | '\u{e0080}'..='\u{e0fff}')
}

/// Também não se veem, mas montam o emoji composto: ligam dois, escolhem o colorido e dizem a
/// bandeira.
fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}')
}

fn is_modifier(c: char) -> bool {
    matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0020}'..='\u{e007f}')
}

/// Tira o que não se vê. O que monta emoji só fica onde monta algum.
fn visible(label: &str) -> String {
    const KEYCAP: char = '\u{20e3}';
    let mut out = String::with_capacity(label.len());
    let mut rest = label.chars().filter(|c| !is_invisible(*c)).peekable();
    while let Some(c) = rest.next() {
        let next = rest.peek().copied();
        // As letras latinas, gregas, cirílicas, hebraicas e árabes não se compõem assim.
        let after = out.chars().next_back().filter(|last| *last >= '\u{900}');
        let stays = if is_joiner(c) {
            let is_seen = |c: char| !c.is_whitespace() && !is_joiner(c) && !is_modifier(c);
            after.is_some_and(|last| !is_joiner(last)) && next.is_some_and(is_seen)
        } else if is_modifier(c) {
            let is_flag = |last| last == '\u{1f3f4}' || ('\u{e0020}'..='\u{e007f}').contains(&last);
            match after {
                Some(last) if c >= '\u{e0020}' => is_flag(last),
                Some(last) => !is_joiner(last) && !is_modifier(last),
                None => next == Some(KEYCAP) && !out.is_empty(),
            }
        } else {
            true
        };
        if stays {
            out.push(c);
        }
    }
    out
}

/// O nome numa linha só, sem sinais de controle nem outros que não se veem, e sem espaços
/// repetidos. `None` se não sobra nada.
pub fn clean_label(label: &str) -> Option<String> {
    let label = visible(&label.replace(|c: char| c.is_control(), " "));
    let words: Vec<_> = label.split_whitespace().collect();
    Some(words.join(" ")).filter(|label| !label.is_empty())
}

/// A cor em minúsculas, se é `#rrggbb`: ela vai para o estilo da tela.
pub fn clean_color(color: &str) -> Option<String> {
    let digits = color.trim().strip_prefix('#')?;
    let is_color = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    is_color.then(|| format!("#{}", digits.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_the_old_ones() {
        for (label, key) in [
            ("Meu  Combo", "u:meu-combo"),
            (" Remoção ", "u:remocao"),
            ("<b>Água</b>", "u:<b>agua</b>"),
            ("🔥", "u:🔥"),
        ] {
            assert_eq!(tag_key(label).0, key);
        }
        assert_eq!(key_label("u:meu-combo"), "meu-combo");
        assert_eq!(key_label("outra"), "outra");
        assert_eq!(key_label("u:"), "u:");
        let combo = tag_key("Combo");
        let second = numbered_key(&combo, |_| false);
        assert_ne!(second, tag_key("Combo 2"));
        let third = numbered_key(&combo, |key| *key == second);
        assert_eq!((&*second.0, &*third.0), ("u:combo 2", "u:combo 3"));
    }

    #[test]
    fn labels_and_colors_are_cleaned() {
        assert_eq!(clean_label(" a\n\tb\u{0} ").as_deref(), Some("a b"));
        assert_eq!(clean_label(" \n "), None);
        for (label, clean) in [
            ("Com\u{200b}bo", "Combo"),
            ("\u{202e}Combo\u{202c}", "Combo"),
            ("\u{feff}Com\u{ad}bo\u{2060}", "Combo"),
            ("Com\u{200d}bo\u{fe0f}", "Combo"),
            ("e\u{301}\u{200d}", "e\u{301}"),
            // Família, coração em chamas, bandeira da Inglaterra, tecla 1 e mão com tom de pele.
            ("👨\u{200d}👩\u{200d}👧", "👨\u{200d}👩\u{200d}👧"),
            ("❤\u{fe0f}\u{200d}🔥", "❤\u{fe0f}\u{200d}🔥"),
            (
                "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
                "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
            ),
            ("1\u{fe0f}\u{20e3}", "1\u{fe0f}\u{20e3}"),
            ("👍🏽", "👍🏽"),
            // Sobra de um emoji cortado.
            ("🔥\u{200d}", "🔥"),
            ("🔥\u{200d} \u{fe0f}\u{fe0f}", "🔥"),
        ] {
            assert_eq!(clean_label(label).as_deref(), Some(clean), "{label:?}");
        }
        for empty in [
            "\u{200b}",
            "\u{202e}\u{202c} \u{feff}",
            "\u{200d}\u{fe0f}",
            "\u{3164}",
        ] {
            assert_eq!(clean_label(empty), None, "{empty:?}");
        }
        assert_eq!(clean_color(" #A3BE8C ").as_deref(), Some("#a3be8c"));
        for bad in ["", "red", "#fff", "#12345g", "#123456;x", "#ééé"] {
            assert_eq!(clean_color(bad), None, "{bad}");
        }
        let fixed: Vec<_> = fixed_tags().collect();
        let colors = fixed.iter().map(|tag| &*tag.color);
        for color in colors.chain(PALETTE).chain([GRAY]) {
            assert_eq!(clean_color(color).as_deref(), Some(color));
        }
        assert!(fixed.iter().all(|tag| is_fixed(&tag.key)));
    }
}
